//! Embed / media URL allowlist (`YouTube`, `SoundCloud`, direct image / mp4).

use serenade_form::{escape_attr, escape_html};

use crate::preview::{LinkPreview, web_url};
use crate::state::prefixed_url;

/// Returns `true` when `url` may be embedded or shown as media.
#[must_use]
pub fn is_allowed_embed(url: &str) -> bool {
    let Some(parsed) = web_url(url) else {
        return false;
    };
    if is_allowed_image_or_video(url) {
        return true;
    }
    if matches!(
        parsed.host_str(),
        Some("soundcloud.com" | "www.soundcloud.com")
    ) {
        return is_soundcloud_media(&parsed);
    }
    let Some(host) = host_of(url) else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    matches!(
        host.as_str(),
        "youtube.com"
            | "www.youtube.com"
            | "m.youtube.com"
            | "youtu.be"
            | "youtube-nocookie.com"
            | "www.youtube-nocookie.com"
            | "w.soundcloud.com"
            | "on.soundcloud.com"
    )
}

fn is_soundcloud_media(url: &url::Url) -> bool {
    let Some(segments) = url.path_segments() else {
        return false;
    };
    let segments: Vec<_> = segments.filter(|segment| !segment.is_empty()).collect();
    let is_user = |user: &str| {
        !matches!(
            user,
            "discover" | "search" | "charts" | "you" | "stream" | "pages" | "upload"
        )
    };
    let is_track = |track: &str| {
        !matches!(
            track,
            "tracks"
                | "popular-tracks"
                | "albums"
                | "sets"
                | "likes"
                | "reposts"
                | "followers"
                | "following"
                | "stations"
                | "spotlight"
                | "about"
        )
    };
    match segments.as_slice() {
        [user, track] => is_user(user) && is_track(track),
        [user, "sets", playlist] => is_user(user) && !playlist.is_empty(),
        [user, track, secret] => is_user(user) && is_track(track) && secret.starts_with("s-"),
        [user, "sets", playlist, secret] => {
            is_user(user) && !playlist.is_empty() && secret.starts_with("s-")
        }
        _ => false,
    }
}

/// Builds a safe media snippet, or `None` when the URL is not allowlisted.
#[must_use]
pub fn embed_html(url: &str) -> Option<String> {
    if !is_allowed_embed(url) {
        return None;
    }
    if let Some(id) = youtube_id(url) {
        let src = format!("https://www.youtube-nocookie.com/embed/{id}");
        return Some(format!(
            r#"<div class="embed ratio ratio-16x9"><iframe src="{src}" title="YouTube" loading="lazy" referrerpolicy="strict-origin-when-cross-origin" allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture" allowfullscreen></iframe></div>"#,
            src = escape_attr(&src)
        ));
    }
    if web_url(url).is_some_and(|url| url.host_str() == Some("on.soundcloud.com")) {
        return article_html(url, None, "");
    }
    if is_soundcloud(url) {
        let src = format!(
            "https://w.soundcloud.com/player/?url={}&color=%230066cc&auto_play=false&hide_related=true&show_comments=false&show_user=true&show_reposts=false&show_teaser=false",
            urlencoding_lite(url)
        );
        return Some(format!(
            r#"<div class="embed"><iframe height="166" scrolling="no" frameborder="no" allow="autoplay" src="{src}" title="SoundCloud" loading="lazy"></iframe></div>"#,
            src = escape_attr(&src)
        ));
    }
    if looks_like_image(url) {
        return Some(format!(
            r#"<div class="embed-media"><img class="img-fluid rounded" src="{src}" alt="posted media" loading="lazy" /></div>"#,
            src = escape_attr(url)
        ));
    }
    if looks_like_mp4(url) {
        return Some(format!(
            r#"<div class="embed-media"><video class="w-100 rounded" controls preload="metadata" src="{src}"></video></div>"#,
            src = escape_attr(url)
        ));
    }
    None
}

