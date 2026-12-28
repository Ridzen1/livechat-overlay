use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment;

use crate::{
    Bus, Connection, Event, autorun, cache,
    desktop::Desktop,
    media::{self, Chat, Media},
    settings::{Change, Format, Settings},
    socket,
    tray::Action,
    update,
    webview::{self, Page, View},
};

const RECOVERY_PAUSE: Duration = Duration::from_secs(10);
const MAX_FAILURES: u32 = 5;

const CORNERS: [&str; 4] = ["top right", "bottom right", "bottom left", "top left"];
const LABELS: [&str; 4] = ["HAUT DROITE", "BAS DROITE", "BAS GAUCHE", "HAUT GAUCHE"];

#[cfg(test)]
#[path = "native_test.rs"]
mod native_test;

#[test]
fn minimum_youtube_frame_and_format_override() {
    let mut settings = Settings {
        scale: 0.3,
        ..Default::default()
    };
    for (format, short, portrait) in [
        (Format::Auto, true, true),
        (Format::Auto, false, false),
        (Format::Portrait, false, true),
        (Format::Landscape, true, false),
    ] {
        settings.youtube_format = format;
        let frame = layout(&settings, short);
        let height = frame["min"].as_f64().unwrap() * settings.scale;
        let width = height * frame["ratio"].as_f64().unwrap();
        assert!(width >= 200.0 && height >= 200.0);
        assert_eq!(height > width, portrait);
    }
}

fn layout(s: &Settings, short: bool) -> Value {
    let portrait =
        s.youtube_format == Format::Portrait || (s.youtube_format == Format::Auto && short);
    let ratio: f64 = if portrait { 9.0 / 16.0 } else { 16.0 / 9.0 };
    json!({
        "settings": s, "corner": CORNERS[s.position_index as usize],
        "ratio": ratio, "min": (200.0 / ratio.min(1.0) / s.scale).ceil(),
        "max": if portrait { 600 } else { 450 }
    })
}

pub struct App {
    // Les vues doivent être détruites avant leurs fenêtres parentes.
    overlay: View,
    config: Option<View>,
    instagram: Option<View>,
    env: ICoreWebView2Environment,
    desktop: Desktop,
    bus: Bus,
    path: PathBuf,
    cache: PathBuf,
    cache_marker: PathBuf,
    clean_at: Option<Instant>,
    cleaning: Option<Instant>,
    view: u64,
    media_pending: Option<u64>,
    settings: Settings,
    revision: u64,
    save_at: Option<Instant>,
    load_failed: bool,
    unsaved: bool,
    connection: Connection,
    token: Option<String>,
    announced: bool,
    test: bool,
    ready: bool,
    started: bool,
    failures: u32,
    recovered: Option<Instant>,
    recover_at: Option<Instant>,
    ping: Option<Instant>,
    missed: u8,
    id: u64,
    active: bool,
    message_id: Option<String>,
    short: bool,
    sound: bool,
    resolving: Option<JoinHandle<()>>,
    expires: Option<Instant>,
    loading: bool,
}

impl App {
    pub fn new(
        bus: Bus,
        path: PathBuf,
        cache: PathBuf,
        test: bool,
        token: Option<String>,
    ) -> Result<Self> {
        let settings = Settings::load(&path);
        let cache_marker = cache.with_file_name("cache-cleared");
        let clean_at = Instant::now() + cache::delay(&cache_marker);
        let desktop = Desktop::new(bus.clone(), test)?;
        let env = webview::environment(&cache)
            .context("Vérifiez l’installation du runtime Microsoft Edge WebView2.")?;
        let overlay = View::new(&env, desktop.overlay, Page::Overlay(0), bus.clone(), None)?;
        Ok(Self {
            overlay,
            config: None,
            instagram: None,
            env,
            desktop,
            bus,
            path,
            cache,
            cache_marker,
            clean_at: Some(clean_at),
            cleaning: None,
            view: 0,
            media_pending: None,
            load_failed: settings.is_err(),
            unsaved: false,
            settings: settings.unwrap_or_default(),
            revision: 0,
            save_at: None,
            connection: Connection::Connecting,
            token,
            announced: false,
            test,
            ready: false,
            started: false,
            failures: 0,
            recovered: None,
            recover_at: None,
            ping: None,
            missed: 0,
            id: 0,
            active: false,
            message_id: None,
            short: false,
            sound: false,
            resolving: None,
            expires: Some(Instant::now() + Duration::from_secs(30)),
            loading: false,
        })
    }

