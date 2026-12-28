use super::*;
use std::sync::mpsc;
use webview2_com::{
    CapturePreviewCompletedHandler, ExecuteScriptCompletedHandler,
    Microsoft::Web::WebView2::Win32::*, wait_with_pump,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::Com::*,
        UI::{HiDpi::*, Shell::SHCreateStreamOnFileW, WindowsAndMessaging::*},
    },
    core::{HSTRING, Interface, w},
};

fn eval(view: &View, script: &str) -> Result<Value> {
    let (tx, rx) = mpsc::channel();
    unsafe {
        view.core.ExecuteScript(
            &HSTRING::from(script),
            &ExecuteScriptCompletedHandler::create(Box::new(move |hr, json| {
                let _ = tx.send(hr.map(|_| json));
                Ok(())
            })),
        )?;
    }
    Ok(serde_json::from_str(&wait_with_pump(rx)??)?)
}

fn until(
    app: &mut App,
    events: &mpsc::Receiver<Event>,
    condition: impl Fn(&App) -> bool,
) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        while let Ok(event) = events.try_recv() {
            app.handle(event)?;
        }
        app.tick()?;
        if condition(app) {
            return Ok(());
        }
        anyhow::ensure!(
            Instant::now() < end,
            "Délai dépassé, état DOM {:?}",
            eval(
                &app.overlay,
                "[location.href,document.body.innerText, typeof widget]"
            )
        );
        crate::pump(Some(Instant::now() + Duration::from_millis(25)))?;
    }
}

fn pixel(x: i32, y: i32) -> u32 {
    unsafe {
        let dc = GetDC(None);
        let color = GetPixel(dc, x, y);
        ReleaseDC(None, dc);
        color.0
    }
}

fn capture(view: &View, file: &str) -> Result<()> {
    let (tx, rx) = mpsc::channel();
    unsafe {
        let out = SHCreateStreamOnFileW(
            &HSTRING::from(file),
            (STGM_WRITE | STGM_CREATE | STGM_SHARE_EXCLUSIVE).0,
        )?;
        view.core.CapturePreview(
            COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
            &out,
            &CapturePreviewCompletedHandler::create(Box::new(move |hr| {
                let _ = tx.send(hr);
                Ok(())
            })),
        )?;
        wait_with_pump(rx)??;
    }
    Ok(())
}

fn desktop() -> Result<(App, mpsc::Receiver<Event>)> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    let (bus, rx) = Bus::new();
    let dir = PathBuf::from("target").canonicalize()?.join("test-profile");
    let path = dir.join("settings.json");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(&path, "{}")?;
    let mut app = App::new(bus, path, dir.join("cache"), true, None)?;
    app.action(Action::Stop)?;
    assert!(app.expires.is_some());
    Ok((app, rx))
}

