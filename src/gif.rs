use super::{Url, fetch, fetch_json, safe_url, valid_id};

fn locale(tag: &str) -> bool {
    let (language, region) = tag
        .split_once('-')
        .map_or((tag, None), |(l, r)| (l, Some(r)));
    language.len() == 2
        && language.bytes().all(|b| b.is_ascii_lowercase())
        && region.is_none_or(|r| r.len() == 2 && r.bytes().all(|b| b.is_ascii_alphabetic()))
}

pub(super) fn page(url: &Url) -> Option<&'static str> {
    if url.scheme() != "https" || url.port().is_some() {
        return None;
    }
    let path = url.path().strip_suffix('/').unwrap_or(url.path());
    let (route, slug) = path.rsplit_once('/')?;
    match url.domain()? {
        "tenor.com" | "www.tenor.com" => {
            let prefix = route.strip_suffix("/view")?;
            if !prefix.is_empty() && !locale(prefix.strip_prefix('/')?) {
                return None;
            }
            let (name, id) = slug.rsplit_once('-')?;
            (!name.is_empty() && !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
                .then_some("tenor.com")
        }
        "giphy.com" | "www.giphy.com" if matches!(route, "/gifs" | "/stickers" | "/embed") => {
            let id = slug.rsplit('-').next()?;
            (valid_id(slug) && !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()))
                .then_some("giphy.com")
        }
        "gifdb.com" | "www.gifdb.com" if route == "/gif" => {
            let name = slug.strip_suffix(".html")?;
            (valid_id(name) && !name.contains('_') && !url.path().ends_with('/'))
                .then_some("gifdb.com")
        }
        _ => None,
    }
}

fn endpoint(raw: &str) -> Option<(&'static str, Url)> {
    let mut url = safe_url(raw)?;
    let domain = page(&url)?;
    if domain == "giphy.com" {
        let id = url.path().trim_end_matches('/').rsplit(['-', '/']).next()?;
        let mut api = Url::parse("https://giphy.com/services/oembed").ok()?;
        api.query_pairs_mut()
            .append_pair("url", &format!("https://giphy.com/gifs/{id}"));
        return Some((domain, api));
    }
    url.set_host(Some(domain)).ok()?;
    url.set_query(None);
    url.set_fragment(None);
    Some((domain, url))
}

fn validated(raw: &str, domain: &str) -> Option<String> {
    let url = safe_url(raw)?;
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.path().to_ascii_lowercase().ends_with(".gif")
    {
        return None;
    }
    let host = url.domain()?;
    let trusted = match domain {
        "gifdb.com" => matches!(host, "gifdb.com" | "www.gifdb.com"),
        "tenor.com" | "giphy.com" => host
            .strip_suffix(domain)?
            .strip_suffix('.')?
            .strip_prefix("media")?
            .bytes()
            .all(|b| b.is_ascii_digit()),
        _ => false,
    };
    trusted.then(|| url.into())
}

fn image_meta(tag: &str) -> Option<&str> {
    let (name, mut attrs) = tag.split_once(char::is_whitespace)?;
    if !name.eq_ignore_ascii_case("meta") {
        return None;
    }
    let mut image = false;
    let mut content = None;
    while let Some((key, rest)) = attrs.split_once('=') {
        let raw = rest.trim_start();
        let (value, tail) = match raw.chars().next()? {
            quote @ ('"' | '\'') => raw[1..].split_once(quote)?,
            _ => raw.split_once(char::is_whitespace).unwrap_or((raw, "")),
        };
        attrs = tail;
        if key.trim().eq_ignore_ascii_case("property") {
            image = value == "og:image";
        } else if key.trim().eq_ignore_ascii_case("content") {
            content = Some(value);
        }
    }
    content.filter(|_| image)
}

fn extract(html: &str, domain: &str) -> Option<String> {
    html.split('<').skip(1).find_map(|s| {
        let content = image_meta(s.split_once('>')?.0)?;
        validated(&content.replace("&amp;", "&"), domain)
    })
}