    fn config_post(&self, value: Value) -> Result<()> {
        // Une vue arrêtée ne reçoit plus rien, ProcessFailed la fermera ensuite.
        if let Some(view) = &self.config
            && let Err(error) = view.post(value)
        {
            eprintln!("[Configuration] {error:#}");
        }
        Ok(())
    }

    fn post(&self, value: Value) -> Result<()> {
        // Une vue arrêtée ne doit pas fermer l’application, watch() la recréera.
        if self.ready
            && let Err(error) = self.overlay.post(value)
        {
            eprintln!("[Overlay] {error:#}");
        }
        Ok(())
    }

    /// Programme la recréation de la vue. Les signalements d’un même arrêt sont regroupés.
    fn failed(&mut self, reason: &str) {
        if self.recover_at.is_some() {
            return;
        }
        eprintln!("[Overlay] {reason}, relance de la vue");
        self.clear();
        self.ready = false;
        self.view += 1;
        self.cleaning = None;
        // Le rappel d’un nettoyage en cours peut être perdu avec le moteur.
        self.clean_at
            .get_or_insert_with(|| Instant::now() + cache::RETRY);
        let soon = Instant::now() + Duration::from_millis(500);
        self.recover_at = Some(
            self.recovered
                .map_or(soon, |last| soon.max(last + RECOVERY_PAUSE)),
        );
    }

    fn recover(&mut self) -> Result<()> {
        self.recover_at = None;
        self.recovered = Some(Instant::now());
        self.failures += 1;
        anyhow::ensure!(
            self.failures <= MAX_FAILURES,
            "La vue de l’overlay ne répond pas. Relancez Livechat Overlay."
        );
        // Le navigateur a pu s’arrêter avec la vue, son environnement doit être recréé aussi.
        let created = webview::environment(&self.cache).and_then(|env| {
            let view = View::new(
                &env,
                self.desktop.overlay,
                Page::Overlay(self.view),
                self.bus.clone(),
                None,
            )?;
            Ok((env, view))
        });
        match created {
            Ok((env, view)) => {
                self.env = env;
                self.overlay = view;
                self.expires = Some(Instant::now() + Duration::from_secs(30));
            }
            Err(error) => self.failed(&format!("{error:#}")),
        }
        Ok(())
    }

    fn watch(&mut self) {
        self.desktop.raise();
        // Après un gel, plusieurs contrôles en retard ne comptent que pour un.
        if !self.ready
            || self
                .ping
                .is_some_and(|t| t.elapsed() < Duration::from_secs(4))
        {
            return;
        }
        if self.missed >= 3 {
            self.failed("Vue bloquée");
            return;
        }
        self.missed += 1;
        self.ping = Some(Instant::now());
        if let Err(error) = self.overlay.post(json!({"ping":true})) {
            self.failed(&format!("{error:#}"));
        }
    }

    fn connection(&self) -> Result<()> {
        let (label, online) = match self.connection {
            Connection::Connecting => ("Connexion au bot…", false),
            Connection::Connected => ("Bot connecté", true),
            Connection::Discord(true) => ("Discord connecté", true),
            Connection::Discord(false) => ("Discord hors ligne", false),
            Connection::Reconnecting => ("Reconnexion au bot…", false),
            Connection::Unauthorized => ("Accès refusé · Vérifiez LIVECHAT_TOKEN", false),
        };
        self.config_post(json!({ "connection":label, "online":online }))
    }

    fn refresh(&self) -> Result<()> {
        let mut state = layout(&self.settings, self.short);
        if self.ready {
            self.post(state.clone())?;
        }
        state["revision"] = json!(self.revision);
        self.config_post(state)
    }

