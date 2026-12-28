#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autorun;
mod cache;
mod desktop;
mod media;
mod settings;
mod socket;
mod tray;
mod update;
mod webview;

use std::{
    env,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::Instant,
};

use anyhow::{Context, Result};
use serde_json::Value;
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, Threading::*},
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, w},
};

use app::App;
use tray::Action;
use webview::Page;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Connection {
    Connecting,
    Connected,
    Discord(bool),
    Reconnecting,
    Unauthorized,
}

impl Connection {
    fn offline(self) -> bool {
        matches!(
            self,
            Self::Discord(false) | Self::Reconnecting | Self::Unauthorized
        )
    }
}

enum Event {
    Action(Action),
    Resize,
    Screen,
    Watch,
    Browser(Page, Value),
    Failed(Page),
    CacheCleared(Instant, bool),
    Connection(Connection),
    Message(u64),
    Delete(String),
    Resolved(u64, Option<media::Media>),
}

#[derive(Default)]
struct Pending {
    chat: Option<media::Chat>,
    generation: u64,
}

#[derive(Clone)]
struct Bus {
    tx: mpsc::Sender<Event>,
    thread: u32,
    pending: Arc<Mutex<Pending>>,
}

impl Bus {
    fn new() -> (Self, mpsc::Receiver<Event>) {
        let (tx, rx) = mpsc::channel();
        (
            Self {
                tx,
                thread: unsafe { GetCurrentThreadId() },
                pending: Default::default(),
            },
            rx,
        )
    }

    fn send(&self, event: Event) {
        if matches!(event, Event::Action(Action::Stop))
            || matches!(&event, Event::Browser(Page::Config, data) if data == "stop" || data == "preview")
            || matches!(event, Event::Connection(state) if state.offline())
        {
            // Garder l’annulation et sa position dans la file indivisibles.
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending.chat = None;
            self.enqueue(event);
        } else {
            self.enqueue(event);
        }
    }

    fn enqueue(&self, event: Event) {
        if self.tx.send(event).is_ok() {
            unsafe {
                let _ = PostThreadMessageW(self.thread, WM_APP, WPARAM(0), LPARAM(0));
            }
        }
    }

    fn receive(&self, event: socket::Event) {
        match event {
            socket::Event::Connected => self.send(Event::Connection(Connection::Connected)),
            socket::Event::Disconnected => self.send(Event::Connection(Connection::Reconnecting)),
            socket::Event::Unauthorized => self.send(Event::Connection(Connection::Unauthorized)),
            socket::Event::Message(raw) => {
                let Ok(data) = serde_json::from_str::<Value>(&raw) else {
                    return;
                };
                match data["type"].as_str() {
                    Some("bot_status") => {
                        if let Some(online) = data["online"].as_bool() {
                            self.send(Event::Connection(Connection::Discord(online)));
                        }
                    }
                    Some("delete_media") => {
                        if let Some(id) = media::message_id(&data) {
                            let mut pending =
                                self.pending.lock().unwrap_or_else(|e| e.into_inner());
                            if pending
                                .chat
                                .as_ref()
                                .and_then(|chat| chat.message_id.as_deref())
                                == Some(id)
                            {
                                pending.chat = None;
                            }
                            self.enqueue(Event::Delete(id.to_owned()));
                        }
                    }
                    _ => {
                        // Un seul message en attente, même pendant une rafale.
                        if let Some(chat) = media::parse_value(&data) {
                            let mut pending =
                                self.pending.lock().unwrap_or_else(|e| e.into_inner());
                            if pending.chat.replace(chat).is_none() {
                                pending.generation += 1;
                                self.enqueue(Event::Message(pending.generation));
                            }
                        }
                    }
                }
            }
        }
    }

    fn latest(&self, generation: u64) -> Option<media::Chat> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        // Une ancienne notification ne doit pas consommer le message du lot suivant.
        if pending.generation != generation {
            return None;
        }
        pending.chat.take()
    }
}