pub(super) async fn resolve(client: &reqwest::Client, raw: &str) -> Option<String> {
    let (domain, url) = endpoint(raw)?;
    let request = client.get(url);
    if domain == "giphy.com" {
        let data = fetch_json(request).await?;
        return ["url", "thumbnail_url"]
            .iter()
            .find_map(|key| validated(data[*key].as_str()?, domain));
    }
    let html = fetch(request, "text/html").await?;
    extract(std::str::from_utf8(&html).ok()?, domain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_endpoints_only_for_known_pages() {
        let tenor = "https://tenor.com/fr/view/the-rock-stare-thinking-gif-5680807550909397990";
        assert_eq!(endpoint(tenor).unwrap().1.as_str(), tenor);
        assert!(endpoint(&tenor.replace("/fr/", "/")).is_some());
        assert!(endpoint(&tenor.replace("/fr/", "/pt-BR/")).is_some());
        let gifdb = "https://www.gifdb.com/gif/happy-cat-abc123.html?ad=1#test";
        assert_eq!(
            endpoint(gifdb).unwrap().1.as_str(),
            "https://gifdb.com/gif/happy-cat-abc123.html"
        );
        for path in [
            "gifs/confused-YsTs5ltWtEhnq",
            "gifs/YsTs5ltWtEhnq",
            "stickers/cat-YsTs5ltWtEhnq",
            "embed/YsTs5ltWtEhnq/",
        ] {
            let (_, api) = endpoint(&format!("https://giphy.com/{path}?tracking=yes")).unwrap();
            assert_eq!(
                api.as_str(),
                "https://giphy.com/services/oembed?url=https%3A%2F%2Fgiphy.com%2Fgifs%2FYsTs5ltWtEhnq"
            );
        }
        for raw in [
            "https://giphy.com.evil.test/gifs/abc",
            "https://giphy.com/explore/cats",
            "https://user:pass@giphy.com/gifs/abc",
            "https://giphy.com:123/gifs/abc",
            "https://giphy.com/gifs/%2fxxx",
            "http://tenor.com/view/cat-123",
            "https://tenor.com/search/cat",
            "https://tenor.com/en/view/cat-1a",
            "https://tenor.com/view/cat-123/abc",
            "https://gifdb.com/gif/x.html/other",
            "https://evil.gifdb.com/gif/x.html",
        ] {
            assert!(endpoint(raw).is_none(), "{raw}");
        }
    }

    #[test]
    fn only_trusted_provider_images_are_accepted() {
        let gif = "https://media1.tenor.com/m/TtZIXo1Pu-YAAAAC/the-rock-stare.gif";
        let html = format!(
            r#"<meta property="og:video" content="https://media.tenor.com/a.mp4">
            <meta property="og:image" content="https://evil.test/a.gif">
            <META data-rh=true content='{gif}?a=1&amp;b=2' property='og:image'>"#
        );
        assert_eq!(extract(&html, "tenor.com"), Some(format!("{gif}?a=1&b=2")));
        assert!(extract(&html, "gifdb.com").is_none());
        let gifdb = "https://gifdb.com/images/high/cat.gif";
        let html = format!(r#"<meta property="og:image" content="{gifdb}">"#);
        assert_eq!(extract(&html, "gifdb.com").as_deref(), Some(gifdb));
        let giphy = "https://media1.giphy.com/media/YsTs5ltWtEhnq/giphy.gif";
        assert_eq!(validated(giphy, "giphy.com").as_deref(), Some(giphy));
        for raw in [
            "https://media.giphy.com.evil.test/a.gif",
            "https://media1.giphy.com/a.png?x=.gif",
            "https://media1.giphy.com:123/a.gif",
            "https://user@media1.giphy.com/a.gif",
            "https://mediax.giphy.com/a.gif",
            "http://media1.giphy.com/a.gif",
            "file:///a.gif",
            gif,
        ] {
            assert!(validated(raw, "giphy.com").is_none(), "{raw}");
        }
    }
}