    fn status(&self, message: &str) -> Result<()> {
        if self.load_failed || self.unsaved {
            self.config_post(json!({"error":true, "status":"Réglages non enregistrés. Vérifiez le fichier settings.json."}))
        } else {
            self.config_post(json!({"status":message}))
        }
    }

    /// Reprend un fichier illisible au démarrage puis réparé, au lieu de l’écraser.
    fn reload(&mut self) {
        if self.load_failed
            && let Ok(saved) = Settings::load(&self.path)
        {
            self.settings.adopt(saved);
            self.load_failed = false;
        }
    }

    pub fn flush(&mut self) -> Result<()> {
        self.reload();
        if self.save_at.take().is_some() || self.unsaved {
            self.unsaved = true;
            self.settings
                .save(&self.path)
                .context("Impossible d’enregistrer les réglages")?;
            self.unsaved = false;
        }
        Ok(())
    }

    pub fn tick(&mut self) -> Result<Option<Instant>> {
        let now = Instant::now();
        if self.save_at.is_some_and(|t| t <= now) {
            let failed = self.flush().is_err();
            self.status("Réglages enregistrés.")?;
            if failed {
                self.post(json!({"osd":"ÉCHEC DE L’ENREGISTREMENT"}))?;
            }
        }
        if self.expires.is_some_and(|t| t <= now) {
            if !self.ready {
                self.failed("Aucune réponse au chargement");
            } else if self.loading {
                self.error("Délai de chargement dépassé")?;
            } else {
                self.stop()?;
            }
        }
        // Sans réponse de WebView2, abandonner pour ne pas retenir les médias.
        if let Some(deadline) = self.cleaning.filter(|t| *t <= now) {
            self.handle(Event::CacheCleared(deadline, false))?;
        }
        // Attendre la fin du nettoyage et traiter les commandes d’arrêt déjà reçues.
        if self.recover_at.is_some_and(|t| t <= now) {
            self.recover()?;
        }
        if self.ready
            && self.clean_at.is_some()
            && let Some(generation) = self.media_pending.take()
            && let Some(chat) = self.bus.latest(generation)
        {
            self.show(chat)?;
        }
        let mut next = [self.save_at, self.expires, self.recover_at, self.cleaning]
            .into_iter()
            .flatten()
            .min();
        if self.ready
            && !self.active
            && let Some(due) = self.clean_at
        {
            if due <= now {
                self.clean_at = None;
                let deadline = now + cache::TIMEOUT;
                self.cleaning = Some(deadline);
                next = Some(next.map_or(deadline, |t| t.min(deadline)));
                if cache::clear(&self.overlay.core, self.bus.clone(), deadline).is_err() {
                    self.bus.send(Event::CacheCleared(deadline, false));
                }
            } else {
                next = Some(next.map_or(due, |t| t.min(due)));
            }
        }
        Ok(next)
    }

    fn change(&mut self, change: Change) -> Result<()> {
        if self.settings.apply(change) {
            self.save_at = Some(Instant::now() + Duration::from_millis(180));
            self.status("Enregistrement…")?;
        }
        self.refresh()
    }

    fn open_settings(&mut self) -> Result<()> {
        if !self.ready {
            return Ok(());
        }
        if self.config.is_none() {
            self.config = Some(View::new(
                &self.env,
                self.desktop.config,
                Page::Config,
                self.bus.clone(),
                None,
            )?);
        }
        self.desktop.open_settings();
        if let Some(view) = &self.config {
            view.focus()?;
        }
        Ok(())
    }