fn is_allowed_image_or_video(url: &str) -> bool {
    looks_like_image(url) || looks_like_mp4(url)
}

fn looks_like_image(url: &str) -> bool {
    web_url(url).is_some_and(|url| {
        let path = url.path().to_ascii_lowercase();
        [".jpg", ".jpeg", ".png", ".webp", ".gif"]
            .iter()
            .any(|extension| path.ends_with(extension))
    })
}

fn looks_like_mp4(url: &str) -> bool {
    web_url(url).is_some_and(|url| url.path().to_ascii_lowercase().ends_with(".mp4"))
}

/// Renders a link preview card.
///
/// The thumbnail is served from the local copy stored when the preview was
/// fetched, never hot-linked from the remote site, so it survives the remote
/// image moving or expiring. A thumbnail that fails to load is removed.
pub fn article_html(raw: &str, preview: Option<&LinkPreview>, base_path: &str) -> Option<String> {
    let url = web_url(raw)?;
    let title = preview.map_or(raw, |preview| preview.title.as_str());
    let image = preview
        .filter(|preview| preview.has_local_image && preview.id > 0)
        .map_or(String::new(), |preview| {
            let src = prefixed_url(base_path, &format!("/previews/{}/image", preview.id));
            format!(
                r#"<img src="{}" alt="" loading="lazy" decoding="async" onerror="this.remove()" />"#,
                escape_attr(&src)
            )
        });
    Some(format!(
        r#"<a class="article-preview" href="{href}" target="_blank" rel="noopener noreferrer">{image}<span class="article-preview-text"><strong>{title}</strong><span>{host}</span></span></a>"#,
        href = escape_attr(raw),
        title = escape_html(title),
        host = escape_html(url.host_str()?),
    ))
}

fn is_soundcloud(url: &str) -> bool {
    host_of(url).is_some_and(|host| {
        let host = host.to_ascii_lowercase();
        host == "soundcloud.com"
            || host == "www.soundcloud.com"
            || host == "w.soundcloud.com"
            || host == "on.soundcloud.com"
    })
}

fn youtube_id(url: &str) -> Option<String> {
    let host = host_of(url)?.to_ascii_lowercase();
    if host == "youtu.be" {
        let rest = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))?;
        let path = rest.split_once('/')?.1;
        let id = path.split(['?', '#']).next()?.trim();
        return valid_yt_id(id);
    }
    if !(host.contains("youtube.com") || host.contains("youtube-nocookie.com")) {
        return None;
    }
    if let Some(q) = url.split_once('?').map(|(_, q)| q) {
        for pair in q.split('&') {
            if let Some(id) = pair.strip_prefix("v=") {
                return valid_yt_id(id.split('#').next().unwrap_or(id));
            }
        }
    }
    if let Some(idx) = url.find("/embed/") {
        let id = url[idx + 7..].split(['?', '#', '/']).next()?;
        return valid_yt_id(id);
    }
    if let Some(idx) = url.find("/shorts/") {
        let id = url[idx + 8..].split(['?', '#', '/']).next()?;
        return valid_yt_id(id);
    }
    None
}

fn valid_yt_id(id: &str) -> Option<String> {
    if id.len() >= 6
        && id.len() <= 20
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        Some(id.to_owned())
    } else {
        None
    }
}

fn host_of(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host = rest
        .split('/')
        .next()?
        .split('?')
        .next()?
        .split('#')
        .next()?;
    if host.is_empty() || host.contains('@') {
        return None;
    }
    Some(host)
}