#[test]
#[ignore = "Bureau Windows visible sans écran de veille ni fenêtre couvrant la mire"]
fn desktop_transparency() -> Result<()> {
    let (mut app, rx) = desktop()?;
    // Une mire opaque sous la vue permet de vérifier transparence et clics sans capturer le bureau.
    let marker = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("STATIC"),
            None,
            WS_POPUP | WS_VISIBLE | WINDOW_STYLE(6 | 0x100),
            30,
            30,
            50,
            50,
            None,
            None,
            None,
            None,
        )?
    };
    let marker_state = || unsafe {
        let target = WindowFromPoint(POINT { x: 50, y: 50 });
        let mut class = [0u16; 128];
        let len = GetClassNameW(target, &mut class) as usize;
        format!(
            "Mire de transparence, couleur {:x}, fenêtre sous le point {}",
            pixel(50, 50),
            String::from_utf16_lossy(&class[..len])
        )
    };
    until(&mut app, &rx, |a| a.ready && a.clean_at.is_some()).context("Démarrage")?;
    until(&mut app, &rx, |_| pixel(50, 50) == 0xffffff).with_context(marker_state)?;
    eval(
        &app.overlay,
        "document.body.append(document.createElement('div')); document.body.lastChild.style.cssText='position:absolute;width:60px;height:60px;background:red'",
    )?;
    until(&mut app, &rx, |_| {
        pixel(50, 50) & 0xFF > 200 && (pixel(50, 50) >> 8) & 255 < 50
    })
    .with_context(|| format!("Rendu WebView2 visible, couleur {:x}", pixel(50, 50)))?;
    assert_eq!(unsafe { WindowFromPoint(POINT { x: 50, y: 50 }) }, marker);
    eval(&app.overlay, "document.body.lastChild.remove()")?;
    until(&mut app, &rx, |_| pixel(50, 50) == 0xffffff).context("Retour à la transparence")?;
    unsafe {
        DestroyWindow(marker)?;
    }
    app.show(media::parse(r#"{"type":"play_media","text":"Test","author":"Alice"}"#).unwrap())?;
    for corner in [CORNERS[1], CORNERS[2], CORNERS[3], CORNERS[0]] {
        app.action(Action::Position)?;
        until(&mut app, &rx, |a| {
            let xy = eval(&a.overlay, "((r) => [(r.right+8)*devicePixelRatio,(r.top+r.height/2-16)*devicePixelRatio, widget.style.getPropertyValue('--corner')])(author.getBoundingClientRect())").unwrap();
            let mut r = RECT::default();
            unsafe { GetWindowRect(a.desktop.stop,&mut r).unwrap(); }
            let center = POINT { x:(r.left+r.right)/2, y:(r.top+r.bottom)/2 };
            xy[2] == corner && (xy[0].as_f64().unwrap()-f64::from(r.left)).abs()<=1.
                && (xy[1].as_f64().unwrap()-f64::from(r.top)).abs()<=1.
                && unsafe { WindowFromPoint(center) } == a.desktop.stop
        }).context("Alignement de la croix")?;
    }
    app.stop()
}

#[test]
#[ignore = "Bureau Windows interactif et WebView2"]
fn desktop_smoke() -> Result<()> {
    let (mut app, rx) = desktop()?;
    until(&mut app, &rx, |a| a.ready && a.clean_at.is_some()).context("Démarrage")?;
    let old = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_750_000_000);
    std::fs::File::create(&app.cache_marker)?.set_modified(old)?;
    app.action(Action::Settings)?;
    until(&mut app, &rx, |a| {
        eval(a.config.as_ref().unwrap(), "!byId('controls').disabled").unwrap() == true
    })
    .context("Formulaire")?;
    let form = |a: &App, script: &str| eval(a.config.as_ref().unwrap(), script);
    let date_matches = |a: &App| {
        let ms = cache::last_clear_ms(&a.cache_marker).unwrap();
        form(a, &format!("byId('cache-date').textContent.endsWith(new Date({ms}).toLocaleString('fr-FR', {{dateStyle:'short', timeStyle:'short'}}))")).unwrap() == true
    };
    until(&mut app, &rx, date_matches).context("Date du dernier nettoyage au démarrage")?;
    let bounds = form(
        &app,
        "[innerWidth,innerHeight,document.documentElement.scrollHeight]",
    )?;
    println!("Configuration {bounds}");
    capture(
        app.config.as_ref().unwrap(),
        "target/test-profile/configuration.png",
    )?;
    assert!(bounds[1].as_i64().unwrap() < 720 || bounds[2].as_i64() <= bounds[1].as_i64());
    app.change(Change::Scale(1.5))?;
    until(&mut app, &rx, |a| {
        form(
            a,
            r#"(() => {
            const s = byId('sample').getBoundingClientRect();
            const m = document.querySelector('.monitor').getBoundingClientRect();
            return byId('scale').getAttribute('aria-valuetext') === '150 %' &&
                s.left >= m.left && s.top >= m.top && s.right <= m.right && s.bottom <= m.bottom;
        })()"#,
        )
        .unwrap()
            == true
    })
    .context("Aperçu à 150 %")?;
    form(
        &app,
        r#"
        for (const [field, value] of [['volume',37],['scale',95]]) {
            byId(field).value=value; byId(field).dispatchEvent(new Event('input'));
        }
        byId('youtube-format').value='portrait'; byId('youtube-format').dispatchEvent(new Event('change'));
        document.querySelector('[data-position="2"]').click();
    "#,
    )?;
    until(&mut app, &rx, |a| {
        a.settings.position_index == 2 && a.save_at.is_none()
    })
    .context("Sauvegarde")?;
    let settings = Settings::load(&app.path)?;
    assert_eq!(
        (
            settings.volume,
            settings.scale,
            settings.position_index,
            settings.youtube_format
        ),
        (0.37, 0.95, 2, Format::Portrait)
    );
    app.action(Action::Louder)?;
    until(&mut app, &rx, |a| {
        form(a, "byId('volume').value").unwrap() == "47"
    })?;
    form(&app, "byId('preview').click()")?;
    until(&mut app, &rx, |a| {
        eval(&a.overlay, "byId('name').textContent").unwrap() == "APERÇU · LIVECHAT"
    })?;
    assert!(!unsafe { IsWindowVisible(app.desktop.stop) }.as_bool());
    for (state, label, online) in [
        (Connection::Connected, "Bot connecté", true),
        (Connection::Discord(false), "Discord hors ligne", false),
        (Connection::Discord(true), "Discord connecté", true),
        (Connection::Reconnecting, "Reconnexion au bot…", false),
        (
            Connection::Unauthorized,
            "Accès refusé · Vérifiez LIVECHAT_TOKEN",
            false,
        ),
    ] {
        app.handle(Event::Connection(state))?;
        until(&mut app, &rx, |a| {
            form(
                a,
                "[byId('connection').textContent,byId('connection').classList.contains('online')]",
            )
            .unwrap()
                == json!([label, online])
        })?;
    }
    assert_eq!(
        eval(&app.overlay, "byId('name').textContent")?,
        "APERÇU · LIVECHAT"
    );
    form(&app, "byId('reset').click()")?;
    until(&mut app, &rx, |a| {
        a.settings == Settings::default() && a.save_at.is_none()
    })?;
    unsafe {
        SendMessageW(app.desktop.config, WM_CLOSE, None, None);
    }
    assert!(!unsafe { IsWindowVisible(app.desktop.config) }.as_bool());
    until(&mut app, &rx, |a| {
        form(a, "document.hidden").unwrap() == true
    })?;
    app.action(Action::Settings)?;
    until(&mut app, &rx, |a| {
        form(a, "document.hidden").unwrap() == false
    })?;
    app.desktop.hide_settings();

    app.bus.receive(socket::Event::Message(
        r#"{"type":"play_media","text":"<b>texte</b>","author":"Alice"}"#.into(),
    ));
    until(&mut app, &rx, |a| {
        unsafe { IsWindowVisible(a.desktop.stop) }.as_bool()
    })?;
    assert_eq!(
        eval(&app.overlay, "byId('text').innerHTML")?,
        "&lt;b&gt;texte&lt;/b&gt;"
    );
    unsafe {
        SendMessageW(app.desktop.stop, WM_LBUTTONUP, None, None);
    }
    until(&mut app, &rx, |a| {
        !a.active && eval(&a.overlay, "widget.hidden").unwrap() == true
    })?;
    assert!(!unsafe { IsWindowVisible(app.desktop.stop) }.as_bool());
    let old = app.id;
    app.show(media::parse(r#"{"type":"play_media","url":"Bonjour","text":"les amis"}"#).unwrap())?;
    app.player(json!({"event":"ended","id":old}))?;
    app.handle(Event::Resolved(old, None))?;
    assert!(app.active);
    until(&mut app, &rx, |a| {
        eval(&a.overlay, "byId('text').textContent").unwrap() == "Bonjour les amis"
    })?;
    app.expires = Some(Instant::now());
    app.tick()?;
    assert!(!app.active);
    app.show(Chat {
        message_id: Some("345".into()),
        author: "Test".into(),
        text: String::new(),
        avatar: None,
        media: Some(Media::Image(format!("{}fixture.png", webview::ORIGIN))),
        sound: false,
    })?;
    until(&mut app, &rx, |a| !a.loading && a.active).context("Image")?;
    assert_eq!(eval(&app.overlay, "media.firstChild.naturalWidth")?, 256);
    form(&app, "byId('cache').click()")?;
    until(&mut app, &rx, |a| {
        a.clean_at.is_some_and(|t| t <= Instant::now())
    })?;
    assert!(app.active);
    app.handle(Event::Delete("123".into()))?;
    assert!(app.active);
    app.bus.receive(socket::Event::Message(
        r#"{"type":"delete_media","messageId":"345"}"#.into(),
    ));
    until(&mut app, &rx, |a| {
        !a.active && eval(&a.overlay, "widget.hidden").unwrap() == true
    })?;
    until(&mut app, &rx, |a| {
        cache::last_clear_ms(&a.cache_marker).is_some_and(|ms| ms > 1_750_000_000_000)
            && date_matches(a)
            && form(a, "byId('status').textContent").unwrap() == "Cache des médias vidé."
    })
    .context("Nettoyage différé du cache")?;
    app.cache_marker = app.cache_marker.join("inaccessible");
    app.cache_date()?;
    until(&mut app, &rx, |a| {
        form(a, "byId('cache-date').textContent").unwrap() == "Aucun nettoyage enregistré"
    })?;
    app.clean_at = None;
    let before = Instant::now();
    app.cleaning = Some(before);
    app.handle(Event::CacheCleared(before, true))?;
    let hour = Duration::from_secs(3600);
    assert!((before + hour..=Instant::now() + hour).contains(&app.clean_at.unwrap()));
    until(&mut app, &rx, |a| {
        form(a, "byId('status').classList.contains('error') && byId('status').textContent.includes('dans une heure')").unwrap() == true
    })?;
    youtube(&mut app, &rx)?;
    app.flush()?;
    Ok(())
}

#[test]
#[ignore = "Bureau Windows interactif et WebView2"]
fn view_recovers_after_a_crash_or_a_freeze() -> Result<()> {
    let (mut app, rx) = desktop()?;
    until(&mut app, &rx, |a| a.ready && a.clean_at.is_some())?;
    let play = |app: &mut App, text: &str| {
        app.show(
            media::parse(&json!({"type":"play_media","text":text,"author":"A"}).to_string())
                .unwrap(),
        )
    };
    play(&mut app, "Avant")?;
    unsafe {
        app.overlay.core.CallDevToolsProtocolMethod(
            w!("Page.crash"),
            w!("{}"),
            None::<&ICoreWebView2CallDevToolsProtocolMethodCompletedHandler>,
        )?;
    }
    until(&mut app, &rx, |a| !a.ready).context("Plantage signalé")?;
    assert!(!app.active && app.recover_at.is_some());
    // Pendant la relance, les commandes restent sans effet et un message attend.
    app.action(Action::Louder)?;
    app.action(Action::Settings)?;
    assert!(app.config.is_none());
    app.bus.receive(socket::Event::Message(
        r#"{"type":"play_media","text":"Après"}"#.into(),
    ));
    until(&mut app, &rx, |a| a.active).context("Vue relancée après un plantage")?;
    until(&mut app, &rx, |a| {
        eval(&a.overlay, "byId('text').textContent").unwrap() == "Après"
    })?;
    assert_eq!(app.failures, 0);

    // Une vue qui répond remet le compteur à zéro.
    app.ping = None;
    app.watch();
    assert_eq!(app.missed, 1);
    until(&mut app, &rx, |a| a.missed == 0).context("Réponse de la vue")?;
    app.recovered = None;
    app.missed = 3;
    app.ping = None;
    app.watch();
    assert!(!app.ready && app.recover_at.is_some());
    until(&mut app, &rx, |a| a.ready).context("Vue relancée après un gel")?;
    play(&mut app, "Encore")?;
    until(&mut app, &rx, |a| {
        eval(&a.overlay, "byId('text').textContent").unwrap() == "Encore"
    })?;
    app.stop()
}

#[test]
#[ignore = "Bureau Windows interactif et WebView2"]
fn late_signals_and_repaired_settings() -> Result<()> {
    let (mut app, rx) = desktop()?;
    until(&mut app, &rx, |a| a.ready && a.clean_at.is_some())?;

    // Quitter sans rien modifier laisse intact un fichier réparé entre-temps.
    let repaired = r#"{"volume":0.42,"positionIndex":1}"#;
    app.settings = Settings::default();
    app.load_failed = true;
    std::fs::write(&app.path, "{")?;
    app.flush()?;
    assert!(app.load_failed);
    std::fs::write(&app.path, repaired)?;
    app.flush()?;
    assert_eq!(std::fs::read_to_string(&app.path)?, repaired);
    // Une modification part des réglages réparés.
    app.settings = Settings::default();
    app.load_failed = true;
    app.action(Action::Louder)?;
    app.flush()?;
    let saved = Settings::load(&app.path)?;
    assert_eq!((saved.volume, saved.position_index), (0.52, 1));

    // Un nettoyage sans réponse finit par libérer le média en attente.
    app.clean_at = None;
    app.cleaning = Some(Instant::now() + Duration::from_secs(1));
    app.bus.receive(socket::Event::Message(
        r#"{"type":"play_media","text":"Attente"}"#.into(),
    ));
    until(&mut app, &rx, |a| a.media_pending.is_some())?;
    assert!(!app.active);
    until(&mut app, &rx, |a| a.active).context("Média libéré")?;
    assert!(app.cleaning.is_none() && app.clean_at.is_some());

    // Le « ready » d’une vue remplacée ne doit pas consommer le message en attente.
    let old = app.view;
    app.failed("Test");
    app.bus.receive(socket::Event::Message(
        r#"{"type":"play_media","text":"Conservé"}"#.into(),
    ));
    app.handle(Event::Browser(Page::Overlay(old), json!("ready")))?;
    app.handle(Event::Failed(Page::Overlay(old)))?;
    assert!(!app.ready);
    until(&mut app, &rx, |a| a.active).context("Vue relancée")?;
    until(&mut app, &rx, |a| {
        eval(&a.overlay, "byId('text').textContent").unwrap() == "Conservé"
    })?;
    app.stop()
}

#[test]
#[ignore = "Bureau Windows interactif et WebView2"]
fn sound_plays_with_nothing_on_screen() -> Result<()> {
    let (mut app, rx) = desktop()?;
    until(&mut app, &rx, |a| a.ready && a.clean_at.is_some())?;
    let chat = |file: &str| Chat {
        message_id: None,
        author: "Alice".into(),
        text: "Légende".into(),
        avatar: None,
        media: Some(Media::Audio(format!("{}{file}", webview::ORIGIN))),
        sound: true,
    };
    app.show(chat("silence.wav"))?;
    until(&mut app, &rx, |a| {
        a.active
            && a.expires.is_none()
            && eval(
                &a.overlay,
                "media.querySelector('audio')?.currentTime > 0.2",
            )
            .unwrap()
                == true
    })
    .context("Lecture du son")?;
    assert_eq!(eval(&app.overlay, "widget.hidden")?, true);
    assert!(!unsafe { IsWindowVisible(app.desktop.stop) }.as_bool());
    app.change(Change::Volume(0.4))?;
    until(&mut app, &rx, |a| {
        eval(&a.overlay, "media.querySelector('audio').volume").unwrap() == 0.4
    })?;
    until(&mut app, &rx, |a| !a.active).context("Fin du son")?;
    // Un échec reste discret lui aussi.
    app.show(chat("absent.wav"))?;
    until(&mut app, &rx, |a| !a.active).context("Son introuvable")?;
    assert!(app.expires.is_none());
    assert_eq!(eval(&app.overlay, "widget.hidden")?, true);
    Ok(())
}

#[test]
#[ignore = "Bureau Windows interactif et WebView2"]
fn overlay_returns_to_the_front() -> Result<()> {
    let (mut app, rx) = desktop()?;
    until(&mut app, &rx, |a| a.ready)?;
    let above = |a: &App, other: HWND| unsafe {
        let mut hwnd = GetTopWindow(None).unwrap();
        loop {
            if hwnd == a.desktop.overlay || hwnd == other {
                return hwnd == a.desktop.overlay;
            }
            hwnd = GetWindow(hwnd, GW_HWNDNEXT).unwrap();
        }
    };
    let rival = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("STATIC"),
            None,
            WS_POPUP | WS_VISIBLE,
            0,
            0,
            50,
            50,
            None,
            None,
            None,
            None,
        )?
    };
    assert!(!above(&app, rival));
    // La minuterie de la fenêtre suffit, sans nouveau message.
    until(&mut app, &rx, |a| above(a, rival)).context("Retour au premier plan")?;
    unsafe { DestroyWindow(rival)? };
    Ok(())
}