    fn action(&mut self, action: Action) -> Result<()> {
        self.reload();
        let step = |v: f64, up| ((v * 100.0).round() + if up { 10.0 } else { -10.0 }) / 100.0;
        let s = &self.settings;
        let (change, label, level) = match action {
            Action::Settings => {
                if let Err(error) = self.open_settings() {
                    eprintln!("[Configuration] {error:#}");
                    self.config = None;
                    self.desktop.hide_settings();
                    self.post(json!({"osd":"CONFIGURATION INDISPONIBLE"}))?;
                }
                return Ok(());
            }
            Action::Stop => return self.stop(),
            Action::Position => {
                let i = (s.position_index + 1) % 4;
                (Change::Position(i), LABELS[i as usize].to_owned(), None)
            }
            Action::Larger | Action::Smaller => {
                let v = step(s.scale, action == Action::Larger).clamp(0.3, 1.5);
                (
                    Change::Scale(v),
                    format!("ZOOM {:.0} %", v * 100.0),
                    Some((v - 0.3) / 1.2),
                )
            }
            Action::Louder | Action::Quieter => {
                let v = step(s.volume, action == Action::Louder).clamp(0.0, 1.0);
                (
                    Change::Volume(v),
                    format!("VOLUME {:.0} %", v * 100.0),
                    Some(v),
                )
            }
            Action::Update => {
                let path = self.update_path();
                tokio::spawn(async move { update::check(&path, true).await });
                return Ok(());
            }
            Action::Quit => return Ok(()),
        };
        self.change(change)?;
        self.post(json!({"osd":label, "level":level.map(|v| (v*10.0).round()*10.0)}))
    }

    fn update_path(&self) -> PathBuf {
        self.path.with_file_name("update-check.json")
    }

    fn cache_date(&self) -> Result<()> {
        self.config_post(json!({"lastClear":cache::last_clear_ms(&self.cache_marker)}))
    }

    fn login_state(&self) -> Result<()> {
        self.config_post(json!({"login":if self.test { None } else { autorun::enabled().ok() }}))
    }

    fn form(&mut self, data: Value) -> Result<()> {
        self.reload();
        match data.as_str() {
            Some("ready") => {
                self.revision = 0;
                self.refresh()?;
                self.connection()?;
                self.cache_date()?;
                self.login_state()?;
                self.status("Réglages appliqués en direct.")
            }
            Some("preview") => {
                self.notice("APERÇU · LIVECHAT", "Votre overlay apparaît ici !", 10)?;
                self.status("Message de test affiché pendant 10 secondes.")
            }
            Some("stop") => {
                self.stop()?;
                self.status("Média arrêté.")
            }
            Some("cache") => {
                if self.clean_at.is_some() {
                    self.clean_at = Some(Instant::now());
                }
                self.status(if self.active {
                    "Le cache sera vidé après la lecture."
                } else {
                    "Nettoyage du cache…"
                })
            }
            _ => {
                if let Some(enabled) = data["login"].as_bool()
                    && !self.test
                {
                    let result = autorun::set(enabled);
                    let actual = autorun::enabled().ok();
                    if result.is_err() || actual != Some(enabled) {
                        return self.config_post(json!({"login":actual, "status":"Échec. Vérifiez les applications de démarrage dans Windows.", "error":true}));
                    }
                    self.status("Démarrage Windows mis à jour.")?;
                } else if let Ok(change) = serde_json::from_value(data["change"].clone()) {
                    self.revision = data["revision"].as_u64().unwrap_or_default();
                    self.change(change)?;
                }
                Ok(())
            }
        }
    }

    fn clear(&mut self) {
        self.id += 1;
        self.desktop.hide_stop();
        self.active = false;
        self.message_id = None;
        self.short = false;
        self.sound = false;
        self.expires = None;
        self.loading = false;
        self.instagram = None;
        if let Some(task) = self.resolving.take() {
            task.abort();
        }
    }

    fn stop(&mut self) -> Result<()> {
        if !self.ready {
            return Ok(());
        }
        self.clear();
        self.post(json!({"id":self.id,"show":null}))
    }

    fn timer(&mut self, seconds: u64, loading: bool) {
        self.loading = loading;
        self.expires = Some(Instant::now() + Duration::from_secs(seconds));
    }

    fn notice(&mut self, author: &str, text: &str, seconds: u64) -> Result<()> {
        if !self.ready {
            return Ok(());
        }
        self.clear();
        self.desktop.show_overlay()?;
        self.timer(seconds, false);
        self.post(json!({"id":self.id, "active":false, "show":{"author":author,"text":text}}))
    }

