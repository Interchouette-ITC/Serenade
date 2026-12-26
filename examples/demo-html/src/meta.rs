//! Default `<head>` metadata for public pages (title, description, canonical, Open Graph).

use serenade_http::Request;

use crate::html::{PageHead, text_excerpt};
use crate::i18n::Ui;
use crate::state::AppState;
use crate::store::Post;

/// Longest post excerpt used in a `<title>`.
const TITLE_EXCERPT_CHARS: usize = 70;
/// Longest description used in meta and Open Graph descriptions.
const DESCRIPTION_CHARS: usize = 200;

/// Public origin used to build absolute URLs.
///
/// `MYFEED_PUBLIC_URL` wins. Otherwise the request `Host` header is used, with the
/// scheme taken from `X-Forwarded-Proto` when a proxy sets it, else `http`.
fn public_origin(state: &AppState, request: &Request) -> Option<String> {
    if let Some(url) = &state.site.public_url {
        return Some(url.clone());
    }
    let host = request.headers().get("host")?.trim();
    if host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'))
    {
        return None;
    }
    let scheme = request
        .headers()
        .get("x-forwarded-proto")
        .map(|value| {
            value
                .split(',')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        })
        .filter(|value| value == "https")
        .map_or("http", |_| "https");
    Some(format!("{scheme}://{host}"))
}

fn site_description(state: &AppState, ui: &Ui<'_>) -> String {
    if let Some(description) = &state.site.description {
        return description.clone();
    }
    if let Some(tagline) = &state.site.tagline {
        return tagline.clone();
    }
    text_excerpt(&ui.t("tagline"), DESCRIPTION_CHARS)
}

fn theme_image(state: &AppState, origin: Option<&str>) -> Option<String> {
    let name = state.theme_preload_image.as_deref()?;
    origin.map(|origin| {
        format!(
            "{origin}{}",
            state.site.url(&format!("/assets/theme/{name}"))
        )
    })
}

/// Metadata for the feed page.
#[must_use]
pub fn feed_head<'a>(state: &'a AppState, request: &Request, ui: &Ui<'_>) -> PageHead<'a> {
    let origin = public_origin(state, request);
    PageHead {
        title: state.site.brand.clone(),
        description: site_description(state, ui),
        canonical: origin
            .as_deref()
            .map(|origin| format!("{origin}{}", state.site.url("/"))),
        og_type: "website",
        og_image: theme_image(state, origin.as_deref()),
        site_name: &state.site.brand,
        extra_html: state.head_html.as_deref(),
    }
}

/// Metadata for the search page.
#[must_use]
pub fn search_head<'a>(state: &'a AppState, request: &Request, ui: &Ui<'_>) -> PageHead<'a> {
    let origin = public_origin(state, request);
    PageHead {
        title: format!("{} · {}", state.site.brand, ui.t("nav_search")),
        description: site_description(state, ui),
        canonical: origin
            .as_deref()
            .map(|origin| format!("{origin}{}", state.site.url("/search"))),
        og_type: "website",
        og_image: theme_image(state, origin.as_deref()),
        site_name: &state.site.brand,
        extra_html: state.head_html.as_deref(),
    }
}

/// Metadata for a single post page: excerpt title, excerpt description, post image.
#[must_use]
pub fn post_head<'a>(
    state: &'a AppState,
    request: &Request,
    ui: &Ui<'_>,
    post: &Post,
) -> PageHead<'a> {
    let origin = public_origin(state, request);
    let title_excerpt = text_excerpt(&post.body, TITLE_EXCERPT_CHARS);
    let description = text_excerpt(&post.body, DESCRIPTION_CHARS);
    let title = if title_excerpt.is_empty() {
        format!("Post #{} · {}", post.id, state.site.brand)
    } else {
        format!("{title_excerpt} · {}", state.site.brand)
    };
    let description = if description.is_empty() {
        site_description(state, ui)
    } else {
        description
    };
    let og_image = if post.has_image {
        origin.as_deref().map(|origin| {
            format!(
                "{origin}{}",
                state.site.url(&format!("/posts/{}/image", post.id))
            )
        })
    } else {
        theme_image(state, origin.as_deref())
    };
    PageHead {
        title,
        description,
        canonical: origin
            .as_deref()
            .map(|origin| format!("{origin}{}", state.site.url(&format!("/posts/{}", post.id)))),
        og_type: "article",
        og_image,
        site_name: &state.site.brand,
        extra_html: state.head_html.as_deref(),
    }
}
