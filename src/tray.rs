use std::cell::Cell;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
        UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR, Result, w},
};

const TRAY_EVENT: u32 = WM_APP + 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Settings,
    Position,
    Larger,
    Smaller,
    Louder,
    Quieter,
    Stop,
    Update,
    Quit,
}

const COMMANDS: &[(Action, Option<VIRTUAL_KEY>, &str)] = &[
    (Action::Settings, Some(VK_O), "Configuration…\tCtrl+Alt+O"),
    (
        Action::Position,
        Some(VK_P),
        "Changer de position\tCtrl+Alt+P",
    ),
    (Action::Larger, Some(VK_UP), "Agrandir (+10 %)\tCtrl+Alt+↑"),
    (
        Action::Smaller,
        Some(VK_DOWN),
        "Réduire (−10 %)\tCtrl+Alt+↓",
    ),
    (Action::Louder, Some(VK_RIGHT), "Volume +10 %\tCtrl+Alt+→"),
    (Action::Quieter, Some(VK_LEFT), "Volume −10 %\tCtrl+Alt+←"),
    (Action::Stop, Some(VK_X), "Arrêter le média\tCtrl+Alt+X"),
    (Action::Update, None, "Rechercher une mise à jour…"),
    (Action::Quit, None, "Quitter"),
];

fn command(id: usize) -> Option<Action> {
    COMMANDS.get(id.checked_sub(1)?).map(|entry| entry.0)
}

pub struct Tray {
    data: NOTIFYICONDATAW,
    menu: HMENU,
    registered: Vec<usize>,
    taskbar_created: u32,
    added: Cell<bool>,
}

impl Tray {
    pub fn new(hwnd: HWND, icon: HICON) -> Result<Self> {
        unsafe {
            let mut tray = Self {
                data: NOTIFYICONDATAW {
                    cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: hwnd,
                    uID: 1,
                    uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                    uCallbackMessage: TRAY_EVENT,
                    hIcon: icon,
                    ..Default::default()
                },
                menu: CreatePopupMenu()?,
                registered: Vec::new(),
                taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
                added: Cell::new(false),
            };
            // Continuer à traiter les suppressions Discord pendant que le menu est ouvert.
            SetMenuInfo(
                tray.menu,
                &MENUINFO {
                    cbSize: size_of::<MENUINFO>() as u32,
                    fMask: MIM_STYLE,
                    dwStyle: MNS_MODELESS,
                    ..Default::default()
                },
            )?;
            let mut tip = "Livechat Overlay";
            for (index, &(action, key, label)) in COMMANDS.iter().enumerate() {
                let id = index + 1;
                if matches!(
                    action,
                    Action::Position | Action::Louder | Action::Stop | Action::Update
                ) {
                    AppendMenuW(tray.menu, MF_SEPARATOR, 0, PCWSTR::null())?;
                }
                let mut title = label.to_owned();
                if let Some(key) = key {
                    let modifiers = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
                    match RegisterHotKey(Some(hwnd), id as i32, modifiers, key.0.into()) {
                        Ok(()) => tray.registered.push(id),
                        Err(error) => {
                            eprintln!("{label} indisponible ({error})");
                            title.push_str(" (indisponible)");
                            tip = "Livechat Overlay\nRaccourcis indisponibles. Voir le menu.";
                        }
                    }
                }
                AppendMenuW(tray.menu, MF_STRING, id, &HSTRING::from(title))?;
            }
            SetMenuDefaultItem(tray.menu, 1, 0)?;
            let mut tooltip = [0; 128];
            for (dest, ch) in tooltip.iter_mut().zip(tip.encode_utf16()) {
                *dest = ch;
            }
            tray.data.szTip = tooltip;
            tray.ensure_icon();
            Ok(tray)
        }
    }

    /// À l’ouverture de session, la barre des tâches peut ne pas être prête. Réessayer plus tard.
    pub fn ensure_icon(&self) {
        if !self.added.get() {
            // Un ajout peut expirer côté Windows alors que l’icône est bien présente.
            let added = unsafe {
                Shell_NotifyIconW(NIM_ADD, &self.data).as_bool()
                    || Shell_NotifyIconW(NIM_MODIFY, &self.data).as_bool()
            };
            self.added.set(added);
        }
    }

    pub fn event(&self, msg: u32, w: WPARAM, l: LPARAM) -> Option<Action> {
        match msg {
            WM_HOTKEY if self.registered.contains(&w.0) => command(w.0),
            WM_COMMAND if l.0 == 0 => command(w.0),
            TRAY_EVENT if w.0 == 1 => match l.0 as u32 {
                WM_LBUTTONDBLCLK => Some(Action::Settings),
                WM_RBUTTONUP => {
                    self.popup();
                    None
                }
                _ => None,
            },
            _ if msg != 0 && msg == self.taskbar_created => {
                self.added.set(false);
                self.ensure_icon();
                None
            }
            _ => None,
        }
    }

    fn popup(&self) {
        let hwnd = self.data.hWnd;
        let mut point = POINT::default();
        unsafe {
            if GetCursorPos(&mut point).is_err() {
                return;
            }
            // Windows exige le premier plan puis un message pour refermer le menu au clic extérieur.
            let _ = SetForegroundWindow(hwnd);
            let _ = TrackPopupMenu(
                self.menu,
                TPM_RIGHTBUTTON,
                point.x,
                point.y,
                None,
                hwnd,
                None,
            );
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            for &id in &self.registered {
                let _ = UnregisterHotKey(Some(self.data.hWnd), id as i32);
            }
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
            let _ = DestroyMenu(self.menu);
        }
    }
}

#[test]
#[ignore = "Crée brièvement l’icône et enregistre les raccourcis sur le bureau Windows"]
fn tray_smoke() -> anyhow::Result<()> {
    let (bus, rx) = crate::Bus::new();
    let desktop = crate::desktop::Desktop::new(bus, false)?;
    unsafe {
        SendMessageW(
            desktop.config,
            TRAY_EVENT,
            Some(WPARAM(1)),
            Some(LPARAM(WM_LBUTTONDBLCLK as isize)),
        );
        assert!(matches!(
            rx.try_recv(),
            Ok(crate::Event::Action(Action::Settings))
        ));
        for (i, (action, key, _)) in COMMANDS.iter().enumerate() {
            SendMessageW(desktop.config, WM_COMMAND, Some(WPARAM(i + 1)), None);
            assert!(matches!(rx.try_recv(),Ok(crate::Event::Action(a)) if &a==action));
            if key.is_some() {
                SendMessageW(desktop.config, WM_HOTKEY, Some(WPARAM(i + 1)), None);
                assert!(
                    matches!(rx.try_recv(),Ok(crate::Event::Action(a)) if &a==action),
                    "Raccourci indisponible {action:?}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn menu_and_shortcuts_share_ids_without_collisions() {
    assert_eq!(command(0), None);
    assert_eq!(command(COMMANDS.len() + 1), None);
    assert_eq!(command(1), Some(Action::Settings));
    for (index, &(action, key, _)) in COMMANDS.iter().enumerate() {
        assert_eq!(command(index + 1), Some(action));
        assert_eq!(
            key.is_none(),
            matches!(action, Action::Update | Action::Quit)
        );
        assert!(key.is_none() || COMMANDS[..index].iter().all(|other| other.1 != key));
    }
}