    fn error(&mut self, message: &str) -> Result<()> {
        // Un son ne doit rien afficher, même en cas d’échec.
        if self.sound {
            eprintln!("[Son] {message}");
            return self.stop();
        }
        self.notice("MÉDIA", message, 5)
    }

    fn show(&mut self, mut chat: Chat) -> Result<()> {
        self.clear();
        self.desktop.show_overlay()?;
        let id = self.id;
        self.active = true;
        self.message_id = chat.message_id.take();
        let media = chat.media.take();
        self.sound = chat.sound;
        self.short = matches!(media, Some(Media::YouTube { portrait: true, .. }));
        self.timer(30, true);
        let mut data = layout(&self.settings, self.short);
        data["id"] = json!(id);
        data["show"] = json!(chat);
        data["active"] = json!(!self.sound);
        data["sound"] = json!(self.sound);
        match media {
            None => self.timer(10, false),
            Some(Media::Invalid) => return self.error("Adresse du média invalide"),
            Some(source @ (Media::Twitter(_) | Media::TikTok(_) | Media::Gif(_))) => {
                let sender = self.bus.clone();
                self.resolving = Some(tokio::spawn(async move {
                    sender.send(Event::Resolved(id, media::resolve(source).await));
                }));
            }
            Some(Media::Instagram(url)) => {
                self.post(data)?;
                self.timer(20, true);
                match View::new(
                    &self.env,
                    self.desktop.overlay,
                    Page::Instagram(id),
                    self.bus.clone(),
                    Some(url),
                ) {
                    Ok(view) => self.instagram = Some(view),
                    Err(_) => return self.error("Instagram indisponible"),
                }
                return Ok(());
            }
            Some(source) => data["source"] = json!(source),
        }
        self.post(data)
    }

    fn resolved(&mut self, source: Option<Media>) -> Result<()> {
        self.resolving = None;
        self.instagram = None;
        let Some(source @ (Media::Video(_) | Media::Image(_))) = source else {
            return self.error("Média introuvable ou accès refusé");
        };
        self.timer(30, true);
        self.post(json!({"id":self.id, "source":source}))
    }

    fn player(&mut self, data: Value) -> Result<()> {
        if data == "pong" {
            self.missed = 0;
            return Ok(());
        }
        if data == "ready" && !self.ready {
            self.ready = true;
            self.failures = 0;
            self.missed = 0;
            self.expires = None;
            self.refresh()?;
            self.desktop.show_overlay()?;
            // La connexion au bot survit à une relance de la vue.
            if !self.test && !std::mem::replace(&mut self.started, true) {
                if !cfg!(debug_assertions) {
                    if autorun::migrate(&self.path).is_err() {
                        self.post(json!({"osd":"ÉCHEC DU TRANSFERT DU DÉMARRAGE WINDOWS"}))?;
                    } else if autorun::enable_by_default(&self.path).is_err() {
                        self.post(json!({"osd":"DÉMARRAGE AVEC WINDOWS NON ACTIVÉ"}))?;
                    }
                    if self.config.is_some() {
                        self.login_state()?;
                    }
                }
                if !cfg!(debug_assertions) {
                    let path = self.update_path();
                    tokio::spawn(async move { update::run(&path).await });
                }
                let sender = self.bus.clone();
                tokio::spawn(socket::run(self.token.take(), move |event| {
                    sender.receive(event)
                }));
            }
            return Ok(());
        }
        if data["id"].as_u64() != Some(self.id) || !self.active {
            return Ok(());
        }
        match data["event"].as_str() {
            Some("bounds") => {
                if let (Some(x), Some(y)) = (data["x"].as_f64(), data["y"].as_f64()) {
                    self.desktop.show_stop(x, y)?;
                }
            }
            Some("ended") => self.stop()?,
            Some("loaded") => self.timer(10, false),
            Some("playing") => {
                self.expires = None;
                self.loading = false;
            }
            Some("waiting") if !self.loading => self.timer(30, true),
            Some("blocked") => self.error("Lecture automatique bloquée")?,
            Some("error") => match data["code"].as_i64() {
                Some(code @ (101 | 150)) => self.error(&format!(
                    "YouTube · Connexion requise ou intégration refusée (code {code})"
                ))?,
                Some(code) => self.error(&format!("YouTube indisponible (code {code})"))?,
                None => self.error("Impossible de lire ce média")?,
            },
            _ => {}
        }
        Ok(())
    }

