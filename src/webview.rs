use std::{
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use serde_json::Value;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        UI::{
            Shell::SHCreateMemStream,
            WindowsAndMessaging::{GetClientRect, IsIconic, IsWindowVisible, PostQuitMessage},
        },
    },
    core::{HSTRING, Interface, PCWSTR, PWSTR, w},
};

use crate::{Bus, Event, media};

// WebView2 intercepte cette origine en mémoire. Aucun port n'est ouvert sur la machine.
pub const ORIGIN: &str = "https://com.github.martin2constant.livechat-overlay/";
const HEADERS: &str = "Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: strict-origin-when-cross-origin\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; script-src 'self'";
const PLAYER_POLICY: &str = " https://www.youtube.com https://s.ytimg.com; img-src http: https:; media-src http: https:; frame-src https://www.youtube.com https://www.youtube-nocookie.com; connect-src https://www.youtube.com";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    /// Le numéro distingue la vue actuelle de celles qu’elle a remplacées.
    Overlay(u64),
    Config,
    Instagram(u64),
}

fn asset(page: Page, uri: &str) -> Option<(&'static str, &'static [u8])> {
    let html = "text/html";
    let js = "text/javascript";
    match (page, uri.strip_prefix(ORIGIN)?) {
        (Page::Overlay(_), "") => Some((html, include_bytes!("../ui/overlay.html"))),
        (Page::Overlay(_), "player.js") => Some((js, include_bytes!("../ui/player.js"))),
        #[cfg(test)]
        (Page::Overlay(_), "fixture.png") => {
            Some(("image/png", include_bytes!("../assets/icon.png")))
        }
        #[cfg(test)]
        (Page::Overlay(_), "silence.wav") => {
            Some(("audio/wav", include_bytes!("../test/silence.wav")))
        }
        (Page::Config, "settings") => Some((html, include_bytes!("../ui/settings.html"))),
        (Page::Config, "form.js") => Some((js, include_bytes!("../ui/form.js"))),
        _ => None,
    }
}

const CREATION_TIMEOUT: Duration = Duration::from_secs(30);

// Les rappels COM sont exécutés sur le thread qui crée la vue.
fn wait_for_creation<T>(rx: mpsc::Receiver<T>, timeout: Duration) -> Result<T> {
    let deadline = Instant::now() + timeout;
    loop {
        match rx.try_recv() {
            Ok(value) => return Ok(value),
            Err(mpsc::TryRecvError::Disconnected) => anyhow::bail!("Création WebView2 interrompue"),
            Err(mpsc::TryRecvError::Empty) => {}
        }
        anyhow::ensure!(
            Instant::now() < deadline,
            "Délai de création WebView2 dépassé"
        );
        if !crate::pump(Some(deadline))? {
            unsafe { PostQuitMessage(0) };
            anyhow::bail!("Fermeture de Livechat");
        }
    }
}

pub fn environment(folder: &Path) -> Result<ICoreWebView2Environment> {
    anyhow::ensure!(
        std::env::var_os("LIVECHAT_TOKEN").is_none(),
        "Retirez LIVECHAT_TOKEN de l’environnement du processus de test avant de lancer WebView2."
    );
    let options: ICoreWebView2EnvironmentOptions = CoreWebView2EnvironmentOptions::default().into();
    let (tx, rx) = mpsc::channel();
    unsafe {
        options.SetAdditionalBrowserArguments(w!("--autoplay-policy=no-user-gesture-required"))?;
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(folder.as_os_str()),
            &options,
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |hr, env| {
                let _ = tx.send(hr.map(|_| env));
                Ok(())
            })),
        )?;
    }
    wait_for_creation(rx, CREATION_TIMEOUT)??.context("Environnement WebView2 indisponible")
}

pub struct View {
    window: HWND,
    controller: ICoreWebView2Controller,
    pub core: ICoreWebView2,
}

impl Drop for View {
    fn drop(&mut self) {
        unsafe {
            let _ = self.controller.Close();
        }
    }
}

