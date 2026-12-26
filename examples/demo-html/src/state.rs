use std::{path::PathBuf, sync::Arc};

use serde::Deserialize;
use serenade_http::{Request, Response, UrlMatcher};
use serenade_notifier::NullTransport;
use serenade_profiler::ProfileStore;
use serenade_search::MemorySearchAdapter;
use serenade_security::HmacCsrfTokenManager;
use serenade_translation::{Locale, LocaleNegotiator, Translator};

use crate::html::redirect_with_cookie;
use crate::i18n::Ui;
use crate::store::FeedStore;

pub const DEFAULT_BIND: &str = "127.0.0.1:8080";
pub const DEFAULT_CSRF: &str = "myfeed-dev-csrf-secret-change-me!!";
pub const DEFAULT_ADMIN: &str = "myfeed-dev-admin";
pub const ADMIN_COOKIE: &str = "myfeed_admin";
/// Prefix of the admin cookie used under a non-empty base path. A distinct name
/// keeps a legacy root-path admin cookie (set with Path=/ before base paths
/// existed) from authenticating requests under the mount, where logout cannot
/// clear it. The encoded base path is appended so mounts on one origin,
/// including nested ones, do not share an admin session.
pub const ADMIN_COOKIE_MOUNTED_PREFIX: &str = "myfeed_admin_mounted";
pub const LOCALE_COOKIE: &str = "_locale";
/// Default maximum size of a newly uploaded image (5 MiB).
pub const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
/// Longest accepted image data URL for the default upload limit.
pub const MAX_IMAGE_DATA: usize = max_image_data_for(MAX_IMAGE_BYTES);
pub const MAX_CONFIGURED_IMAGE_BYTES: usize = 20 * 1024 * 1024;
/// Default maximum size of a stored image served by the image routes (20 MiB).
///
/// It matches the highest configurable upload limit, so images uploaded under any
/// allowed upload limit, or stored before a limit reduction, stay viewable.
pub const MAX_SERVED_IMAGE_BYTES: usize = MAX_CONFIGURED_IMAGE_BYTES;
pub const MAX_BODY_CHARS: usize = 2000;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PostMode {
    Open,
    #[default]
    Moderated,
    AdminOnly,
}

impl PostMode {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "open" => Ok(Self::Open),
            "moderated" | "" => Ok(Self::Moderated),
            "admin_only" | "admin-only" | "adminonly" => Ok(Self::AdminOnly),
            other => Err(format!(
                "invalid MYFEED_POST_MODE '{other}' (expected open, moderated, or admin_only)"
            )),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub struct NavLink {
    pub label: String,
    pub url: String,
}

/// Optional site title split into two links.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BrandSplit {
    /// First part, linking to `primary_url`.
    pub primary: String,
    /// Link of the first part (usually an external main site).
    pub primary_url: String,
    /// Second part, linking to the feed root.
    pub secondary: String,
}

#[derive(Clone, Debug)]
pub struct SiteConfig {
    pub base_path: String,
    pub brand: String,
    pub tagline: Option<String>,
    pub home_url: Option<String>,
    pub nav_links: Vec<NavLink>,
    pub post_mode: PostMode,
    pub max_image_bytes: usize,
    pub max_image_data: usize,
    /// Largest stored image the image routes serve.
    pub max_served_image_bytes: usize,
    /// Optional two-link site title.
    pub brand_split: Option<BrandSplit>,
    /// Absolute public origin (`https://example.com`) for canonical and Open Graph URLs.
    pub public_url: Option<String>,
    /// Default meta description for pages without their own text.
    pub description: Option<String>,
    pub analytics_enabled: bool,
    pub seed_sample: bool,
}

impl Default for SiteConfig {
    fn default() -> Self {
        Self {
            base_path: String::new(),
            brand: "MyFeed".to_owned(),
            tagline: None,
            home_url: None,
            nav_links: Vec::new(),
            post_mode: PostMode::Moderated,
            max_image_bytes: MAX_IMAGE_BYTES,
            max_image_data: MAX_IMAGE_DATA,
            max_served_image_bytes: MAX_SERVED_IMAGE_BYTES,
            brand_split: None,
            public_url: None,
            description: None,
            analytics_enabled: true,
            seed_sample: true,
        }
    }
}

impl SiteConfig {
    #[must_use]
    pub fn url(&self, path: &str) -> String {
        prefixed_url(&self.base_path, path)
    }

    #[must_use]
    pub fn cookie_path(&self) -> &str {
        if self.base_path.is_empty() {
            "/"
        } else {
            &self.base_path
        }
    }

    /// Admin session cookie name for this mount.
    ///
    /// The root keeps the original admin cookie name. A mounted site uses
    /// the mounted prefix plus its base path, with every byte outside ASCII
    /// letters and digits written as an underscore and two hex digits, so
    /// each base path maps to its own cookie name.
    #[must_use]
    pub fn admin_cookie_name(&self) -> String {
        if self.base_path.is_empty() {
            return ADMIN_COOKIE.to_owned();
        }
        let mut name = String::from(ADMIN_COOKIE_MOUNTED_PREFIX);
        for byte in self.base_path.bytes() {
            if byte.is_ascii_alphanumeric() {
                name.push(char::from(byte));
            } else {
                use std::fmt::Write as _;
                let _ = write!(name, "_{byte:02x}");
            }
        }
        name
    }
}

