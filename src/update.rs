use std::{
    fs,
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result};
use serde_json::{Value, json};
use url::Url;
use windows::{
    Win32::{
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR, w},
};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const LATEST: &str = "https://api.github.com/repos/Ridzen1/livechat-overlay/releases/latest";
const PAGE: &str = "https://github.com/Ridzen1/livechat-overlay/releases/latest";
const FIRST_CHECK: Duration = Duration::from_secs(15);
const PERIOD: Duration = Duration::from_secs(6 * 60 * 60);

static BUSY: AtomicBool = AtomicBool::new(false);
static OFFERED: Mutex<Option<String>> = Mutex::new(None);

#[derive(Debug, PartialEq)]
struct Update {
    version: String,
    notes: String,
    url: String,
    direct: bool,
}

/// Accepte « 2.1 », « v2.1.0 » ou « 1.07 ».
fn parse_version(raw: &str) -> Option<[u64; 3]> {
    let raw = raw.trim();
    let mut version = [0; 3];
    for (i, part) in raw
        .strip_prefix(['v', 'V'])
        .unwrap_or(raw)
        .split('.')
        .enumerate()
    {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *version.get_mut(i)? = part.parse().ok()?;
    }
    Some(version)
}

// Seuls les liens GitHub sont ouverts, jamais une adresse arbitraire.
fn github_url(raw: &Value) -> Option<String> {
    let url = Url::parse(raw.as_str()?).ok()?;
    (url.scheme() == "https"
        && url.host_str() == Some("github.com")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.into())
}

fn newer(release: &Value, current: &str) -> Result<Option<Update>> {
    if release["draft"] == true || release["prerelease"] == true {
        return Ok(None);
    }
    let tag = release["tag_name"]
        .as_str()
        .context("Tag GitHub absent")?
        .trim();
    let published = parse_version(tag).context("Tag GitHub non reconnu")?;
    if published <= parse_version(current).context("Version installée non reconnue")? {
        return Ok(None);
    }
    // Une release peut aussi contenir les symboles de débogage ou une autre architecture.
    let pick = |wanted: fn(&str) -> bool| {
        release["assets"].as_array()?.iter().find_map(|asset| {
            let usable = wanted(&asset["name"].as_str()?.to_ascii_lowercase())
                && asset["size"].as_u64().is_some_and(|size| size > 0)
                && asset["state"] == "uploaded";
            usable.then(|| github_url(&asset["browser_download_url"]))?
        })
    };
    let download = pick(|name| name == "livechat-overlay.exe").or_else(|| {
        pick(|name| {
            matches!(
                name,
                "livechat-overlay-windows-x64.zip" | "livechat-overlay.zip" | "livechat.zip"
            )
        })
    });
    Ok(Some(Update {
        version: tag.trim_start_matches(['v', 'V']).to_owned(),
        notes: release["body"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .chars()
            .take(600)
            .collect(),
        direct: download.is_some(),
        url: download
            .or_else(|| github_url(&release["html_url"]))
            .unwrap_or_else(|| PAGE.to_owned()),
    }))
}

async fn latest() -> Result<Value> {
    let response = reqwest::Client::builder()
        .user_agent("livechat-overlay-updater")
        .timeout(Duration::from_secs(15))
        .https_only(true)
        .build()?
        .get(LATEST)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await?
        .error_for_status()?;
    Ok(serde_json::from_slice(&response.bytes().await?)?)
}

fn skipped(path: &Path) -> Option<String> {
    let data: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    data["skippedVersion"].as_str().map(str::to_owned)
}

fn skip(path: &Path, version: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, json!({ "skippedVersion": version }).to_string())?;
    Ok(())
}