#[test]
fn bursts_keep_only_the_last_valid_message() {
    let (bus, rx) = Bus::new();
    for text in ["old", "new"] {
        bus.receive(socket::Event::Message(
            serde_json::json!({"type":"play_media","text":text}).to_string(),
        ));
    }
    bus.receive(socket::Event::Message("invalid".into()));
    assert!(matches!(rx.try_recv(), Ok(Event::Message(1))));
    assert!(rx.try_recv().is_err());
    assert_eq!(bus.latest(1).unwrap().text, "new");
}

#[test]
fn stop_and_preview_cancel_only_earlier_messages() {
    for action in [
        Event::Action(Action::Stop),
        Event::Browser(Page::Config, "stop".into()),
        Event::Browser(Page::Config, "preview".into()),
    ] {
        let (bus, rx) = Bus::new();
        let send = |text| {
            bus.receive(socket::Event::Message(
                serde_json::json!({"type":"play_media","text":text}).to_string(),
            ))
        };
        send("ancien");
        bus.send(action);
        send("nouveau");
        assert!(matches!(rx.try_recv(), Ok(Event::Message(1))));
        assert!(bus.latest(1).is_none());
        rx.try_recv().unwrap();
        assert!(matches!(rx.try_recv(), Ok(Event::Message(2))));
        assert_eq!(bus.latest(2).unwrap().text, "nouveau");
    }
}

#[test]
fn bot_control_messages_are_typed_and_cancel_pending_media() {
    let (bus, rx) = Bus::new();
    let receive = |json: &str| bus.receive(socket::Event::Message(json.into()));
    receive(r#"{"type":"bot_status","online":"false"}"#);
    receive(r#"{"type":"delete_media","messageId":123}"#);
    assert!(rx.try_recv().is_err());
    receive(r#"{"type":"bot_status","online":false}"#);
    assert!(matches!(
        rx.try_recv(),
        Ok(Event::Connection(Connection::Discord(false)))
    ));
    receive(r#"{"type":"play_media","text":"effacé","messageId":"123"}"#);
    receive(r#"{"type":"delete_media","messageId":"123"}"#);
    assert!(matches!(rx.try_recv(), Ok(Event::Message(1))));
    assert!(bus.latest(1).is_none());
    assert!(matches!(rx.try_recv(), Ok(Event::Delete(id)) if id == "123"));
}

fn pump(deadline: Option<Instant>) -> Result<bool> {
    let ms = deadline.map_or(INFINITE, |t| {
        t.saturating_duration_since(Instant::now()).as_millis() as u32
    });
    unsafe {
        if MsgWaitForMultipleObjectsEx(None, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) == WAIT_FAILED {
            return Err(windows::core::Error::from_thread().into());
        }
        let mut msg = MSG::default();
        if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                return Ok(false);
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(true)
}

#[tokio::main(worker_threads = 2)]
async fn run(token: Option<String>) -> Result<()> {
    let _instance = unsafe {
        let mutex = CreateMutexW(None, false, w!("Local\\LivechatOverlay.Desktop"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(w!(
            "com.github.martin2constant.livechat-overlay"
        ))?;
        mutex
    };
    let folder = |key| -> Result<_> {
        Ok(
            PathBuf::from(env::var_os(key).context("Dossier Windows inaccessible")?)
                .join("livechat-overlay"),
        )
    };
    let (bus, rx) = Bus::new();
    let mut app = App::new(
        bus,
        folder("APPDATA")?.join("settings.json"),
        folder("LOCALAPPDATA")?.join("WebView2"),
        false,
        token,
    )?;
    loop {
        let mut count = 0;
        for event in rx.try_iter().take(32) {
            count += 1;
            if matches!(event, Event::Action(Action::Quit)) {
                return app.flush();
            }
            app.handle(event)?;
        }
        let deadline = app.tick()?;
        if !pump(if count == 32 {
            Some(Instant::now())
        } else {
            deadline
        })? {
            return app.flush();
        }
    }
}

fn main() {
    let token = env::var_os("LIVECHAT_TOKEN").map(|v| v.to_string_lossy().into_owned());
    // Avant tout thread ou processus WebView2, retirer le secret de l’environnement hérité.
    unsafe { env::remove_var("LIVECHAT_TOKEN") };
    if let Err(error) = run(token) {
        let text = format!("{error:#}");
        eprintln!("{text}");
        unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(text),
                w!("Livechat Overlay"),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}