    pub fn handle(&mut self, event: Event) -> Result<()> {
        match event {
            Event::Action(action) => self.action(action)?,
            Event::Resize => {
                if let Some(view) = &self.config
                    && let Err(error) = view.sync_config()
                {
                    eprintln!("[Configuration] {error:#}");
                }
            }
            Event::Watch => self.watch(),
            Event::Screen => {
                if self.ready {
                    self.desktop.show_overlay()?;
                    if let Err(error) = self.overlay.resize() {
                        eprintln!("[Overlay] {error:#}");
                    }
                }
                self.refresh()?;
            }
            Event::Browser(Page::Overlay(view), data) if view == self.view => self.player(data)?,
            Event::Browser(Page::Config, data) => self.form(data)?,
            Event::Browser(Page::Instagram(id), value)
                if id == self.id && self.instagram.is_some() =>
            {
                self.resolved(value.as_str().and_then(media::instagram_video))?;
            }
            Event::Resolved(id, source) if id == self.id && self.resolving.is_some() => {
                self.resolved(source)?
            }
            Event::Failed(Page::Instagram(id)) if id == self.id && self.instagram.is_some() => {
                self.error("Instagram indisponible")?
            }
            Event::Resolved(..)
            | Event::Browser(Page::Instagram(_), _)
            | Event::Failed(Page::Instagram(_)) => {}
            Event::Failed(Page::Config) => {
                self.config = None;
                self.desktop.hide_settings();
            }
            Event::Failed(Page::Overlay(view)) if view == self.view => {
                self.failed("Moteur WebView2 arrêté")
            }
            // Signal tardif d’une vue déjà remplacée.
            Event::Browser(Page::Overlay(_), _) | Event::Failed(Page::Overlay(_)) => {}
            Event::CacheCleared(deadline, ok) => {
                // Un ancien nettoyage peut répondre pendant la tentative suivante.
                if self.cleaning != Some(deadline) {
                    return Ok(());
                }
                self.cleaning = None;
                if ok && cache::record(&self.cache_marker).is_ok() {
                    self.clean_at = Some(Instant::now() + cache::WEEK);
                    self.cache_date()?;
                    self.status("Cache des médias vidé.")?;
                } else {
                    self.clean_at = Some(Instant::now() + cache::RETRY);
                    let reason = if ok {
                        "Cache vidé, date non enregistrée."
                    } else {
                        "Échec du nettoyage."
                    };
                    self.config_post(json!({"error":true,"status":format!("{reason} Nouvel essai dans une heure.")}))?;
                }
            }
            Event::Message(generation) => self.media_pending = Some(generation),
            Event::Delete(id) => {
                if self.message_id.as_deref() == Some(&id) {
                    self.stop()?;
                }
            }
            Event::Connection(state) => {
                let previous = self.connection;
                self.connection = state;
                // Une suppression Discord pendant la coupure ne sera pas rejouée.
                if state.offline() && self.message_id.is_some() {
                    self.stop()?;
                }
                self.connection()?;
                if state == Connection::Unauthorized && previous != state {
                    self.post(json!({"osd":"ACCÈS REFUSÉ · VÉRIFIEZ LIVECHAT_TOKEN"}))?;
                }
                if state == Connection::Connected && !self.announced {
                    self.announced = true;
                    if !self.active && self.expires.is_none() {
                        self.notice("SYSTÈME", "Overlay Livechat actif !", 5)?;
                    }
                }
            }
        }
        Ok(())
    }
}