/// Minimal URL-encode for `SoundCloud` `url=` query param.
fn urlencoding_lite(value: &str) -> String {
    let mut out = String::with_capacity(value.len() * 2);
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            _ => {
                let _ = std::fmt::Write::write_fmt(&mut out, format_args!("%{byte:02X}"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_and_youtube_embed() {
        assert!(is_allowed_embed(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
        ));
        let html = embed_html("https://www.youtube.com/watch?v=dQw4w9WgXcQ").expect("yt");
        assert!(html.contains("youtube-nocookie.com/embed/dQw4w9WgXcQ"));
        assert!(!html.contains("watch?v="));
        assert!(is_allowed_embed("https://soundcloud.com/artist/track"));
        assert!(is_allowed_embed("https://cdn.example.com/clip.mp4"));
        assert!(is_allowed_embed("https://cdn.example.com/pic.jpg"));
        assert!(!is_allowed_embed("https://evil.example/x"));
        assert!(!is_allowed_embed("javascript:alert(1)"));
        assert!(embed_html("https://youtu.be/dQw4w9WgXcQ").is_some());
        assert!(embed_html("https://evil.example").is_none());
    }

    #[test]
    fn unresolved_soundcloud_short_link_is_clickable() {
        let url = "https://on.soundcloud.com/hMehnTAhsHnIkAIKoi";
        assert!(is_allowed_embed(url));
        let html = embed_html(url).unwrap();
        assert!(html.contains(&format!("href=\"{url}\"")));
        assert!(!html.contains("<iframe"));
        assert!(
            embed_html("https://soundcloud.com/whypeopledance/premiere-fantxsma-feat-siam")
                .unwrap()
                .contains("<iframe")
        );
    }

    #[test]
    fn soundcloud_profiles_and_pages_are_links_while_tracks_and_playlists_are_players() {
        for url in [
            "https://soundcloud.com/nativerigo",
            "https://www.soundcloud.com/nativerigo/?utm_source=test",
            "https://soundcloud.com/nativerigo/tracks",
            "https://soundcloud.com/nativerigo/sets",
            "https://soundcloud.com/nativerigo/reposts",
            "https://soundcloud.com/nativerigo/about",
            "https://soundcloud.com/discover/sets",
        ] {
            assert!(!is_allowed_embed(url), "{url}");
            assert!(embed_html(url).is_none(), "{url}");
            assert!(
                article_html(url, None, "")
                    .unwrap()
                    .contains(&format!("href=\"{url}\""))
            );
        }
        for url in [
            "https://soundcloud.com/artist/track",
            "https://soundcloud.com/artist/track/s-private",
            "https://soundcloud.com/nativerigo/sets/worlds-about-people-lyl-radio",
            "https://www.soundcloud.com/artist/sets/playlist/s-private?utm_source=test",
        ] {
            assert!(is_allowed_embed(url), "{url}");
            assert!(embed_html(url).unwrap().contains("<iframe"), "{url}");
        }
    }

    #[test]
    fn article_cards_escape_metadata_and_keep_media_separate() {
        let url = "https://www.phoronix.com/news/Codex-R600-UVD-FIx-Linux-7.5";
        assert!(web_url(url).is_some());
        assert!(embed_html(url).is_none());
        let preview = LinkPreview {
            title: "<script>alert(1)</script>".into(),
            image_url: Some("https://example.com/thumbnail.jpg?a=1&b=2".into()),
            id: 7,
            has_local_image: true,
        };
        let html = article_html(url, Some(&preview), "/wall").unwrap();
        assert!(html.contains(&format!("href=\"{url}\"")));
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("src=\"/wall/previews/7/image\""));
        assert!(html.contains(r#"onerror="this.remove()""#));
        assert!(!html.contains("thumbnail.jpg"));
        assert!(!html.contains("<iframe"));
        // A remote thumbnail that was not stored locally is not hot-linked.
        let remote_only = LinkPreview {
            has_local_image: false,
            ..preview
        };
        assert!(
            !article_html(url, Some(&remote_only), "")
                .unwrap()
                .contains("<img")
        );
        assert!(article_html(url, None, "").unwrap().contains(url));
        assert!(article_html("javascript:alert(1)", None, "").is_none());
        assert!(embed_html("https://example.com/article?image=pic.jpg").is_none());
        assert!(
            embed_html("https://example.com/pic.jpg?v=1")
                .unwrap()
                .contains("<img")
        );
    }
}