pub fn normalize_base_path(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if !trimmed.starts_with('/') {
        return Err("MYFEED_BASE_PATH must start with '/'".into());
    }
    if trimmed.contains("..")
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.contains("//")
    {
        return Err("MYFEED_BASE_PATH contains invalid characters".into());
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.'))
    {
        return Err("MYFEED_BASE_PATH must contain only URL-safe path characters".into());
    }
    if trimmed.split('/').any(|segment| segment == ".") {
        return Err("MYFEED_BASE_PATH must not contain '.' segments".into());
    }
    Ok(trimmed.to_owned())
}

#[must_use]
pub fn prefixed_url(base_path: &str, path: &str) -> String {
    if base_path.is_empty() {
        return path.to_owned();
    }
    if path == "/" {
        return format!("{base_path}/");
    }
    if path.starts_with('/') {
        format!("{base_path}{path}")
    } else {
        format!("{base_path}/{path}")
    }
}

#[must_use]
pub const fn max_image_data_for(max_bytes: usize) -> usize {
    (max_bytes.saturating_mul(4))
        .div_ceil(3)
        .saturating_add(1024)
}

pub fn parse_nav_links(raw: &str) -> Result<Vec<NavLink>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let links: Vec<NavLink> = serde_json::from_str(trimmed)
        .map_err(|err| format!("invalid MYFEED_NAV_LINKS JSON: {err}"))?;
    for link in &links {
        let u = link.url.trim();
        let safe = u.starts_with("https://")
            || u.starts_with("http://")
            || (u.starts_with('/') && !u.starts_with("//"));
        if link.label.trim().is_empty() || !safe {
            return Err(format!(
                "invalid MYFEED_NAV_LINKS entry (label='{}', url='{}')",
                link.label, link.url
            ));
        }
    }
    Ok(links)
}

pub fn is_safe_url(raw: &str) -> bool {
    let u = raw.trim();
    u.starts_with("https://")
        || u.starts_with("http://")
        || (u.starts_with('/') && !u.starts_with("//"))
}

pub struct AppState {
    pub store: FeedStore,
    pub index: MemorySearchAdapter,
    pub csrf: HmacCsrfTokenManager,
    pub matcher: UrlMatcher,
    pub admin_token: String,
    pub translator: Translator,
    pub negotiator: LocaleNegotiator,
    pub profiler: Arc<ProfileStore>,
    /// Wave 29 notifier dogfood (Null discards after validate).
    pub notifier: NullTransport,
    pub theme_css: Option<PathBuf>,
    pub theme_preload_image: Option<String>,
    pub footer_html: Option<String>,
    /// Trusted HTML appended to the `<head>` of public pages.
    pub head_html: Option<String>,
    pub show_admin_link: bool,
    pub favicon_file: Option<PathBuf>,
    pub site: SiteConfig,
}

fn cookie_value(request: &Request, name: &str) -> Option<String> {
    let header = request.headers().get("cookie")?;
    for part in header.split(';') {
        let part = part.trim();
        if let Some((key, value)) = part.split_once('=')
            && key.trim() == name
        {
            return Some(value.trim().to_owned());
        }
    }
    None
}

pub fn is_admin(request: &Request, expected: &str, cookie_name: &str) -> bool {
    if request.headers().get("Authorization").is_some_and(|value| {
        let key = value.strip_prefix("Bearer ").unwrap_or(value);
        key == expected
    }) {
        return true;
    }
    cookie_value(request, cookie_name).is_some_and(|value| value == expected)
}

pub fn ui_for<'a>(state: &'a AppState, request: &Request) -> Ui<'a> {
    let locale = serenade_translation::request_locale(request)
        .cloned()
        .unwrap_or_else(|| state.negotiator.resolve(request));
    state.translator.set_locale(locale.clone());
    Ui::new(&state.translator, locale)
}

pub fn handle_locale_set(state: &AppState, request: &Request) -> Response {
    let code = request
        .attributes()
        .get::<String>("code")
        .map_or("en", String::as_str);
    let locale = Locale::new(code).unwrap_or_else(|_| Locale::new("en").expect("en"));
    let matched = state
        .negotiator
        .allowed()
        .iter()
        .find(|item| item.language() == locale.language())
        .cloned()
        .unwrap_or_else(|| state.negotiator.default_locale().clone());
    let cookie = format!(
        "{LOCALE_COOKIE}={tag}; Path={path}; SameSite=Lax; Max-Age=31536000",
        tag = matched.as_str(),
        path = state.site.cookie_path(),
    );
    redirect_with_cookie(&state.site.url("/"), &cookie)
}