#[test]
#[ignore = "Bureau Windows interactif et WebView2"]
fn cache_during_playback_requests() -> Result<()> {
    let (mut app, rx) = desktop()?;
    until(&mut app, &rx, |a| a.ready && a.clean_at.is_some())?;
    let drain = |app: &mut App| -> Result<()> {
        rx.try_iter().try_for_each(|event| app.handle(event))?;
        app.tick()?;
        Ok(())
    };
    let send = |app: &mut App, kind: &str, id: &str| -> Result<()> {
        app.bus.receive(socket::Event::Message(
            json!({
                "type":kind, "messageId":id, "text":"Test"
            })
            .to_string(),
        ));
        drain(app)
    };
    // Retenir le rappel pour injecter des arrivées et suppressions dans un ordre déterministe.
    let deadline = Instant::now() + cache::TIMEOUT;
    app.clean_at = None;
    app.cleaning = Some(deadline);
    app.handle(Event::CacheCleared(deadline - cache::TIMEOUT, true))?;
    assert_eq!(app.cleaning, Some(deadline));
    send(&mut app, "play_media", "1")?;
    send(&mut app, "play_media", "2")?;
    send(&mut app, "delete_media", "1")?;
    app.form(json!("cache"))?;
    assert!(!app.active && app.clean_at.is_none());
    app.handle(Event::CacheCleared(deadline, true))?;
    drain(&mut app)?;
    assert_eq!(app.message_id.as_deref(), Some("2"));
    let generation = app.id;
    app.handle(Event::Message(1))?;
    app.tick()?;
    assert_eq!(app.id, generation);
    assert!(app.clean_at.unwrap() > Instant::now() + cache::WEEK / 2);
    app.stop()?;

    for action in ["delete", "stop", "shortcut", "preview", "disconnect"] {
        app.clean_at = None;
        app.cleaning = Some(deadline);
        send(&mut app, "play_media", "3")?;
        match action {
            "delete" => send(&mut app, "delete_media", "3")?,
            "disconnect" => app.bus.receive(socket::Event::Disconnected),
            "shortcut" => app.bus.send(Event::Action(Action::Stop)),
            _ => app.bus.send(Event::Browser(Page::Config, json!(action))),
        }
        app.bus.send(Event::CacheCleared(deadline, true));
        drain(&mut app)?;
        assert!(!app.active, "{action}");
    }

    app.clean_at = None;
    app.cleaning = Some(deadline);
    app.bus.send(Event::CacheCleared(deadline, true));
    app.bus.receive(socket::Event::Message(
        r#"{"type":"play_media","messageId":"5","text":"Ancien"}"#.into(),
    ));
    app.bus.send(Event::Action(Action::Stop));
    send(&mut app, "play_media", "6")?;
    assert_eq!(app.message_id.as_deref(), Some("6"));
    app.bus.receive(socket::Event::Disconnected);
    app.bus.receive(socket::Event::Connected);
    drain(&mut app)?;
    assert!(!app.active && app.message_id.is_none());

    let previous = cache::last_clear_ms(&app.cache_marker).unwrap();
    app.clean_at = None;
    app.cleaning = Some(deadline);
    send(&mut app, "play_media", "4")?;
    app.expires = Some(Instant::now());
    app.tick()?;
    assert!(!app.active);
    let before = Instant::now();
    app.handle(Event::CacheCleared(deadline, false))?;
    drain(&mut app)?;
    assert_eq!(app.message_id.as_deref(), Some("4"));
    assert_eq!(cache::last_clear_ms(&app.cache_marker), Some(previous));
    let due = app.clean_at.unwrap();
    let hour = Duration::from_secs(3600);
    assert!((before + hour..=Instant::now() + hour).contains(&due));
    app.form(json!("cache"))?;
    assert!(app.clean_at.is_some_and(|t| t <= Instant::now()));
    Ok(())
}

