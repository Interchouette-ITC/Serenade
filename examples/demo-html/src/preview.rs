use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use scraper::{Html, Selector};
use url::Url;

const MAX_HTML_BYTES: usize = 512 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkPreview {
    pub title: String,
    pub image_url: Option<String>,
    /// Row id of the stored preview, used by the local thumbnail route.
    pub id: i64,
    /// Whether the thumbnail bytes are stored locally.
    pub has_local_image: bool,
}

/// Thumbnail bytes downloaded from a preview's image URL.
#[derive(Debug, PartialEq, Eq)]
pub struct PreviewImage {
    /// Sniffed image type (PNG, JPEG, WebP or GIF).
    pub content_type: &'static str,
    /// Raw image bytes.
    pub bytes: Vec<u8>,
}

/// User agent sent for preview fetches.
///
/// X (and some other sites) only include Open Graph tags for recognised link
/// crawlers, so the agent identifies as one while keeping the app name.
const PREVIEW_USER_AGENT: &str = "facebookexternalhit/1.1 Twitterbot/1.0 MyFeed/1.0 (link preview)";

pub fn web_url(raw: &str) -> Option<Url> {
    if raw.len() > 4096 || raw.chars().any(char::is_whitespace) {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_broadcast()
                || ip.is_documentation()
                || a == 0
                || a >= 224
                || (a == 100 && (64..=127).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 192 && b == 88 && c == 99)
                || (a == 198 && matches!(b, 18 | 19)))
        }
        IpAddr::V6(ip) => {
            let segments = ip.segments();
            // Restrict IPv6 to global unicast, excluding transition/special ranges.
            segments[0] & 0xe000 == 0x2000
                && !(segments[0] == 0x2001 && (segments[1] <= 0x1ff || segments[1] == 0xdb8))
                && segments[0] != 0x2002
                && !(segments[0] == 0x3fff && segments[1] < 0x1000)
        }
    }
}

async fn request_public_url(url: &Url) -> Result<reqwest::Response, String> {
    request_url(url, false).await
}

async fn request_url(url: &Url, allow_private: bool) -> Result<reqwest::Response, String> {
    let host = url.host_str().ok_or("Missing preview host")?;
    let port = url.port_or_known_default().ok_or("Missing preview port")?;
    if !allow_private && !matches!((url.scheme(), port), ("http", 80) | ("https", 443)) {
        return Err("Preview URLs must use standard HTTP(S) ports".into());
    }
    let addresses: Vec<SocketAddr> = match url.host() {
        Some(url::Host::Ipv4(ip)) => vec![SocketAddr::new(ip.into(), port)],
        Some(url::Host::Ipv6(ip)) => vec![SocketAddr::new(ip.into(), port)],
        _ => tokio::net::lookup_host((host, port))
            .await
            .map_err(|err| err.to_string())?
            .collect(),
    };
    if !allow_private
        && (addresses.is_empty() || addresses.iter().any(|addr| !public_ip(addr.ip())))
    {
        return Err("Preview host must resolve only to public addresses".into());
    }
    // Pin validated DNS results; callers validate redirects before making another request.
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(host, &addresses)
        .timeout(Duration::from_secs(5))
        .user_agent(PREVIEW_USER_AGENT)
        .build()
        .map_err(|err| err.to_string())?;
    client
        .get(url.clone())
        .send()
        .await
        .map_err(|err| err.to_string())
}

async fn fetch_page(url: Url) -> Result<(Url, String), String> {
    fetch_page_with(url, false).await
}

