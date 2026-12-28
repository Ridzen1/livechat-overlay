use serde::Serialize;
use serde_json::Value;
use std::{net::Ipv4Addr, time::Duration};
use url::{Host, Url, form_urlencoded};

#[path = "gif.rs"]
mod gif;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Chat {
    #[serde(skip)]
    pub message_id: Option<String>,
    pub author: String,
    pub text: String,
    pub avatar: Option<String>,
    pub media: Option<Media>,
    /// Jouer le son sans rien afficher.
    #[serde(skip)]
    pub sound: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Media {
    Image(String),
    Video(String),
    Audio(String),
    YouTube {
        id: String,
        start: u64,
        portrait: bool,
    },
    Instagram(String),
    Twitter(String),
    TikTok(String),
    Gif(String),
    Invalid,
}

pub fn message_id(data: &Value) -> Option<&str> {
    let id = data["messageId"].as_str()?;
    ((1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

#[cfg(test)]
pub fn parse(raw: &str) -> Option<Chat> {
    parse_value(&serde_json::from_str(raw).ok()?)
}

pub fn parse_value(data: &Value) -> Option<Chat> {
    if data["type"] != "play_media" {
        return None;
    }
    let mut text = data["text"].as_str().unwrap_or_default().to_owned();
    let media = match &data["url"] {
        Value::Null => None,
        Value::String(s) if s.trim().is_empty() => None,
        // Sans pièce jointe, le bot Discord met le premier mot dans le champ url.
        Value::String(s)
            if !s.contains("//")
                && Url::parse(s.strip_suffix(':').unwrap_or(s).trim_matches(['<', '>']))
                    .is_err() =>
        {
            text = format!("{s} {text}").trim().to_owned();
            None
        }
        Value::String(s) => Some(classify_url(s, data["contentType"].as_str(), false)),
        _ => Some(Media::Invalid),
    };
    let mut sound = false;
    if text.split_whitespace().any(is_sound_mark) {
        sound = true;
        text = text
            .split_whitespace()
            .filter(|word| !is_sound_mark(word))
            .collect::<Vec<_>>()
            .join(" ");
    }
    let text: String = text.chars().take(4000).collect();
    if media.is_none() && text.trim().is_empty() {
        return None;
    }
    let media = media.or_else(|| {
        text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>'))
            .find_map(|word| {
                let link = word
                    .rsplit_once("](")
                    .map_or(word, |(_, url)| url)
                    .trim_start_matches(['(', '[', '"', '«', '*'])
                    .trim_end_matches(['.', ',', ')', ']', '!', '?', '"', '»', '*', ';']);
                if !link.contains("://") {
                    return None;
                }
                match classify_url(link, None, true) {
                    Media::Invalid => None,
                    media => Some(media),
                }
            })
    });
    // YouTube impose un lecteur visible. Images, GIF et erreurs n’ont pas de son à jouer.
    let sound = match media {
        Some(Media::Audio(_)) => true,
        Some(Media::Video(_) | Media::Twitter(_) | Media::TikTok(_) | Media::Instagram(_)) => sound,
        _ => false,
    };
    Some(Chat {
        message_id: message_id(data).map(str::to_owned),
        author: data["author"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(200)
            .collect(),
        avatar: data["avatar"].as_str().and_then(safe_url).map(Into::into),
        media,
        text,
        sound,
    })
}

fn is_sound_mark(word: &str) -> bool {
    word.eq_ignore_ascii_case("!son")
}

pub fn safe_url(raw: &str) -> Option<Url> {
    if raw.len() > 8192 {
        return None;
    }
    let raw = raw.trim();
    let link = raw
        .strip_prefix('<')
        .and_then(|s| s.strip_suffix('>'))
        .unwrap_or(raw);
    let url = Url::parse(link).ok()?;
    if url.as_str().len() > 8192
        || !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    // shortcut: adresses littérales seulement, filtrer à la connexion pour couvrir le DNS.
    let local_v4 = |ip: Ipv4Addr| {
        ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.octets()[0] == 0
    };
    let local = match url.host()? {
        Host::Domain(host) => {
            !host.trim_end_matches('.').contains('.') || host_matches(&url, &["localhost", "local"])
        }
        Host::Ipv4(ip) => local_v4(ip),
        Host::Ipv6(ip) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || ip.to_ipv4().is_some_and(local_v4)
        }
    };
    (!local).then_some(url)
}

fn host_matches(url: &Url, domains: &[&str]) -> bool {
    let host = url.domain().unwrap_or_default().trim_end_matches('.');
    domains.iter().any(|d| {
        host.strip_suffix(d)
            .is_some_and(|p| p.is_empty() || p.ends_with('.'))
    })
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn seconds(mut time: &str) -> Option<u64> {
    if time.bytes().all(|b| b.is_ascii_digit()) {
        return time.parse().ok();
    }
    let mut total = 0u64;
    for (unit, multiplier) in [('h', 3600), ('m', 60), ('s', 1)] {
        if let Some((number, rest)) = time.split_once(unit) {
            total = total.checked_add(number.parse::<u64>().ok()?.checked_mul(multiplier)?)?;
            time = rest;
        }
    }
    time.is_empty().then_some(total)
}

fn youtube(url: &Url) -> Option<Media> {
    let query = |name: &str| {
        url.query_pairs()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    };
    let mut path = url.path_segments()?;
    let first = path.next()?;
    let id = if host_matches(url, &["youtu.be"]) {
        first.to_owned()
    } else if host_matches(url, &["youtube.com", "youtube-nocookie.com"]) {
        match first {
            "watch" if path.next().is_none() => query("v")?,
            "shorts" | "embed" | "live" | "v" => path.next()?.to_owned(),
            _ => return None,
        }
    } else {
        return None;
    };
    if id.len() != 11 || !valid_id(&id) {
        return None;
    }
    let start = query("start")
        .filter(|s| !s.is_empty())
        .or_else(|| query("t").filter(|s| !s.is_empty()))
        .or_else(|| {
            form_urlencoded::parse(url.fragment()?.as_bytes())
                .find(|(k, _)| k == "t")
                .map(|(_, v)| v.into_owned())
        })
        .as_deref()
        .and_then(seconds)
        .filter(|s| *s < 1 << 53)
        .unwrap_or_default();
    Some(Media::YouTube {
        id,
        start,
        portrait: first == "shorts",
    })
}

fn classify_url(raw: &str, content_type: Option<&str>, inline: bool) -> Media {
    let Some(url) = safe_url(raw) else {
        return Media::Invalid;
    };
    if let Some((kind, subtype)) =
        content_type.and_then(|s| s.split(';').next()?.trim().split_once('/'))
        && !subtype.is_empty()
    {
        if kind.eq_ignore_ascii_case("video") {
            return Media::Video(url.into());
        }
        if kind.eq_ignore_ascii_case("audio") {
            return Media::Audio(url.into());
        }
        if kind.eq_ignore_ascii_case("image") {
            return Media::Image(url.into());
        }
    }
    if let Some(yt) = youtube(&url) {
        return yt;
    }
    if gif::page(&url).is_some() {
        return Media::Gif(url.into());
    }
    if host_matches(
        &url,
        &[
            "twitter.com",
            "x.com",
            "fxtwitter.com",
            "vxtwitter.com",
            "fixupx.com",
            "fixvx.com",
        ],
    ) {
        let parts: Vec<_> = url.path().split('/').skip(1).collect();
        let id = match parts.as_slice() {
            ["i", "web", "status", id, ..] => id,
            [user, route, id, ..] if !user.is_empty() && route.eq_ignore_ascii_case("status") => id,
            _ => return Media::Invalid,
        };
        if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
            return Media::Twitter((*id).into());
        }
        return Media::Invalid;
    }
    if host_matches(&url, &["tiktok.com"]) && url.port().is_none() {
        return Media::TikTok(url.into());
    }
    if host_matches(
        &url,
        &[
            "instagram.com",
            "kkinstagram.com",
            "kkclip.com",
            "ddinstagram.com",
            "instagramez.com",
            "fxinstagram.com",
            "uuinstagram.com",
        ],
    ) {
        let mut path = url.path().trim_end_matches('/').split('/').skip(1);
        let kind = match path.next() {
            Some("reels" | "reel") => "reel",
            Some(kind @ ("p" | "tv")) => kind,
            _ => return Media::Invalid,
        };
        let id = path.next().unwrap_or_default();
        if !valid_id(id) || path.next().is_some() {
            return Media::Invalid;
        }
        return Media::Instagram(format!(
            "https://www.instagram.com/{kind}/{id}/embed/captioned/"
        ));
    }
    let extension = url
        .path()
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "mp4" | "webm" | "ogg" | "mov" | "m4v" => Media::Video(url.into()),
        "mp3" | "wav" | "m4a" | "aac" | "flac" | "opus" | "oga" => Media::Audio(url.into()),
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "avif" | "bmp" | "apng" => {
            Media::Image(url.into())
        }
        _ if inline => Media::Invalid,
        _ => Media::Image(url.into()),
    }
}

async fn fetch(request: reqwest::RequestBuilder, content_type: &str) -> Option<Vec<u8>> {
    let mut response = request
        .send()
        .await
        .map_err(|e| eprintln!("[Média] {}", e.without_url()))
        .ok()?;
    let mime = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)?
        .to_str()
        .ok()?;
    if !response.status().is_success()
        || !mime
            .split(';')
            .next()?
            .trim()
            .eq_ignore_ascii_case(content_type)
    {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len() + chunk.len() > 1024 * 1024 {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    Some(body)
}

async fn fetch_json(request: reqwest::RequestBuilder) -> Option<Value> {
    serde_json::from_slice(&fetch(request, "application/json").await?).ok()
}

fn video_url(raw: &str, domains: &[&str]) -> Option<String> {
    let url = safe_url(raw)?;
    (url.scheme() == "https" && url.port().is_none() && host_matches(&url, domains))
        .then(|| url.into())
}

pub fn instagram_video(raw: &str) -> Option<Media> {
    video_url(raw, &["instagram.com", "cdninstagram.com", "fbcdn.net"]).map(Media::Video)
}

fn twitter_video(data: &Value) -> Option<String> {
    data["media_extended"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| matches!(item["type"].as_str(), Some("video" | "gif")))
        .chain(
            data["tweet"]["media"]["videos"]
                .as_array()
                .into_iter()
                .flatten(),
        )
        .find_map(|item| video_url(item["url"].as_str()?, &["video.twimg.com"]))
}

pub async fn resolve(media: Media) -> Option<Media> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("Livechat-Overlay/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(10))
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    match media {
        Media::Gif(url) => gif::resolve(&client, &url).await.map(Media::Image),
        Media::Twitter(id) if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) => {
            for url in [
                format!("https://api.vxtwitter.com/i/status/{id}"),
                format!("https://api.fxtwitter.com/status/{id}"),
            ] {
                if let Some(video) = fetch_json(client.get(url))
                    .await
                    .as_ref()
                    .and_then(twitter_video)
                {
                    return Some(Media::Video(video));
                }
            }
            None
        }
        Media::TikTok(url) if matches!(classify_url(&url, None, false), Media::TikTok(_)) => {
            let data = fetch_json(
                client
                    .get("https://www.tikwm.com/api/")
                    .query(&[("url", url)]),
            )
            .await?;
            video_url(
                data["data"]["play"].as_str()?,
                &[
                    "tikwm.com",
                    "tiktokcdn.com",
                    "tiktokcdn-us.com",
                    "tiktokcdn-eu.com",
                    "tiktokv.com",
                    "tiktok.com",
                ],
            )
            .map(Media::Video)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn classify(raw: &str) -> Media {
        classify_url(raw, None, false)
    }

    #[test]
    fn discord_ids_stay_in_rust_and_empty_messages_are_ignored() {
        let id = "12345678901234567890";
        let data = json!({"type":"play_media", "messageId":id, "url":null, "text":"Salut"});
        let chat = parse_value(&data).unwrap();
        assert_eq!(chat.message_id.as_deref(), Some(id));
        assert!(!serde_json::to_string(&chat).unwrap().contains(id));
        assert_eq!(message_id(&json!({"messageId":"1"})), Some("1"));
        for invalid in [
            json!(123),
            json!(""),
            json!("42x"),
            json!("１２"),
            json!("1".repeat(21)),
        ] {
            assert_eq!(message_id(&json!({"messageId":invalid})), None);
        }
        for data in [
            json!({"type":"play_media"}),
            json!({"type":"play_media","text":"  ","url":" "}),
            json!({"type":"delete_media","messageId":"42"}),
            json!({"type":"bot_status","online":true}),
        ] {
            assert!(parse_value(&data).is_none());
        }
    }

    #[test]
    fn discord_attachment_mime_wins_over_extension_and_caption() {
        let url = "https://cdn.discordapp.com/attachments/123/456/stream?hm=ab%2Fcd";
        for (link, mime, media) in [
            (url, "VIDEO/mp4; codecs=avc1", Media::Video(url.into())),
            (
                "https://example.com/a.mp4",
                "image/gif",
                Media::Image("https://example.com/a.mp4".into()),
            ),
            (
                "https://example.com/a.mov",
                "application/octet-stream",
                Media::Video("https://example.com/a.mov".into()),
            ),
            ("http://127.0.0.1/a", "video/mp4", Media::Invalid),
        ] {
            let data = json!({"type":"play_media","url":link,"contentType":mime,"text":"https://youtu.be/M7lc1UVf-VE"});
            assert_eq!(parse_value(&data).unwrap().media, Some(media));
        }
    }

    #[test]
    fn text_finds_social_and_direct_media_without_loading_ordinary_links() {
        let gif = "https://giphy.com/gifs/confused-YsTs5ltWtEhnq";
        let tiktok = "https://vm.tiktok.com/clip/";
        for (link, media) in [
            (
                "[vidéo](https://x.com/name/status/123)",
                Media::Twitter("123".into()),
            ),
            (tiktok, Media::TikTok(tiktok.into())),
            (
                "<https://instagram.com/reels/abc/>",
                Media::Instagram("https://www.instagram.com/reel/abc/embed/captioned/".into()),
            ),
            (
                "(https://example.com/a.MP4).",
                Media::Video("https://example.com/a.MP4".into()),
            ),
            (
                "https://example.com/a.webp,",
                Media::Image("https://example.com/a.webp".into()),
            ),
            (gif, Media::Gif(gif.into())),
        ] {
            let data = json!({"type":"play_media","url":"Regarde","text":format!("ceci https://example.com/page?file=a.gif {link} ici")});
            assert_eq!(parse_value(&data).unwrap().media, Some(media));
        }
        let data = json!({"type":"play_media","url":null,"text":"https://example.org http://host.local/a.png http://intranet/a.png https://u:p@example.org/v.mp4"});
        assert_eq!(parse_value(&data).unwrap().media, None);
    }

    #[test]
    fn discord_reassembles_text_and_preserves_attachment_signatures() {
        let chat = parse(r#"{"type":"play_media","url":"Bonjour","text":"les amis","author":"Alice","avatar":"https://cdn.discordapp.com/avatars/123/abc.png?size=128"}"#).unwrap();
        assert_eq!(chat.text, "Bonjour les amis");
        assert_eq!(chat.media, None);
        assert_eq!(
            chat.avatar.as_deref(),
            Some("https://cdn.discordapp.com/avatars/123/abc.png?size=128")
        );
        let chat = parse(
            r#"{"type":"play_media","url":"Regarde:","text":"<https://youtu.be/M7lc1UVf-VE?t=30>"}"#,
        )
        .unwrap();
        assert!(matches!(chat.media, Some(Media::YouTube { start: 30, .. })));
        assert!(chat.text.starts_with("Regarde: "));
        let chat =
            parse(r#"{"type":"play_media","url":"<https://x.com/name/status/123>","text":"ici"}"#)
                .unwrap();
        assert_eq!(chat.media, Some(Media::Twitter("123".into())));
        let url = "https://cdn.discordapp.com/attachments/123/456/clip.mp4?ex=ab&is=cd&hm=ab%2Fcd";
        let chat =
            parse(&json!({"type":"play_media","url":url,"text":"Une pièce jointe"}).to_string())
                .unwrap();
        assert_eq!(chat.media, Some(Media::Video(url.into())));
        assert_eq!(chat.text, "Une pièce jointe");
    }

    #[test]
    fn sounds_play_without_display() {
        let parse = |url: &str, text: &str, mime: Option<&str>| {
            parse_value(&json!({"type":"play_media","url":url,"text":text,"contentType":mime}))
                .unwrap()
        };
        for (url, mime) in [
            ("https://example.com/a.MP3?hm=ab", None),
            ("https://example.com/voice-message.ogg", Some("audio/ogg")),
            ("https://example.com/a", Some("audio/mpeg; charset=x")),
        ] {
            let chat = parse(url, "", mime);
            assert_eq!(chat.media, Some(Media::Audio(url.into())));
            assert!(chat.sound);
        }
        // L’ancien bot place le premier mot dans url, quel que soit l’ordre choisi.
        let link = "https://x.com/name/status/123";
        for (url, text) in [
            (link, "!son"),
            ("!son", link),
            ("!SON", &format!("ici {link}")),
        ] {
            let chat = parse(url, text, None);
            assert_eq!(chat.media, Some(Media::Twitter("123".into())), "{url}");
            assert!(chat.sound && !chat.text.contains('!'), "{url}");
        }
        assert!(!parse(link, "son chien", None).sound);
        for url in [
            "https://youtu.be/M7lc1UVf-VE",
            "https://example.com/a.png",
            "http://127.0.0.1/a.mp3",
        ] {
            assert!(!parse(url, "!son", None).sound, "{url}");
        }
        assert!(parse_value(&json!({"type":"play_media","url":"!son"})).is_none());
    }

    #[test]
    fn unsafe_urls_are_not_treated_as_plain_text_or_avatars() {
        for url in [
            "<javascript:alert(1)>",
            "javascript:alert(1):",
            "//example.com/path",
            "https://user:pass@example.com/",
            "http://LOCALHOST.",
            "https://host.localhost/",
            "https://local/",
            "http://intranet/a.png",
            "https://printer.../a.mp4",
            "https://host.local./",
            "http://127.1",
            "http://0",
            "http://0.10.11.12",
            "http://10.1.2.3",
            "http://172.31.0.2",
            "https://192.168.0.1",
            "http://169.254.1.1",
            "https://[::]",
            "https://[::1]",
            "https://[fc00::1]",
            "http://[fe80::2]",
            "http://[::ffff:127.0.0.1]",
            "http://[::ffff:c0a8:101]",
        ] {
            let raw = json!({"type":"play_media","url":url,"text":"https://youtu.be/M7lc1UVf-VE","avatar":url});
            let chat = parse(&raw.to_string()).unwrap();
            assert_eq!(chat.media, Some(Media::Invalid), "{url}");
            assert_eq!(chat.avatar, None, "{url}");
            assert_eq!(chat.text, "https://youtu.be/M7lc1UVf-VE");
        }
    }

    #[test]
    fn discord_text_with_punctuation() {
        for word in [":)", "12:30", "<:emote:123>"] {
            let raw = json!({"type":"play_media", "url":word, "text":"salut"});
            let chat = parse(&raw.to_string()).unwrap();
            assert_eq!(chat.text, format!("{word} salut"));
            assert_eq!(chat.media, None);
        }
    }

    #[test]
    fn malformed_messages_and_untrusted_fields() {
        for raw in ["?", "null", "[]", r#"{"type":"ping"}"#] {
            assert!(parse(raw).is_none());
        }
        let raw = json!({
            "type": "play_media", "author": "é".repeat(220),
            "text": "<script>".repeat(501), "avatar": "file:///C:/privé", "url": {}
        });
        let chat = parse(&raw.to_string()).unwrap();
        assert_eq!(chat.author, "é".repeat(200));
        assert_eq!(chat.text, "<script>".repeat(500));
        assert_eq!(chat.avatar, None);
        assert_eq!(chat.media, Some(Media::Invalid));
    }

    #[test]
    fn direct_media_and_unsafe_urls() {
        for url in [
            "file:///C:/secret",
            "javascript:alert(1)",
            "data:text/html,test",
            "https://user:pass@example.com",
            &format!("http://example.org/{}", "a".repeat(8192)),
            &format!("http://example.org/{}", "é".repeat(1500)),
        ] {
            assert_eq!(classify(url), Media::Invalid);
        }
        let video = "https://example.com/v.MP4?download=1";
        assert_eq!(classify(video), Media::Video(video.into()));
        assert!(
            matches!(classify(r#"https://example.com/i.gif?q=" onerror="test"#),
            Media::Image(url) if url.contains("%22"))
        );
    }

    #[test]
    fn youtube_variants_and_timestamps() {
        for url in [
            "https://www.youtube.com/watch?v=M7lc1UVf-VE&t=1m30s",
            "https://youtu.be/M7lc1UVf-VE?t=90",
            "https://m.youtube.com/shorts/M7lc1UVf-VE?start=90&t=12",
            "https://youtube.com/live/M7lc1UVf-VE#t=90",
            "https://www.youtube-nocookie.com/embed/M7lc1UVf-VE?start=90",
        ] {
            assert_eq!(
                classify(url),
                Media::YouTube {
                    id: "M7lc1UVf-VE".into(),
                    start: 90,
                    portrait: url.contains("/shorts/")
                }
            );
        }
        for url in [
            "https://youtube.com.evil.test/watch?v=M7lc1UVf-VE",
            "https://notyoutube.com/watch?v=M7lc1UVf-VE",
            "https://evil.test/youtube.com/watch?v=M7lc1UVf-VE",
            "https://youtube.com/watch?v=invalid",
        ] {
            assert!(youtube(&safe_url(url).unwrap()).is_none());
        }
        let chat = parse(
            r#"{"type":"play_media","text":"Voir (https://youtu.be/M7lc1UVf-VE?t=1h2m3s)."}"#,
        )
        .unwrap();
        assert!(matches!(
            chat.media,
            Some(Media::YouTube { start: 3723, .. })
        ));
        assert_eq!(seconds("18446744073709551615h"), None);
        assert_eq!(seconds("5s3m"), None);
    }

    #[test]
    fn social_links_are_canonicalized() {
        for url in [
            "https://x.com/name/status/123?s=20",
            "https://mobile.twitter.com/i/web/status/123/video/1",
        ] {
            assert_eq!(classify(url), Media::Twitter("123".into()));
        }
        assert_eq!(classify("https://x.com/name/status/123a"), Media::Invalid);
        let tiktok = "https://vm.tiktok.com/clip/";
        assert_eq!(classify(tiktok), Media::TikTok(tiktok.into()));
        assert_eq!(
            classify("https://kkclip.com/reels/abc_1/?source=web"),
            Media::Instagram("https://www.instagram.com/reel/abc_1/embed/captioned/".into())
        );
        assert_eq!(
            classify("https://www.instagram.com/p/a%2Fb/"),
            Media::Invalid
        );
    }

    #[test]
    fn instagram_only_accepts_https_on_its_media_hosts() {
        for raw in [
            "https://scontent.cdninstagram.com/v/a.mp4?oh=ab%2Fcd",
            "https://video.xx.fbcdn.net/v/a.mp4",
            "https://www.instagram.com/v/a.mp4",
        ] {
            assert_eq!(instagram_video(raw), Some(Media::Video(raw.into())));
        }
        for raw in [
            "http://cdninstagram.com/a.mp4",
            "https://evilcdninstagram.com/a.mp4",
            "https://cdninstagram.com.evil.test/a.mp4",
            "https://user:pass@fbcdn.net/a.mp4",
            "https://instagram.com:8080/a.mp4",
            "blob:https://instagram.com/1234",
            "http://127.0.0.1/a.mp4",
        ] {
            assert_eq!(instagram_video(raw), None, "{raw}");
        }
    }

    #[test]
    fn twitter_checks_both_api_formats_and_filters_bad_results() {
        let url = "https://video.twimg.com/v.mp4";
        let vx = json!({"media_extended": [
            {"type":"image","url":"https://example.org/ignored"},
            {"type":"video","url":"file:///bad"},
            {"type":"video","url":"https://video.twimg.com.evil.test/a.mp4"},
            {"type":"video","url":"https://video.twimg.com:81/a.mp4"},
            {"type":"video","url":"http://video.twimg.com/a.mp4"},
            {"type":"gif","url":url}
        ]});
        let fx = json!({"tweet":{"media":{"videos":[{"url":url}]}}});
        for data in [vx, fx] {
            assert_eq!(twitter_video(&data).as_deref(), Some(url));
        }
    }
}
