use std::{
    io::ErrorKind,
    path::Path,
    time::{Duration, Instant, SystemTime},
};

use anyhow::Result;
use webview2_com::{ClearBrowsingDataCompletedHandler, Microsoft::Web::WebView2::Win32::*};
use windows::core::Interface;

use crate::{Bus, Event};

pub const WEEK: Duration = Duration::from_secs(7 * 24 * 60 * 60);
pub const TIMEOUT: Duration = Duration::from_secs(20);
pub const RETRY: Duration = Duration::from_secs(60 * 60);

pub fn record(marker: &Path) -> std::io::Result<()> {
    // Sous Windows, tronquer un fichier déjà vide peut conserver l’ancienne date.
    std::fs::File::create(marker)?.set_modified(SystemTime::now())
}

fn last_clear(marker: &Path) -> std::io::Result<SystemTime> {
    marker.metadata()?.modified()
}

pub fn last_clear_ms(marker: &Path) -> Option<u64> {
    let last = last_clear(marker).ok()?;
    if last > SystemTime::now() {
        return None;
    }
    Some(
        last.duration_since(SystemTime::UNIX_EPOCH)
            .ok()?
            .as_millis() as u64,
    )
}

pub fn delay(marker: &Path) -> Duration {
    match last_clear(marker) {
        // Une correction de l’horloge ne doit pas reporter le nettoyage indéfiniment.
        Ok(last) => WEEK.saturating_sub(last.elapsed().unwrap_or(WEEK)),
        Err(e) if e.kind() == ErrorKind::NotFound => Duration::ZERO,
        Err(_) => RETRY,
    }
}

pub fn clear(core: &ICoreWebView2, bus: Bus, deadline: Instant) -> Result<()> {
    unsafe {
        let profile = core.cast::<ICoreWebView2_13>()?.Profile()?;
        profile.cast::<ICoreWebView2Profile2>()?.ClearBrowsingData(
            COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE,
            &ClearBrowsingDataCompletedHandler::create(Box::new(move |hr| {
                bus.send(Event::CacheCleared(deadline, hr.is_ok()));
                Ok(())
            })),
        )?;
    }
    Ok(())
}

#[test]
fn missing_recent_and_week_old_markers() -> Result<()> {
    use std::{env, fs, process, time::SystemTime};

    let path = env::temp_dir().join(format!("livechat-cache-{}.tmp", process::id()));
    assert!(delay(&path).is_zero());
    assert_eq!(last_clear_ms(&path), None);
    let file = fs::File::create_new(&path)?;
    let timestamp = SystemTime::UNIX_EPOCH + Duration::from_millis(1_750_000_000_123);
    file.set_modified(timestamp)?;
    assert_eq!(last_clear_ms(&path), Some(1_750_000_000_123));
    file.set_modified(SystemTime::now() + WEEK)?;
    assert_eq!(last_clear_ms(&path), None);
    assert!(delay(&path).is_zero());
    file.set_modified(SystemTime::now())?;
    assert!(delay(&path) > WEEK / 2);
    file.set_modified(SystemTime::now() - WEEK)?;
    drop(file);
    assert!(delay(&path).is_zero());
    record(&path)?;
    assert!(delay(&path) > WEEK / 2);
    assert!(last_clear_ms(&path).is_some());
    fs::remove_file(path)?;
    Ok(())
}