async fn fetch_page_with(mut url: Url, allow_private: bool) -> Result<(Url, String), String> {
    for _ in 0..=3 {
        let mut response = request_url(&url, allow_private).await?;
        if response.status().is_redirection() {
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .ok_or("Redirect without Location")?
                .to_str()
                .map_err(|err| err.to_string())?;
            let next = url.join(location).map_err(|err| err.to_string())?;
            url = web_url(next.as_str()).ok_or("Invalid preview redirect")?;
            continue;
        }
        response
            .error_for_status_ref()
            .map_err(|err| err.to_string())?;
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("");
        if !matches!(
            content_type.split(';').next().unwrap_or("").trim(),
            "text/html" | "application/xhtml+xml"
        ) {
            return Err("Preview response is not HTML".into());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|err| err.to_string())? {
            if bytes.len() + chunk.len() > MAX_HTML_BYTES {
                return Err("Preview HTML exceeds 512 KiB".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        return Ok((url, String::from_utf8_lossy(&bytes).into_owned()));
    }
    Err("Too many preview redirects".into())
}

fn soundcloud_redirect(url: &Url, location: &str) -> Result<Url, String> {
    let target = url.join(location).map_err(|err| err.to_string())?;
    let target = web_url(target.as_str()).ok_or("Invalid SoundCloud redirect")?;
    if !matches!(
        target.host_str(),
        Some("soundcloud.com" | "www.soundcloud.com")
    ) || !matches!(
        (target.scheme(), target.port_or_known_default()),
        ("https", Some(443))
    ) {
        return Err("SoundCloud short link redirected to an unexpected destination".into());
    }
    Ok(target)
}

pub async fn resolve_soundcloud_short_link(raw: &str) -> Result<String, String> {
    let url = web_url(raw).ok_or("Invalid SoundCloud URL")?;
    if url.host_str() != Some("on.soundcloud.com") {
        return Err("Not a SoundCloud short link".into());
    }
    let response = tokio::time::timeout(Duration::from_secs(8), request_public_url(&url))
        .await
        .map_err(|_| "SoundCloud redirect timed out")??;
    if !response.status().is_redirection() {
        return Err(format!(
            "SoundCloud short link returned {}",
            response.status()
        ));
    }
    let location = response
        .headers()
        .get(reqwest::header::LOCATION)
        .ok_or("SoundCloud redirect without Location")?
        .to_str()
        .map_err(|err| err.to_string())?;
    Ok(soundcloud_redirect(&url, location)?.into())
}

pub async fn fetch(raw: &str) -> Result<LinkPreview, String> {
    let url = web_url(raw).ok_or("Invalid article URL")?;
    let (url, html) = tokio::time::timeout(Duration::from_secs(8), fetch_page(url))
        .await
        .map_err(|_| "Article preview timed out")??;
    Ok(parse(&url, &html))
}

fn parse(url: &Url, html: &str) -> LinkPreview {
    let document = Html::parse_document(html);
    let meta_selector = Selector::parse("meta").expect("meta selector");
    let metadata = |names: &[&str]| {
        names.iter().find_map(|name| {
            document.select(&meta_selector).find_map(|element| {
                let key = element
                    .value()
                    .attr("property")
                    .or_else(|| element.value().attr("name"))?;
                let value = element.value().attr("content")?.trim();
                (key.eq_ignore_ascii_case(name) && !value.is_empty()).then(|| value.to_owned())
            })
        })
    };
    let title = metadata(&["og:title", "twitter:title"])
        .or_else(|| {
            let selector = Selector::parse("title").expect("title selector");
            document
                .select(&selector)
                .next()
                .map(|title| title.text().collect::<String>())
        })
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| url.host_str().unwrap_or("").to_owned())
        .chars()
        .take(300)
        .collect();
    let image_url = metadata(&["og:image", "twitter:image"])
        .and_then(|image| url.join(&image).ok())
        .filter(|image| web_url(image.as_str()).is_some())
        .map(String::from);
    LinkPreview {
        title,
        image_url,
        id: 0,
        has_local_image: false,
    }
}

/// Detects a supported raster image type from its leading bytes.
#[must_use]
pub fn sniff_image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

async fn fetch_image_bytes(url: Url, max_bytes: usize) -> Result<PreviewImage, String> {
    fetch_image_with(url, max_bytes, false).await
}

async fn fetch_image_with(
    mut url: Url,
    max_bytes: usize,
    allow_private: bool,
) -> Result<PreviewImage, String> {
    for _ in 0..=3 {
        let mut response = request_url(&url, allow_private).await?;
        if response.status().is_redirection() {
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .ok_or("Redirect without Location")?
                .to_str()
                .map_err(|err| err.to_string())?;
            let next = url.join(location).map_err(|err| err.to_string())?;
            url = web_url(next.as_str()).ok_or("Invalid preview image redirect")?;
            continue;
        }
        response
            .error_for_status_ref()
            .map_err(|err| err.to_string())?;
        if response
            .content_length()
            .is_some_and(|length| length > max_bytes as u64)
        {
            return Err("Preview image exceeds the size limit".into());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|err| err.to_string())? {
            if bytes.len() + chunk.len() > max_bytes {
                return Err("Preview image exceeds the size limit".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        // Trust the bytes, not the declared type: some CDNs send a generic type.
        let content_type =
            sniff_image_type(&bytes).ok_or("Preview image is not a supported image")?;
        return Ok(PreviewImage {
            content_type,
            bytes,
        });
    }
    Err("Too many preview image redirects".into())
}

/// Downloads a preview thumbnail with the same SSRF checks as page fetches.
///
/// # Errors
///
/// Returns an error when the URL is unsafe, the host is not public, the
/// response fails, exceeds the size limit, or is not a PNG, JPEG, WebP or GIF.
pub async fn fetch_image(raw: &str, max_bytes: usize) -> Result<PreviewImage, String> {
    let url = web_url(raw).ok_or("Invalid preview image URL")?;
    tokio::time::timeout(Duration::from_secs(8), fetch_image_bytes(url, max_bytes))
        .await
        .map_err(|_| "Preview image timed out".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_metadata_and_relative_images() {
        let url = Url::parse("https://www.phoronix.com/news/article").unwrap();
        let preview = parse(
            &url,
            r#"<title>Fallback</title>
            <meta content="A &amp; B" property="og:title">
            <meta name="twitter:image" content="/image.png">"#,
        );
        assert_eq!(preview.title, "A & B");
        assert_eq!(
            preview.image_url.as_deref(),
            Some("https://www.phoronix.com/image.png")
        );
        let preview = parse(
            &url,
            "<title>Plain article</title><meta property='og:image' content='javascript:alert(1)'>",
        );
        assert_eq!(preview.title, "Plain article");
        assert!(preview.image_url.is_none());
    }

    #[test]
    fn sniffs_supported_image_types_only() {
        assert_eq!(
            sniff_image_type(b"\x89PNG\r\n\x1a\nrest"),
            Some("image/png")
        );
        assert_eq!(
            sniff_image_type(&[0xff, 0xd8, 0xff, 0xe0]),
            Some("image/jpeg")
        );
        assert_eq!(sniff_image_type(b"GIF89a..."), Some("image/gif"));
        assert_eq!(
            sniff_image_type(b"RIFF\0\0\0\0WEBPVP8 "),
            Some("image/webp")
        );
        assert_eq!(
            sniff_image_type(b"<svg xmlns=\"http://www.w3.org/2000/svg\">"),
            None
        );
        assert_eq!(sniff_image_type(b"<!doctype html>"), None);
        assert_eq!(sniff_image_type(b""), None);
    }

    #[test]
    fn preview_user_agent_identifies_as_a_link_crawler() {
        assert!(PREVIEW_USER_AGENT.contains("Twitterbot"));
        assert!(PREVIEW_USER_AGENT.contains("facebookexternalhit"));
    }

    /// Minimal HTTP/1.1 server on a loopback port for mocked preview fetches.
    async fn mock_server(
        routes: Vec<(&'static str, &'static str, &'static str, Vec<u8>)>,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = std::sync::Arc::clone(&seen);
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let mut buffer = vec![0u8; 8192];
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or("").to_owned();
                let agent = request
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("user-agent")
                            .then(|| value.trim().to_owned())
                    })
                    .unwrap_or_default();
                log.lock().unwrap().push(agent);
                let (status, content_type, body) = routes
                    .iter()
                    .find(|(route, _, _, _)| *route == path)
                    .map_or(("404 Not Found", "text/plain", Vec::new()), |route| {
                        (route.1, route.2, route.3.clone())
                    });
                let extra = if status.starts_with("302") {
                    "Location: /card.png\r\n"
                } else {
                    ""
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
                let _ = socket.shutdown().await;
            }
        });
        (base, seen)
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nmock";

    #[tokio::test]
    async fn mocked_fetches_read_crawler_metadata_and_store_images() {
        let (base, seen) = mock_server(vec![
            (
                "/post",
                "200 OK",
                "text/html; charset=utf-8",
                b"<meta property=\"og:title\" content=\"Mock post\"><meta property=\"og:image\" content=\"/redirect.png\">".to_vec(),
            ),
            ("/redirect.png", "302 Found", "text/plain", Vec::new()),
            ("/card.png", "200 OK", "application/octet-stream", PNG.to_vec()),
            ("/page.html", "200 OK", "text/html", b"<html></html>".to_vec()),
            ("/huge.png", "200 OK", "image/png", [PNG, &[0u8; 64]].concat()),
        ])
        .await;

        let url = web_url(&format!("{base}/post")).unwrap();
        let (_, html) = fetch_page_with(url.clone(), true).await.unwrap();
        let preview = parse(&url, &html);
        assert_eq!(preview.title, "Mock post");
        assert_eq!(
            preview.image_url.as_deref(),
            Some(format!("{base}/redirect.png").as_str())
        );

        let image = fetch_image_with(
            web_url(preview.image_url.as_deref().unwrap()).unwrap(),
            true_limit(),
            true,
        )
        .await
        .unwrap();
        assert_eq!(image.content_type, "image/png");
        assert_eq!(image.bytes, PNG);

        // Not an image, too large, and missing.
        for (path, limit) in [
            ("/page.html", 1024),
            ("/huge.png", 16),
            ("/missing.png", 1024),
        ] {
            assert!(
                fetch_image_with(web_url(&format!("{base}{path}")).unwrap(), limit, true)
                    .await
                    .is_err(),
                "{path}"
            );
        }
        // Loopback stays refused without the test-only override.
        assert!(
            fetch_image(&format!("{base}/card.png"), 1024)
                .await
                .is_err()
        );
        assert!(fetch(&format!("{base}/post")).await.is_err());

        let agents = seen.lock().unwrap().clone();
        assert_ne!(agents, Vec::<String>::new());
        assert!(agents.iter().all(|agent| agent == PREVIEW_USER_AGENT));
    }

    const fn true_limit() -> usize {
        1024
    }

    #[test]
    fn rejects_unsafe_urls_and_network_addresses() {
        for raw in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "https://user:pass@example.com",
            "https://",
            "https://example.com/\n",
        ] {
            assert!(web_url(raw).is_none(), "{raw}");
        }
        for ip in [
            "127.0.0.1",
            "10.0.0.1",
            "169.254.169.254",
            "192.168.1.1",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fc00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
        ] {
            assert!(!public_ip(ip.parse().unwrap()), "{ip}");
        }
        assert!(public_ip("8.8.8.8".parse().unwrap()));
    }

    #[test]
    fn soundcloud_redirect_must_target_the_soundcloud_site() {
        let short = Url::parse("https://on.soundcloud.com/hMehnTAhsHnIkAIKoi").unwrap();
        let target = "https://soundcloud.com/whypeopledance/premiere-fantxsma-feat-siam?si=123";
        assert_eq!(
            soundcloud_redirect(&short, target).unwrap().as_str(),
            target
        );
        for invalid in [
            "https://soundcloud.com.evil.example/track",
            "https://user@soundcloud.com/track",
            "http://soundcloud.com/track",
            "https://soundcloud.com:8443/track",
            "http://127.0.0.1/track",
            "/another-short-link",
        ] {
            assert!(soundcloud_redirect(&short, invalid).is_err(), "{invalid}");
        }
    }

    #[tokio::test]
    async fn refuses_private_image_fetches() {
        for raw in [
            "http://127.0.0.1/thumb.png",
            "http://169.254.169.254/thumb.png",
            "file:///etc/passwd",
        ] {
            assert!(fetch_image(raw, 1024).await.is_err(), "{raw}");
        }
    }

    #[tokio::test]
    async fn refuses_private_fetches_and_nonstandard_ports() {
        for raw in [
            "http://127.0.0.1/",
            "http://169.254.169.254/",
            "http://[::1]/",
            "https://example.com:8443/",
        ] {
            assert!(fetch(raw).await.is_err(), "{raw}");
        }
    }
}