// Une boîte de dialogue bloque son thread. Celui de l’overlay doit rester libre, et un
// thread détaché, contrairement à spawn_blocking, n’empêche pas de quitter l’application.
async fn dialog(text: String, style: MESSAGEBOX_STYLE, open: Option<String>) -> MESSAGEBOX_RESULT {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let answer = MessageBoxW(None, &HSTRING::from(text), w!("Livechat Overlay"), style);
        if answer == IDYES
            && let Some(url) = open
        {
            let result = ShellExecuteW(
                None,
                w!("open"),
                &HSTRING::from(url),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
            if result.0 as isize <= 32 {
                MessageBoxW(
                    None,
                    &HSTRING::from(format!(
                        "Impossible d’ouvrir le navigateur.\n\nConsultez la page de téléchargement manuellement.\n{PAGE}"
                    )),
                    w!("Livechat Overlay"),
                    MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
                );
            }
        }
        if com {
            CoUninitialize();
        }
        let _ = tx.send(answer);
    });
    rx.await.unwrap_or(IDCANCEL)
}

async fn offer(path: &Path, manual: bool) -> Result<()> {
    let focus = if manual {
        MB_SETFOREGROUND
    } else {
        MESSAGEBOX_STYLE::default()
    };
    let release = latest().await.context(
        "Impossible de vérifier les mises à jour.\n\nVérifiez votre connexion Internet puis réessayez.",
    )?;
    let Some(update) = newer(&release, VERSION).with_context(|| {
        format!(
            "Numéro de version non reconnu.\n\nConsultez la dernière version sur GitHub.\n{PAGE}"
        )
    })?
    else {
        if manual {
            dialog(
                format!("Livechat Overlay est à jour.\n\nVersion installée : {VERSION}"),
                MB_OK | MB_ICONINFORMATION | focus,
                None,
            )
            .await;
        }
        return Ok(());
    };
    let offered = OFFERED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .replace(update.version.clone());
    if !manual
        && (offered.as_ref() == Some(&update.version)
            || skipped(path).as_ref() == Some(&update.version))
    {
        return Ok(());
    }
    let notes = if update.notes.is_empty() {
        String::new()
    } else {
        format!("\n\nNouveautés :\n{}", update.notes)
    };
    let hint = if update.direct {
        "Le téléchargement s’ouvrira dans votre navigateur. Quittez ensuite l’application et remplacez l’ancien fichier."
    } else {
        "La page de téléchargement s’ouvrira dans votre navigateur."
    };
    let answer = dialog(
        format!(
            "Une nouvelle version est disponible : {}\nVersion installée : {VERSION}{notes}\n\n{hint}\n\nOui : télécharger\nNon : ignorer cette version\nAnnuler : plus tard",
            update.version
        ),
        MB_YESNOCANCEL | MB_ICONINFORMATION | focus,
        Some(update.url),
    )
    .await;
    if answer == IDNO {
        skip(path, &update.version).context("Choix non enregistré")?;
    }
    Ok(())
}

pub async fn check(path: &Path, manual: bool) {
    if BUSY.swap(true, Ordering::AcqRel) {
        if manual {
            dialog(
                "Une vérification des mises à jour est déjà en cours.".into(),
                MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND,
                None,
            )
            .await;
        }
        return;
    }
    if let Err(error) = offer(path, manual).await {
        eprintln!("[Mise à jour] {error:#}");
        if manual {
            dialog(
                error.to_string(),
                MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
                None,
            )
            .await;
        }
    }
    BUSY.store(false, Ordering::Release);
}