fn youtube(app: &mut App, events: &mpsc::Receiver<Event>) -> Result<()> {
    eval(
        &app.overlay,
        r#"
        window.YT = {
            PlayerState:{ PLAYING:1, PAUSED:2, BUFFERING:3, ENDED:0 },
            Player:class {
                constructor(mount,options) {
                    this.frame=document.createElement('iframe');
                    mount.replaceWith(this.frame);
                    this.options=options;
                    window.last=this;
                    queueMicrotask(()=> options.events.onReady({ target:this }));
                }
                getOptions(){ return ['captions']; }
                unloadModule(){ this.unloaded=true; }
                setVolume(v){ this.volume=v; }
                getIframe(){ return this.frame; }
                playVideo(){ this.options.events.onStateChange({ data:1 }); }
                destroy(){ this.destroyed=true; }
            }
        }"#,
    )?;
    app.change(Change::Scale(0.3))?;
    app.show(
        media::parse_value(&json!({
            "type":"play_media", "url":"https://youtube.com/shorts/M7lc1UVf-VE?t=90",
            "avatar":format!("{}fixture.png", webview::ORIGIN), "text":"Test"
        }))
        .unwrap(),
    )?;
    until(app, events, |a| a.active && a.expires.is_none()).context("Shorts")?;
    assert_eq!(
        eval(
            &app.overlay,
            "[last.options.host,last.options.playerVars.start,last.volume,last.unloaded]"
        )?,
        json!(["https://www.youtube-nocookie.com", 90, 100, true])
    );
    let size = "Object.values(last.frame.getBoundingClientRect().toJSON()).slice(2,4)";
    let portrait = eval(&app.overlay, size)?;
    println!("Shorts {portrait}");
    assert!(portrait[0].as_f64().unwrap() >= 200. && portrait[0].as_f64() < portrait[1].as_f64());
    app.change(Change::Scale(1.5))?;
    unsafe {
        let dpi = GetDpiForWindow(app.desktop.overlay) as i32;
        SetWindowPos(
            app.desktop.overlay,
            None,
            0,
            0,
            1920 * dpi / 96,
            1080 * dpi / 96,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )?;
    }
    app.overlay.resize()?;
    until(app, events, |a| {
        eval(&a.overlay, "innerHeight===1080 && avatar.naturalWidth>0").unwrap() == true
    })?;
    assert_eq!(
        eval(
            &app.overlay,
            "byId('text').clientHeight >= byId('text').scrollHeight"
        )?,
        true
    );
    app.action(Action::Quieter)?;
    app.change(Change::Format(Format::Landscape))?;
    until(app, events, |a| {
        eval(
            &a.overlay,
            "last.volume===90 && last.frame.offsetWidth>last.frame.offsetHeight",
        )
        .unwrap()
            == true
    })?;
    assert_eq!(eval(&app.overlay, "last===player")?, true);
    eval(&app.overlay, "last.options.events.onError({data:101})")?;
    until(app, events, |a| {
        eval(
            &a.overlay,
            "last.destroyed && byId('text').textContent.includes('101')",
        )
        .unwrap()
            == true
    })?;
    app.notice("Test", "Nouveau", 10)?;
    eval(&app.overlay, "last.options.events.onStateChange({data:0})")?;
    until(app, events, |a| {
        eval(&a.overlay, "byId('text').textContent").unwrap() == "Nouveau"
    })?;
    app.show(
        media::parse(r#"{"type":"play_media","url":"https://youtu.be/M7lc1UVf-VE"}"#).unwrap(),
    )?;
    until(app, events, |a| a.active && a.expires.is_none())?;
    app.post(json!({"frameFailed":true}))?;
    until(app, events, |a| !a.active)?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Accès public à Twitter/X et WebView2"]
async fn twitter_playback() -> Result<()> {
    let twitter = std::env::var("TWITTER_URL")
        .unwrap_or_else(|_| "https://x.com/LucAuffret/status/2107547212154626398".into());
    web_playback(&twitter)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Accès public à TikTok, TikWM et WebView2"]
async fn tiktok_playback() -> Result<()> {
    let url = std::env::var("TIKTOK_URL").unwrap_or_else(|_| {
        "https://www.tiktok.com/@zacksjerryrig/video/6828268207359413509".into()
    });
    web_playback(&url)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Accès public à Instagram et WebView2"]
async fn instagram_playback() -> Result<()> {
    let url = std::env::var("INSTAGRAM_URL")
        .unwrap_or_else(|_| "https://www.instagram.com/reel/DeSNhtdDMtm/".into());
    web_playback(&url)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Accès public à YouTube et WebView2"]
async fn youtube_playback() -> Result<()> {
    let url = std::env::var("YOUTUBE_URL")
        .unwrap_or_else(|_| "https://www.youtube.com/watch?v=M7lc1UVf-VE".into());
    web_playback(&url)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Accès public à Tenor, Giphy et GIFDB et WebView2"]
async fn gif_playback() -> Result<()> {
    let mut failures = Vec::new();
    for (name, url) in [
        (
            "Tenor",
            "https://tenor.com/fr/view/the-rock-stare-thinking-gif-5680807550909397990",
        ),
        ("Giphy", "https://giphy.com/gifs/confused-YsTs5ltWtEhnq"),
        (
            "GIFDB",
            "https://gifdb.com/gif/happy-wednesday-cat-wrapped-in-striped-blanket-04foa6sl3dvu1am0.html",
        ),
    ] {
        if let Err(e) = web_playback(url) {
            failures.push(format!("{name} · {e}"));
        }
    }
    anyhow::ensure!(failures.is_empty(), "{}", failures.join(", "));
    Ok(())
}

fn web_playback(url: &str) -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    let (bus, rx) = Bus::new();
    let dir = PathBuf::from("target").canonicalize()?.join("test-web");
    let mut app = App::new(
        bus,
        dir.join("settings.json"),
        dir.join("cache"),
        true,
        None,
    )?;
    app.settings = Settings::default();
    unsafe {
        app.overlay
            .core
            .cast::<ICoreWebView2_8>()?
            .SetIsMuted(true)?;
        SetLayeredWindowAttributes(app.desktop.overlay, COLORREF(0), 0, LWA_ALPHA)?;
    }
    until(&mut app, &rx, |a| a.ready && a.clean_at.is_some())?;
    let raw = json!({"type":"play_media","url":url,"author":"Test"}).to_string();
    let chat = media::parse(&raw).unwrap();
    let gif = matches!(chat.media, Some(Media::Gif(_)));
    let playing = if gif {
        "media.querySelector('img')?.naturalWidth > 0"
    } else if matches!(chat.media, Some(Media::YouTube { .. })) {
        "player?.getPlayerState?.() === 1 && player.getCurrentTime() > 0.3 && new URL(player.getIframe().src).hostname === 'www.youtube-nocookie.com'"
    } else {
        "((v)=>!!v && !v.paused && v.videoWidth > 0 && v.currentTime > 0.3)(media.querySelector('video'))"
    };
    app.show(chat)?;
    let end = Instant::now() + Duration::from_secs(52);
    while Instant::now() < end && app.active {
        for event in rx.try_iter() {
            if matches!(event, Event::Browser(Page::Overlay(_), ref e) if e["event"]=="bounds") {
                continue;
            }
            app.handle(event)?;
        }
        app.tick()?;
        if !app.loading && app.active && eval(&app.overlay, playing)? == true {
            if gif {
                println!(
                    "GIF chargé, dimensions {}",
                    eval(
                        &app.overlay,
                        "[media.firstChild.naturalWidth, media.firstChild.naturalHeight]"
                    )?
                );
                return app.stop();
            }
            let clock =
                "player ? player.getCurrentTime() : media.querySelector('video')?.currentTime";
            let first = eval(&app.overlay, clock)?
                .as_f64()
                .context("Temps de lecture indisponible")?;
            app.action(Action::Quieter)?;
            until(&mut app, &rx, |a| {
                eval(
                    &a.overlay,
                    "player ? player.getVolume()===90 : media.querySelector('video')?.volume===0.9",
                )
                .unwrap()
                    == true
            })?;
            until(&mut app, &rx, |a| {
                eval(&a.overlay, clock)
                    .unwrap()
                    .as_f64()
                    .is_some_and(|t| t > first + 0.5)
            })
            .context("La lecture doit continuer après le changement de volume")?;
            if eval(&app.overlay, "!!media.querySelector('video')")? == true {
                eval(&app.overlay, "media.querySelector('video').pause()")?;
                until(&mut app, &rx, |a| a.loading && a.expires.is_some())?;
                eval(&app.overlay, "media.querySelector('video').play()")?;
                until(&mut app, &rx, |a| !a.loading && a.expires.is_none())?;
            }
            println!("Lecture confirmée, volume 90 %, vidéo en progression");
            return app.stop();
        }
        crate::pump(Some(Instant::now() + Duration::from_millis(100)))?;
    }
    anyhow::bail!(
        "Échec de lecture {}",
        eval(&app.overlay, "byId('text').textContent")?
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Intégration facultative avec le dépôt du bot, LIVECHAT_BOT_DIR et Node.js"]
async fn livechat_relay() -> Result<()> {
    use futures_util::StreamExt;
    use std::{
        io::{BufRead, BufReader, Write},
        process::{Command, Stdio},
    };
    use tokio_tungstenite::tungstenite::http::StatusCode;

    let dir =
        std::env::var_os("LIVECHAT_BOT_DIR").context("LIVECHAT_BOT_DIR est requis pour ce test")?;
    let mut node = Command::new("node")
        .current_dir(dir)
        .env_remove("DISCORD_TOKEN").env_remove("LIVECHAT_TOKEN")
        .stdin(Stdio::piped()).stdout(Stdio::piped())
        .args(["-e", r#"
            const {createRelay} = require('./index');
            const client = new (require('node:events').EventEmitter)();
            const relay = createRelay(client, {token:'test-secret'});
            const msg = {channelId:'45',guildId:'67',channel:{name:'livechat'},
                author:{bot:false,displayName:'Élodie',displayAvatarURL:()=>null},
                attachments:new Map(),reply:async()=>{}};
            setTimeout(()=>process.exit(1), 20000).unref();
            relay.listen(0,'127.0.0.1').then(({port})=>console.log(port));
            process.stdin.once('data',()=>{
                client.emit('clientReady');
                client.emit('messageCreate',{...msg,id:'123',content:'!livechat Salut 👋'});
                client.emit('messageDelete',{id:'123'});
                client.emit('messageCreate',{...msg,id:'124',content:'Regarde https://youtu.be/M7lc1UVf-VE?t=30 ici'});
                client.emit('messageCreate',{...msg,id:'125',content:'Pièce jointe',
                    attachments:new Map([['1',{url:'https://example.org/movie',contentType:'video/mp4'}]])});
                client.emit('messageCreate',{...msg,id:'126',content:'',
                    attachments:new Map([['1',{url:'https://example.org/voice-message.ogg',contentType:'audio/ogg'}]])});
                client.emit('shardDisconnect');
            });
            process.stdin.on('end',()=>relay.close());
        "#]).spawn()?;
    let mut line = String::new();
    BufReader::new(node.stdout.take().unwrap()).read_line(&mut line)?;
    let url = format!("ws://127.0.0.1:{}", line.trim().parse::<u16>()?);
    let refused = socket::connect(&url, None).await.unwrap_err();
    assert_eq!(
        refused.downcast_ref::<StatusCode>(),
        Some(&StatusCode::UNAUTHORIZED)
    );
    let mut ws = socket::connect(&url, Some("test-secret")).await?;
    node.stdin.as_mut().unwrap().write_all(b"go\n")?;
    let (bus, rx) = Bus::new();
    for i in 0..8 {
        let frame = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await?
            .context("Relais interrompu")??;
        bus.receive(socket::Event::Message(frame.into_text()?.to_string()));
        match (i, rx.try_recv()?) {
            (0 | 7, Event::Connection(Connection::Discord(false)))
            | (1, Event::Connection(Connection::Discord(true))) => (),
            (2, Event::Message(generation)) => {
                let chat = bus.latest(generation).unwrap();
                assert_eq!(chat.message_id.as_deref(), Some("123"));
                assert_eq!(
                    (chat.author.as_str(), chat.text.as_str()),
                    ("Élodie", "Salut 👋")
                );
            }
            (3, Event::Delete(id)) => assert_eq!(id, "123"),
            (4, Event::Message(generation)) => {
                let chat = bus.latest(generation).unwrap();
                assert_eq!(chat.text, "Regarde ici");
                assert!(matches!(chat.media, Some(Media::YouTube { start: 30, .. })));
            }
            (5, Event::Message(generation)) => {
                let chat = bus.latest(generation).unwrap();
                assert_eq!(chat.text, "Pièce jointe");
                assert!(matches!(chat.media, Some(Media::Video(_))))
            }
            (6, Event::Message(generation)) => {
                let chat = bus.latest(generation).unwrap();
                assert!(chat.sound && matches!(chat.media, Some(Media::Audio(_))));
            }
            _ => anyhow::bail!("Événement du bot inattendu à l’index {i}"),
        }
    }
    ws.close(None).await?;
    anyhow::ensure!(node.wait()?.success(), "Échec de l’arrêt du relais local");
    Ok(())
}