impl View {
    pub fn new(
        env: &ICoreWebView2Environment,
        window: HWND,
        page: Page,
        bus: Bus,
        instagram: Option<String>,
    ) -> Result<Self> {
        let uri = match page {
            Page::Overlay(_) => ORIGIN.to_owned(),
            Page::Config => format!("{ORIGIN}settings"),
            Page::Instagram(_) => instagram.context("Adresse Instagram manquante")?,
        };
        let private = matches!(page, Page::Instagram(_));
        let (tx, rx) = mpsc::channel();
        // Tous les contrôleurs COM et leurs rappels restent sur le thread STA de la fenêtre.
        unsafe {
            let env10 = env.cast::<ICoreWebView2Environment10>()?;
            let options = env10.CreateCoreWebView2ControllerOptions()?;
            if private {
                options.SetProfileName(w!("Instagram"))?;
                options.SetIsInPrivateModeEnabled(true)?;
            }
            env10.CreateCoreWebView2ControllerWithOptions(
                window,
                &options,
                &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                    move |hr, controller| {
                        let _ = tx.send(hr.map(|_| controller));
                        Ok(())
                    },
                )),
            )?;
            let controller =
                wait_for_creation(rx, CREATION_TIMEOUT)??.context("Impossible de créer la vue")?;
            let core = controller.CoreWebView2()?;
            let view = Self {
                window,
                controller,
                core,
            };
            let core = &view.core;
            view.controller.SetIsVisible(!private)?;
            view.controller
                .cast::<ICoreWebView2Controller4>()?
                .SetAllowExternalDrop(false)?;
            if matches!(page, Page::Overlay(_)) {
                view.controller
                    .cast::<ICoreWebView2Controller2>()?
                    .SetDefaultBackgroundColor(COREWEBVIEW2_COLOR::default())?;
            }
            view.resize()?;
            let settings = core.Settings()?;
            settings.SetAreDefaultContextMenusEnabled(false)?;
            settings.SetAreDevToolsEnabled(false)?;
            settings.SetAreDefaultScriptDialogsEnabled(false)?;
            settings.SetIsZoomControlEnabled(false)?;
            settings.SetAreHostObjectsAllowed(false)?;
            settings.SetIsStatusBarEnabled(false)?;
            settings
                .cast::<ICoreWebView2Settings3>()?
                .SetAreBrowserAcceleratorKeysEnabled(false)?;
            let mut token = 0;
            core.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                    if let Some(args) = args {
                        args.SetHandled(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            core.add_PermissionRequested(
                &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                    if let Some(args) = args {
                        args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            core.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(|_, args| {
                    if let Some(args) = args {
                        args.SetCancel(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            core.cast::<ICoreWebView2_10>()?
                .add_BasicAuthenticationRequested(
                    &BasicAuthenticationRequestedEventHandler::create(Box::new(|_, args| {
                        if let Some(args) = args {
                            args.SetCancel(true)?;
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            let expected = uri.clone();
            core.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let mut url = PWSTR::null();
                        args.Uri(&mut url)?;
                        if take_pwstr(url) != expected {
                            args.SetCancel(true)?;
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let expected = uri.clone();
            let sender = bus.clone();
            core.add_WebMessageReceived(
                &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let mut source = PWSTR::null();
                        args.Source(&mut source)?;
                        if take_pwstr(source) != expected {
                            return Ok(());
                        }
                        let mut message = PWSTR::null();
                        args.WebMessageAsJson(&mut message)?;
                        let json = take_pwstr(message);
                        if json.len() <= 16384
                            && let Ok(value) = serde_json::from_str(&json)
                        {
                            sender.send(Event::Browser(page, value));
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            core.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |sender, args| {
                    if let Some(args) = args {
                        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                        args.ProcessFailedKind(&mut kind)?;
                        if matches!(
                            kind,
                            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                                | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                        ) {
                            bus.send(Event::Failed(page));
                        } else if kind
                            == COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED
                            && !private
                            && let Some(view) = sender
                        {
                            view.PostWebMessageAsJson(w!("{\"frameFailed\":true}"))?;
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            if private {
                core.cast::<ICoreWebView2_8>()?.SetIsMuted(true)?;
                core.add_NavigationCompleted(
                    &NavigationCompletedEventHandler::create(Box::new(|core, _| {
                        if let Some(core) = core {
                            core.ExecuteScript(&HSTRING::from(INSTAGRAM), None)?;
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            } else {
                view.resources(env.clone(), page)?;
            }
            core.Navigate(&HSTRING::from(uri))?;
            Ok(view)
        }
    }

    fn resources(&self, env: ICoreWebView2Environment, page: Page) -> Result<()> {
        unsafe {
            self.core.AddWebResourceRequestedFilter(
                &HSTRING::from(format!("{ORIGIN}*")),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            )?;
            if matches!(page, Page::Overlay(_)) {
                for kind in [
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA,
                ] {
                    self.core.AddWebResourceRequestedFilter(w!("*"), kind)?;
                }
            }
            self.core.add_WebResourceRequested(
                &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let request = args.Request()?;
                    let mut uri = PWSTR::null();
                    request.Uri(&mut uri)?;
                    let uri = take_pwstr(uri);
                    if !uri.starts_with(ORIGIN)
                        && (uri.starts_with("blob:")
                            || uri.starts_with("data:")
                            || media::safe_url(&uri).is_some())
                    {
                        if uri.starts_with("https://video.twimg.com/") {
                            // WebView2 rétablit le Referer après RemoveHeader, ce qui provoque un 403.
                            request.Headers()?.SetHeader(w!("Referer"), w!(""))?;
                        }
                        return Ok(());
                    }
                    let (status, reason, mime, body) = match asset(page, &uri) {
                        Some((mime, bytes)) => (200, w!("OK"), mime, bytes),
                        None => (404, w!("Not Found"), "text/plain", &b""[..]),
                    };
                    let policy = if matches!(page, Page::Overlay(_)) {
                        PLAYER_POLICY
                    } else {
                        ""
                    };
                    let headers = HSTRING::from(format!(
                        "Content-Type: {mime}; charset=utf-8\r\n{HEADERS}{policy}\r\n"
                    ));
                    let stream = SHCreateMemStream(Some(body));
                    let response =
                        env.CreateWebResourceResponse(stream.as_ref(), status, reason, &headers)?;
                    args.SetResponse(&response)
                })),
                &mut 0,
            )?;
        }
        Ok(())
    }

    pub fn focus(&self) -> Result<()> {
        self.sync_config()?;
        unsafe {
            self.controller
                .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)?;
        }
        Ok(())
    }

    pub fn sync_config(&self) -> Result<()> {
        unsafe {
            let visible =
                IsWindowVisible(self.window).as_bool() && !IsIconic(self.window).as_bool();
            self.controller.SetIsVisible(visible)?;
            if visible {
                self.controller.NotifyParentWindowPositionChanged()?;
                self.resize()?;
            }
        }
        Ok(())
    }

    pub fn resize(&self) -> Result<()> {
        let mut rect = RECT::default();
        unsafe {
            GetClientRect(self.window, &mut rect)?;
            self.controller.SetBounds(rect)?;
        }
        Ok(())
    }

    pub fn post(&self, message: Value) -> Result<()> {
        unsafe {
            self.core
                .PostWebMessageAsJson(&HSTRING::from(message.to_string()))?;
        }
        Ok(())
    }
}

#[test]
fn webview_creation_handles_missing_and_late_callbacks() {
    let (tx, rx) = mpsc::channel::<u8>();
    assert!(wait_for_creation(rx, Duration::from_millis(10)).is_err());
    assert!(tx.send(1).is_err());
    let (tx, rx) = mpsc::channel();
    tx.send(2).unwrap();
    assert_eq!(wait_for_creation(rx, Duration::ZERO).unwrap(), 2);
}

const INSTAGRAM: &str = r#"
(() => {
    let remaining = 20;
    function inspect() {
        const video = document.querySelector('video');
        const src = video?.currentSrc || video?.src;
        const url = src && !src.startsWith('blob:') ? src :
            document.querySelector('meta[property="og:video"],meta[property="og:video:secure_url"]')?.content;
        if (url || !--remaining) chrome.webview.postMessage(url || null);
        else setTimeout(inspect, 500);
    }
    inspect();
})()"#;

#[test]
fn views_have_separate_embedded_assets() {
    assert!(asset(Page::Overlay(0), ORIGIN).is_some());
    for path in [
        "settings",
        "form.js",
        "settings.json",
        "../Cargo.toml",
        "%2e%2e/.git/config",
    ] {
        assert!(asset(Page::Overlay(0), &format!("{ORIGIN}{path}")).is_none());
    }
    assert!(asset(Page::Config, ORIGIN).is_none());
    assert!(asset(Page::Instagram(0), ORIGIN).is_none());
    assert!(asset(Page::Overlay(0), "http://example.org/").is_none());
    assert!(HEADERS.contains("frame-ancestors 'none'"));
}