pub async fn run(path: &Path) {
    tokio::time::sleep(FIRST_CHECK).await;
    loop {
        check(path, false).await;
        tokio::time::sleep(PERIOD).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release() -> Value {
        let base = "https://github.com/Ridzen1/livechat-overlay/releases";
        json!({
            "tag_name": "v3.1", "body": " Corrections ", "draft": false, "prerelease": false,
            "html_url": format!("{base}/tag/v3.1"),
            "assets": [
                {"name":"Livechat.zip", "size":10, "state":"uploaded", "browser_download_url":format!("{base}/download/v3.1/Livechat.zip")},
                {"name":"livechat-overlay-arm64.exe", "size":10, "state":"uploaded", "browser_download_url":format!("{base}/download/v3.1/livechat-overlay-arm64.exe")},
                {"name":"Livechat-Overlay.EXE", "size":10, "state":"uploaded", "browser_download_url":format!("{base}/download/v3.1/livechat-overlay.exe")}
            ]
        })
    }

    #[test]
    fn existing_release_tags_are_ordered() {
        assert_eq!(parse_version("v1.06"), Some([1, 6, 0]));
        assert_eq!(parse_version("2.1"), Some([2, 1, 0]));
        assert!(parse_version("2.10") > parse_version("2.9.4"));
        assert_eq!(parse_version("v2.1"), parse_version("2.1.0"));
        for invalid in ["", "v", "beta", "2.", "2.1.0.1", "2.1-rc1", "+2.1"] {
            assert_eq!(parse_version(invalid), None, "{invalid}");
        }
        assert!(parse_version(VERSION) > parse_version("2.1"));
    }

    #[test]
    fn only_a_newer_published_release_is_offered() {
        let update = newer(&release(), "3.0.0").unwrap().unwrap();
        assert_eq!(
            (update.version.as_str(), update.notes.as_str()),
            ("3.1", "Corrections")
        );
        for current in ["3.1.0", "4.0.0"] {
            assert_eq!(newer(&release(), current).unwrap(), None);
        }
        for key in ["draft", "prerelease"] {
            let mut release = release();
            release[key] = json!(true);
            assert_eq!(newer(&release, "3.0.0").unwrap(), None, "{key}");
        }
    }

    #[test]
    fn unreadable_versions_are_not_reported_as_current() {
        for tag in [json!("release-3.1.0"), json!("nightly"), json!(null)] {
            assert!(newer(&json!({"tag_name": tag}), VERSION).is_err());
        }
        assert!(newer(&json!({}), VERSION).is_err());
        assert!(newer(&release(), "unknown").is_err());
    }

    #[test]
    fn downloads_prefer_the_executable_and_stay_on_github() {
        let mut release = release();
        let url = |release: &Value| newer(release, "3.0.0").unwrap().unwrap().url;
        assert!(url(&release).ends_with("/livechat-overlay.exe"));
        for (key, value) in [
            ("size", json!(0)),
            ("state", json!("starter")),
            (
                "browser_download_url",
                json!("https://github.com.evil.test/a.exe"),
            ),
        ] {
            let mut release = release.clone();
            release["assets"][2][key] = value;
            assert!(url(&release).ends_with("/Livechat.zip"), "{key}");
        }
        release["assets"][2]["size"] = json!(0);
        release["assets"][0]["name"] = json!("livechat-overlay-arm64.zip");
        assert!(url(&release).ends_with("/tag/v3.1"));
        release["assets"][0]["name"] = json!("livechat-overlay-windows-x64.zip");
        assert!(url(&release).ends_with("/Livechat.zip"));
        release["assets"] = json!([]);
        assert!(url(&release).ends_with("/tag/v3.1"));
        assert!(!newer(&release, "3.0.0").unwrap().unwrap().direct);
        for bad in [
            "http://github.com/a",
            "https://u:p@github.com/a",
            "file:///C:/a.exe",
        ] {
            release["html_url"] = json!(bad);
            assert_eq!(url(&release), PAGE);
        }
    }

    #[test]
    fn skipped_version_is_remembered() -> Result<()> {
        let path =
            std::env::temp_dir().join(format!("livechat-update-{}.json", std::process::id()));
        assert_eq!(skipped(&path), None);
        skip(&path, "3.1")?;
        assert_eq!(skipped(&path).as_deref(), Some("3.1"));
        fs::write(&path, "{")?;
        assert_eq!(skipped(&path), None);
        fs::remove_file(path)?;
        Ok(())
    }
}
