use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serenade_filesystem::is_dir;
use serenade_finder::Finder;
use serenade_http::{
    AsyncHttpKernel, HttpError, Method, ROUTE_ATTRIBUTE, Request, Response, Route, RouteCollection,
    UrlMatcher,
};
use serenade_notifier::NullTransport;
use serenade_observability::REQUEST;
use serenade_profiler::{
    AsyncProfilerMiddleware, ProfileStore, ProfilerConfig, ProfilerLogLayer, try_handle_profiler,
};
use serenade_search::MemorySearchAdapter;
use serenade_security::HmacCsrfTokenManager;
use serenade_translation::{Locale, LocaleNegotiator, Translator};
use serenade_view::escape_attr;
use tracing_subscriber::prelude::*;

use crate::admin::{
    handle_admin_get, handle_admin_login, handle_admin_logout, handle_admin_moderation,
    handle_post_moderation,
};
use crate::admin_crud;
use crate::feed::{
    feed_with_flash, handle_comment_create, handle_latest, handle_like, handle_post_get,
};
use crate::forms::build_login_form;
use crate::html::asset_response;
use crate::posts::{
    handle_pending_post_image, handle_post_create, handle_post_delete, handle_post_edit_get,
    handle_post_edit_post, handle_post_image,
};
use crate::search::{handle_search, rebuild_search_index};
use crate::state::{
    AppState, DEFAULT_ADMIN, DEFAULT_BIND, DEFAULT_CSRF, LOCALE_COOKIE, MAX_CONFIGURED_IMAGE_BYTES,
    MAX_IMAGE_BYTES, MAX_SERVED_IMAGE_BYTES, PostMode, SiteConfig, handle_locale_set, is_admin,
    is_safe_url, max_image_data_for, normalize_base_path, parse_nav_links, prefixed_url, ui_for,
};
use crate::store::{FeedStore, NewPost};

/// Extra request-body space for non-file form fields and the multipart envelope.
const FORM_BODY_OVERHEAD_BYTES: usize = 1024 * 1024;

/// Request-body limit: the configured image plus form overhead, never below the
/// default limit so ordinary image-free submissions always reach validation.
const fn payload_limit_for(max_image_bytes: usize) -> usize {
    let with_overhead = max_image_bytes.saturating_add(FORM_BODY_OVERHEAD_BYTES);
    if with_overhead > 2 * MAX_IMAGE_BYTES {
        with_overhead
    } else {
        2 * MAX_IMAGE_BYTES
    }
}

#[cfg(test)]
fn routes(admin_path: &str) -> Result<RouteCollection, HttpError> {
    routes_with_base(admin_path, "")
}

fn routes_with_base(admin_path: &str, base_path: &str) -> Result<RouteCollection, HttpError> {
    let p = |sub: &str| prefixed_url(base_path, sub);
    let admin = p(admin_path);
    let mut collection = RouteCollection::new();
    collection.add(Route::with_method("healthz", p("/healthz"), Method::Get))?;
    collection.add(Route::with_method("feed", p("/"), Method::Get))?;
    collection.add(Route::with_method(
        "feed_latest",
        p("/feed/latest"),
        Method::Get,
    ))?;
    collection.add(Route::with_method("posts_index", p("/posts"), Method::Get))?;
    collection.add(Route::with_method(
        "post_show",
        p("/posts/{id}"),
        Method::Get,
    ))?;
    collection.add(Route::with_method(
        "post_image",
        p("/posts/{id}/image"),
        Method::Get,
    ))?;
    collection.add(Route::with_method(
        "comments_show",
        p("/posts/{id}/comments"),
        Method::Get,
    ))?;
    collection.add(Route::with_method(
        "preview_image",
        p("/previews/{id}/image"),
        Method::Get,
    ))?;
    collection.add(Route::with_method("search", p("/search"), Method::Get))?;
    collection.add(Route::with_method("post_create", p("/posts"), Method::Post))?;
    collection.add(Route::with_method(
        "comment_create",
        p("/posts/{id}/comments"),
        Method::Post,
    ))?;
    collection.add(Route::with_method(
        "post_like",
        p("/posts/{id}/like"),
        Method::Post,
    ))?;
    collection.add(Route::with_method("admin", &admin, Method::Get))?;
    collection.add(Route::with_method(
        "admin_login",
        format!("{admin}/login"),
        Method::Post,
    ))?;
    collection.add(Route::with_method(
        "admin_logout",
        format!("{admin}/logout"),
        Method::Post,
    ))?;
    collection.add(Route::with_method(
        "admin_approve",
        format!("{admin}/comments/{{id}}/approve"),
        Method::Post,
    ))?;
    collection.add(Route::with_method(
        "admin_reject",
        format!("{admin}/comments/{{id}}/reject"),
        Method::Post,
    ))?;
    register_pending_post_routes(&mut collection, &admin)?;
    admin_crud::register_category_admin_routes(&mut collection, &admin)?;
    collection.add(Route::with_method(
        "admin_post_edit_get",
        format!("{admin}/posts/{{id}}/edit"),
        Method::Get,
    ))?;
    collection.add(Route::with_method(
        "admin_post_edit_post",
        format!("{admin}/posts/{{id}}/edit"),
        Method::Post,
    ))?;
    collection.add(Route::with_method(
        "admin_post_delete",
        format!("{admin}/posts/{{id}}/delete"),
        Method::Post,
    ))?;
    register_asset_routes(&mut collection, base_path)?;
    collection.add(Route::with_method(
        "locale_set",
        p("/locale/{code}"),
        Method::Get,
    ))?;
    Ok(collection)
}

fn register_asset_routes(
    collection: &mut RouteCollection,
    base_path: &str,
) -> Result<(), HttpError> {
    let p = |sub: &str| prefixed_url(base_path, sub);
    collection.add(Route::with_method(
        "asset_css",
        p("/assets/myfeed.css"),
        Method::Get,
    ))?;
    collection.add(Route::with_method(
        "asset_theme",
        p("/assets/theme/{name}"),
        Method::Get,
    ))?;
    collection.add(Route::with_method(
        "asset_js",
        p("/assets/clitorine.js"),
        Method::Get,
    ))?;
    collection.add(Route::with_method(
        "asset_myfeed_js",
        p("/assets/myfeed.js"),
        Method::Get,
    ))?;
    collection.add(Route::with_method(
        "asset_favicon",
        p("/favicon.png"),
        Method::Get,
    ))?;
    collection.add(Route::with_method(
        "asset_favicon_ico",
        p("/favicon.ico"),
        Method::Get,
    ))?;
    collection.add(Route::with_method(
        "asset_consent_cat",
        p("/serenade-consent-cat.png"),
        Method::Get,
    ))?;
    collection.add(Route::with_method(
        "asset_ferris_cookies",
        p("/Ferris-cookies.png"),
        Method::Get,
    ))?;
    Ok(())
}

fn register_pending_post_routes(
    collection: &mut RouteCollection,
    admin_path: &str,
) -> Result<(), HttpError> {
    collection.add(Route::with_method(
        "admin_pending_post_approve",
        format!("{admin_path}/pending-posts/{{id}}/approve"),
        Method::Post,
    ))?;
    collection.add(Route::with_method(
        "admin_pending_post_reject",
        format!("{admin_path}/pending-posts/{{id}}/reject"),
        Method::Post,
    ))?;
    collection.add(Route::with_method(
        "admin_pending_post_image",
        format!("{admin_path}/pending-posts/{{id}}/image"),
        Method::Get,
    ))?;
    Ok(())
}

fn admin_path(value: &str) -> Result<String, String> {
    let segment = value.strip_prefix('/').unwrap_or(value);
    if segment.is_empty()
        || !segment
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        || [
            "feed",
            "posts",
            "search",
            "assets",
            "locale",
            "_profiler",
            "healthz",
            "previews",
        ]
        .contains(&segment)
    {
        return Err("MYFEED_ADMIN_PATH must be a non-reserved single URL segment containing only letters, digits, '-' or '_'".into());
    }
    Ok(format!("/{segment}"))
}

/// The profiler index links "Back to app" to the host root; under a base path,
/// point that link at the mounted application root instead.
fn point_profiler_back_link_to_mount(response: Response, app_root: &str) -> Response {
    if app_root == "/" {
        return response;
    }
    let Ok(html) = std::str::from_utf8(response.body()) else {
        return response;
    };
    let fixed = html.replacen(
        "<a href=\"/\">Back to app</a>",
        &format!("<a href=\"{}\">Back to app</a>", escape_attr(app_root)),
        1,
    );
    response.with_body(fixed.into_bytes())
}

async fn handle(state: &AppState, request: &mut Request) -> Result<Response, HttpError> {
    if !state.site.base_path.is_empty() && request.path() == state.site.base_path {
        let target = request.query().filter(|q| !q.is_empty()).map_or_else(
            || format!("{}/", state.site.base_path),
            |q| format!("{}/?{q}", state.site.base_path),
        );
        return Ok(crate::html::redirect(&target));
    }
    let profiler_path = state.site.url("/_profiler");
    if let Some(response) = try_handle_profiler(&state.profiler, &profiler_path, request) {
        return Ok(point_profiler_back_link_to_mount(
            response,
            &state.site.url("/"),
        ));
    }
    state.matcher.apply(request)?;
    let _locale = state.negotiator.apply(request);
    tracing::info!(target: REQUEST, path = request.path(), "myfeed request");
    let route = request
        .attributes()
        .get::<String>(ROUTE_ATTRIBUTE)
        .map_or("", String::as_str);

    match route {
        "healthz" => Ok(Response::text(200, "ok").with_header("cache-control", "no-store")),
        "posts_index" => Ok(crate::html::redirect(&state.site.url("/"))),
        "feed" => feed_with_flash(state, request, None, false, false)
            .map(|response| preload_theme_image(state, request, response)),
        "feed_latest" => handle_latest(state),
        "post_show" | "comments_show" => handle_post_get(state, request),
        "post_image" => handle_post_image(state, request),
        "preview_image" => crate::posts::handle_preview_image(state, request),
        "search" => Ok(preload_theme_image(
            state,
            request,
            handle_search(state, request),
        )),
        "post_create" => handle_post_create(state, request).await,
        "comment_create" => handle_comment_create(state, request),
        "post_like" => handle_like(state, request),
        "admin" => handle_admin_get(state, request),
        "admin_login" => handle_admin_login(state, request),
        "admin_logout" => Ok(handle_admin_logout(state, request)),
        "admin_approve" => handle_admin_moderation(state, request, true),
        "admin_reject" => handle_admin_moderation(state, request, false),
        "admin_pending_post_approve" => handle_post_moderation(state, request, true),
        "admin_pending_post_reject" => handle_post_moderation(state, request, false),
        "admin_pending_post_image" => handle_pending_post_image(state, request),
        "admin_post_edit_get" => handle_post_edit_get(state, request),
        "admin_post_edit_post" => handle_post_edit_post(state, request).await,
        "admin_post_delete" => handle_post_delete(state, request),
        "asset_css" => Ok(theme_css_response(state)),
        "asset_theme" => theme_asset_response(state, request),
        "asset_js" | "asset_myfeed_js" => Ok(asset_response(
            "text/javascript; charset=utf-8",
            include_bytes!("../assets/clitorine.min.js"),
        )),
        "asset_favicon" => Ok(asset_response(
            "image/png",
            include_bytes!("../assets/favicon.png"),
        )),
        "asset_favicon_ico" => Ok(favicon_response(state)),
        "asset_consent_cat" => Ok(asset_response(
            "image/png",
            include_bytes!("../assets/serenade-consent-cat.png"),
        )),
        "asset_ferris_cookies" => Ok(asset_response(
            "image/png",
            include_bytes!("../assets/Ferris-cookies.png"),
        )),
        "locale_set" => Ok(handle_locale_set(state, request)),
        _ => {
            let ui = ui_for(state, request);
            admin_crud::try_handle(
                route,
                &admin_crud::CategoryAdminCtx {
                    store: &state.store,
                    csrf: &state.csrf,
                    routes: state.matcher.collection(),
                    request,
                    ui: &ui,
                    is_admin: is_admin(
                        request,
                        &state.admin_token,
                        &state.site.admin_cookie_name(),
                    ),
                },
                build_login_form,
            )?
            .map_or_else(|| Err(HttpError::not_found("no handler")), Ok)
        }
    }
}

fn preload_theme_image(state: &AppState, request: &Request, response: Response) -> Response {
    if crate::feed::wants_ajax(request) || response.status() != 200 {
        return response;
    }
    match &state.theme_preload_image {
        Some(name) => response.with_header(
            "link",
            format!(
                "<{}>; rel=preload; as=image",
                state.site.url(&format!("/assets/theme/{name}"))
            ),
        ),
        None => response,
    }
}

fn theme_asset_type(name: &str) -> Option<&'static str> {
    let (stem, extension) = name.rsplit_once('.')?;
    if stem.is_empty()
        || !stem
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return None;
    }
    match extension {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "js" => Some("text/javascript; charset=utf-8"),
        _ => None,
    }
}

fn favicon_response(state: &AppState) -> Response {
    let Some(path) = &state.favicon_file else {
        return asset_response("image/x-icon", include_bytes!("../assets/favicon.ico"));
    };
    match std::fs::read(path) {
        Ok(bytes) => Response::new(200)
            .with_header("content-type", "image/x-icon")
            .with_header("cache-control", "no-store")
            .with_body(bytes),
        Err(error) => {
            tracing::error!(path = %path.display(), %error, "MyFeed favicon could not be read");
            Response::text(500, "MyFeed favicon could not be read.")
                .with_header("cache-control", "no-store")
        }
    }
}

fn theme_asset_response(state: &AppState, request: &Request) -> Result<Response, HttpError> {
    let not_found = || HttpError::not_found("theme asset not found");
    let name = request
        .attributes()
        .get::<String>("name")
        .ok_or_else(not_found)?;
    let content_type = theme_asset_type(name).ok_or_else(not_found)?;
    let path = state
        .theme_css
        .as_ref()
        .ok_or_else(not_found)?
        .with_file_name(name);
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_file() => {}
        Ok(_) => return Err(not_found()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(not_found()),
        Err(error) => {
            tracing::error!(path = %path.display(), %error, "theme asset could not be inspected");
            return Ok(Response::text(500, "Theme asset could not be read.")
                .with_header("cache-control", "no-store"));
        }
    }
    match std::fs::read(&path) {
        Ok(bytes) if content_type.starts_with("image/") => {
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            bytes.hash(&mut hash);
            content_type.hash(&mut hash);
            let etag = format!("\"{:x}\"", hash.finish());
            let response = if request.headers().get("if-none-match") == Some(etag.as_str()) {
                Response::new(304)
            } else {
                Response::new(200)
                    .with_header("content-type", content_type)
                    .with_body(bytes)
            };
            Ok(response
                .with_header("etag", etag)
                .with_header("cache-control", "no-cache"))
        }
        Ok(bytes) => Ok(Response::new(200)
            .with_header("content-type", content_type)
            .with_header("cache-control", "no-store")
            .with_body(bytes)),
        Err(error) => {
            tracing::error!(path = %path.display(), %error, "theme asset could not be read");
            Ok(Response::text(500, "Theme asset could not be read.")
                .with_header("cache-control", "no-store"))
        }
    }
}

fn theme_css_response(state: &AppState) -> Response {
    let mut css = include_bytes!("../assets/myfeed.css").to_vec();
    if let Some(path) = &state.theme_css {
        match std::fs::read(path) {
            Ok(theme) => {
                css.push(b'\n');
                css.extend_from_slice(&theme);
            }
            Err(error) => {
                tracing::error!(
                    path = %path.display(),
                    error = %error,
                    "configured MyFeed theme CSS could not be read"
                );
                return Response::text(500, "Configured MyFeed theme CSS could not be read.")
                    .with_header("cache-control", "no-store");
            }
        }
    }

    Response::new(200)
        .with_header("content-type", "text/css; charset=utf-8")
        .with_header("cache-control", "no-store")
        .with_body(css)
}

fn seed_if_empty(store: &FeedStore) {
    if store.has_posts().expect("check seed posts") {
        return;
    }
    let _ = store.add_post(NewPost {
        body: "<p>Hello World from MyFeed - Bootstrap JS + Quill + Serenade forms/CSRF.</p>".into(),
        embed_url: Some("https://www.youtube.com/watch?v=kYfNvmF0Bqw".into()),
        image_data: None,
        category: "Ideas".into(),
    });
    let _ = store.add_post(NewPost {
        body: "<h2>Meet Serenade</h2><p>Serenade is a Rust framework for building dependable web applications, with practical tools for routing, forms, security, and server-rendered HTML.</p>".into(),
        embed_url: None,
        image_data: Some(format!(
            "data:image/png;base64,{}",
            BASE64.encode(include_bytes!("../assets/meet-serenade.png"))
        )),
        category: "Work".into(),
    });
}

fn validate_theme_files(
    theme: Option<&Path>,
) -> Result<Option<PathBuf>, Box<dyn std::error::Error>> {
    let Some(theme) = theme else {
        return Ok(None);
    };
    std::fs::read(theme).map_err(|error| {
        format!(
            "MYFEED_THEME_CSS={} could not be read: {error}",
            theme.display()
        )
    })?;
    let path = theme.with_file_name("favicon.ico");
    if path
        .try_exists()
        .map_err(|error| format!("check favicon {}: {error}", path.display()))?
    {
        std::fs::read(&path)
            .map_err(|error| format!("read favicon {}: {error}", path.display()))?;
        Ok(Some(path))
    } else {
        Ok(None)
    }
}

fn theme_preload_image(
    theme_css: Option<&Path>,
    configured: Option<String>,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    if let Some(name) = configured {
        if !theme_asset_type(&name).is_some_and(|kind| kind.starts_with("image/"))
            || theme_css.is_none()
        {
            return Err("MYFEED_THEME_PRELOAD_IMAGE must name a supported theme image and requires MYFEED_THEME_CSS".into());
        }
        return Ok(Some(name));
    }

    let Some(theme_css) = theme_css else {
        return Ok(None);
    };
    let path = theme_css.with_file_name("header.webp");
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_file() => Ok(Some("header.webp".into())),
        Ok(_) => Ok(None),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("check theme header {}: {error}", path.display()).into()),
    }
}

fn load_translator() -> Result<Translator, Box<dyn std::error::Error>> {
    let translations = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("translations");
    if !is_dir(&translations) {
        return Err(format!("translations dir missing: {}", translations.display()).into());
    }
    let catalogs = Finder::new()
        .in_path(&translations)
        .files()
        .name("*.toml")
        .collect()
        .map_err(|err| format!("find translations: {err}"))?;
    if catalogs.is_empty() {
        return Err("no translation toml files found".into());
    }
    let mut translator = Translator::new(Locale::new("en").expect("en"))
        .with_fallbacks(vec![Locale::new("en").expect("en")]);
    translator
        .load_path(&translations)
        .map_err(|err| format!("load translations: {err}"))?;
    Ok(translator)
}

/// Locale negotiation for `MyFeed`: English default, plus French, Dutch, Russian and Ukrainian.
fn locale_negotiator() -> LocaleNegotiator {
    LocaleNegotiator::new(Locale::new("en").expect("en"))
        .with_allowed(vec![
            Locale::new("en").expect("en"),
            Locale::new("fr").expect("fr"),
            Locale::new("nl").expect("nl"),
            Locale::new("ru").expect("ru"),
            Locale::new("uk").expect("uk"),
        ])
        .with_cookie_name(LOCALE_COOKIE)
}

fn env_text(name: &str) -> Result<Option<String>, Box<dyn std::error::Error>> {
    match std::env::var(name) {
        Ok(value) => {
            let value = value.trim().to_owned();
            Ok((!value.is_empty()).then_some(value))
        }
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(error) => Err(format!("invalid {name}: {error}").into()),
    }
}

/// Optional two-link site title: `MYFEED_BRAND_PRIMARY` and `MYFEED_BRAND_SECONDARY`
/// must be set together. The first link targets `MYFEED_BRAND_PRIMARY_URL`, or
/// `MYFEED_HOME_URL` when that is unset.
fn brand_split_from_env(
    home_url: Option<&str>,
) -> Result<Option<crate::state::BrandSplit>, Box<dyn std::error::Error>> {
    let primary = env_text("MYFEED_BRAND_PRIMARY")?;
    let secondary = env_text("MYFEED_BRAND_SECONDARY")?;
    let primary_url = env_text("MYFEED_BRAND_PRIMARY_URL")?;
    match (primary, secondary) {
        (None, None) => {
            if primary_url.is_some() {
                return Err(
                    "MYFEED_BRAND_PRIMARY_URL requires MYFEED_BRAND_PRIMARY and MYFEED_BRAND_SECONDARY"
                        .into(),
                );
            }
            Ok(None)
        }
        (Some(primary), Some(secondary)) => {
            let url = primary_url
                .or_else(|| home_url.map(str::to_owned))
                .ok_or("MYFEED_BRAND_PRIMARY needs MYFEED_BRAND_PRIMARY_URL or MYFEED_HOME_URL")?;
            if !is_safe_url(&url) {
                return Err(
                    "MYFEED_BRAND_PRIMARY_URL must be http(s):// or a relative / path".into(),
                );
            }
            Ok(Some(crate::state::BrandSplit {
                primary,
                primary_url: url,
                secondary,
            }))
        }
        _ => Err("MYFEED_BRAND_PRIMARY and MYFEED_BRAND_SECONDARY must be set together".into()),
    }
}

/// Validates `MYFEED_PUBLIC_URL` as an absolute http(s) origin with an optional path.
fn normalize_public_url(raw: &str) -> Result<String, String> {
    let value = raw.trim().trim_end_matches('/');
    let rest = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"));
    let Some(rest) = rest else {
        return Err("MYFEED_PUBLIC_URL must start with http:// or https://".into());
    };
    if rest.is_empty()
        || rest.starts_with('/')
        || value.contains(['?', '#', '"', '\'', '<', '>', ' '])
    {
        return Err(
            "MYFEED_PUBLIC_URL must be an absolute http(s) URL without query or fragment".into(),
        );
    }
    Ok(value.to_owned())
}

fn site_config_from_env() -> Result<SiteConfig, Box<dyn std::error::Error>> {
    let base_path = match std::env::var("MYFEED_BASE_PATH") {
        Ok(value) => normalize_base_path(&value)?,
        Err(std::env::VarError::NotPresent) => String::new(),
        Err(error) => return Err(format!("invalid MYFEED_BASE_PATH: {error}").into()),
    };
    let brand = std::env::var("MYFEED_BRAND")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "MyFeed".to_owned());
    let tagline = std::env::var("MYFEED_TAGLINE")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let home_url = match std::env::var("MYFEED_HOME_URL") {
        Ok(value) if !value.trim().is_empty() => {
            if !is_safe_url(&value) {
                return Err("MYFEED_HOME_URL must be http(s):// or a relative / path".into());
            }
            Some(value.trim().to_owned())
        }
        _ => None,
    };
    let nav_links = match std::env::var("MYFEED_NAV_LINKS") {
        Ok(value) => parse_nav_links(&value)?,
        Err(std::env::VarError::NotPresent) => Vec::new(),
        Err(error) => return Err(format!("invalid MYFEED_NAV_LINKS: {error}").into()),
    };
    let post_mode = match std::env::var("MYFEED_POST_MODE") {
        Ok(value) => PostMode::parse(&value)?,
        Err(std::env::VarError::NotPresent) => PostMode::Moderated,
        Err(error) => return Err(format!("invalid MYFEED_POST_MODE: {error}").into()),
    };
    let max_image_bytes = match std::env::var("MYFEED_MAX_IMAGE_BYTES") {
        Ok(value) if !value.trim().is_empty() => {
            let parsed = value
                .trim()
                .parse::<usize>()
                .map_err(|_| "MYFEED_MAX_IMAGE_BYTES must be a positive integer")?;
            if parsed == 0 || parsed > MAX_CONFIGURED_IMAGE_BYTES {
                return Err(format!(
                    "MYFEED_MAX_IMAGE_BYTES must be between 1 and {MAX_CONFIGURED_IMAGE_BYTES}"
                )
                .into());
            }
            parsed
        }
        _ => MAX_IMAGE_BYTES,
    };
    let max_served_image_bytes = match std::env::var("MYFEED_MAX_SERVED_IMAGE_BYTES") {
        Ok(value) if !value.trim().is_empty() => {
            let parsed = value
                .trim()
                .parse::<usize>()
                .map_err(|_| "MYFEED_MAX_SERVED_IMAGE_BYTES must be a positive integer")?;
            if parsed == 0 || parsed > MAX_CONFIGURED_IMAGE_BYTES {
                return Err(format!(
                    "MYFEED_MAX_SERVED_IMAGE_BYTES must be between 1 and {MAX_CONFIGURED_IMAGE_BYTES}"
                )
                .into());
            }
            parsed
        }
        _ => MAX_SERVED_IMAGE_BYTES,
    };
    let brand_split = brand_split_from_env(home_url.as_deref())?;
    let public_url = match std::env::var("MYFEED_PUBLIC_URL") {
        Ok(value) if !value.trim().is_empty() => Some(normalize_public_url(&value)?),
        _ => None,
    };
    let description = std::env::var("MYFEED_DESCRIPTION")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let analytics_enabled = std::env::var("MYFEED_ANALYTICS").map_or(true, |value| {
        value != "0" && !value.eq_ignore_ascii_case("false")
    });
    let seed_sample = std::env::var("MYFEED_SEED_SAMPLE").map_or(true, |value| {
        value != "0" && !value.eq_ignore_ascii_case("false")
    });
    let site = SiteConfig {
        base_path,
        brand,
        tagline,
        home_url,
        nav_links,
        post_mode,
        max_image_bytes,
        max_image_data: max_image_data_for(max_image_bytes),
        max_served_image_bytes,
        brand_split,
        public_url,
        description,
        analytics_enabled,
        seed_sample,
    };
    Ok(site)
}

/// Trusted extra `<head>` HTML: `MYFEED_HEAD_FILE`, else `head.html` next to the theme CSS.
fn head_html_from_env(
    theme_css: Option<&Path>,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let head_html = match std::env::var_os("MYFEED_HEAD_FILE") {
        Some(path) => {
            let path = PathBuf::from(path);
            Some(std::fs::read_to_string(&path).map_err(|error| {
                format!(
                    "MYFEED_HEAD_FILE={} could not be read: {error}",
                    path.display()
                )
            })?)
        }
        None => theme_css
            .map(|theme| theme.with_file_name("head.html"))
            .filter(|path| path.is_file())
            .map(|path| {
                std::fs::read_to_string(&path).map_err(|error| {
                    format!("theme head {} could not be read: {error}", path.display())
                })
            })
            .transpose()?,
    };
    Ok(head_html)
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let bind = std::env::var("MYFEED_BIND").unwrap_or_else(|_| DEFAULT_BIND.to_owned());
    let csrf_secret =
        std::env::var("MYFEED_CSRF_SECRET").unwrap_or_else(|_| DEFAULT_CSRF.to_owned());
    let admin_token =
        std::env::var("MYFEED_ADMIN_TOKEN").unwrap_or_else(|_| DEFAULT_ADMIN.to_owned());
    let admin_path = match std::env::var("MYFEED_ADMIN_PATH") {
        Ok(value) => admin_path(&value)?,
        Err(std::env::VarError::NotPresent) => "/admin".to_owned(),
        Err(error) => return Err(format!("invalid MYFEED_ADMIN_PATH: {error}").into()),
    };
    let theme_css = std::env::var_os("MYFEED_THEME_CSS").map(PathBuf::from);
    let configured_preload_image = match std::env::var("MYFEED_THEME_PRELOAD_IMAGE") {
        Ok(name) => Some(name),
        Err(std::env::VarError::NotPresent) => None,
        Err(error) => return Err(format!("invalid MYFEED_THEME_PRELOAD_IMAGE: {error}").into()),
    };
    let theme_preload_image = theme_preload_image(theme_css.as_deref(), configured_preload_image)?;
    let footer_html = std::env::var_os("MYFEED_FOOTER_FILE")
        .map(PathBuf::from)
        .map(|path| {
            std::fs::read_to_string(&path).map_err(|error| {
                format!(
                    "MYFEED_FOOTER_FILE={} could not be read: {error}",
                    path.display()
                )
            })
        })
        .transpose()?;
    let head_html = head_html_from_env(theme_css.as_deref())?;
    let favicon_file = validate_theme_files(theme_css.as_deref())?;

    let site = site_config_from_env()?;

    let db_path = std::env::var("MYFEED_DB").unwrap_or_else(|_| ".myfeed.sqlite".to_owned());
    let store = FeedStore::open(db_path);
    if site.seed_sample {
        seed_if_empty(&store);
    }
    let index = MemorySearchAdapter::new();
    rebuild_search_index(&store, &index)?;
    let translator = load_translator()?;
    let negotiator = locale_negotiator();

    let profiler_enabled = std::env::var("MYFEED_PROFILER").map_or(true, |value| {
        value != "0" && !value.eq_ignore_ascii_case("false")
    });
    let profiler_store = Arc::new(ProfileStore::new(50));
    let _ = tracing_subscriber::registry()
        .with(ProfilerLogLayer)
        .with(tracing_subscriber::fmt::layer().with_target(true))
        .try_init();

    let state = Arc::new(AppState {
        store,
        index,
        csrf: HmacCsrfTokenManager::new(csrf_secret.as_bytes()),
        matcher: UrlMatcher::new(routes_with_base(&admin_path, &site.base_path)?),
        admin_token,
        translator,
        negotiator,
        profiler: Arc::clone(&profiler_store),
        notifier: NullTransport::new(),
        theme_css,
        theme_preload_image,
        footer_html,
        head_html,
        show_admin_link: admin_path == "/admin",
        favicon_file,
        site: site.clone(),
    });

    let state_for_handler = Arc::clone(&state);
    let mut async_kernel = AsyncHttpKernel::from_async_fn(move |request: &mut Request| {
        let state = Arc::clone(&state_for_handler);
        Box::pin(async move { handle(state.as_ref(), request).await })
    });
    async_kernel.push_middleware(serenade_minify::HtmlMinifier);
    if profiler_enabled {
        async_kernel.push_middleware(AsyncProfilerMiddleware::new(
            Arc::clone(&profiler_store),
            ProfilerConfig::enabled(50),
        ));
    }

    println!("demo-html listening on http://{bind}{}/", site.base_path);
    println!(
        "Admin: open {}{} and sign in with the configured token",
        site.base_path, admin_path
    );
    if profiler_enabled {
        println!(
            "Profiler: http://{bind}{}/_profiler (disable with MYFEED_PROFILER=0)",
            site.base_path
        );
    }

    // Keep room for ordinary form fields and the multipart envelope even when the
    // image limit is tiny, and allow the configured image plus that overhead.
    let payload_limit = payload_limit_for(site.max_image_bytes);
    serve(&bind, state, async_kernel, payload_limit)
}

/// Serves requests, backfilling missing link preview thumbnails in the background.
fn serve(
    bind: &str,
    state: Arc<AppState>,
    async_kernel: AsyncHttpKernel,
    payload_limit: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async move {
        tokio::spawn(async move {
            crate::posts::backfill_preview_images(&state).await;
        });
        serenade_http_actix::listen_with_payload_limit(bind, async_kernel, payload_limit).await
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::MAX_IMAGE_BYTES;

    fn handle(state: &AppState, request: &mut Request) -> Result<Response, HttpError> {
        tokio::runtime::Runtime::new()
            .expect("test runtime")
            .block_on(super::handle(state, request))
    }

    #[test]
    fn article_create_and_edit_use_persisted_previews_and_allow_link_only_posts() {
        use crate::preview::LinkPreview;
        use serenade_security::CsrfTokenManager;

        let state = state();
        let url = "https://www.phoronix.com/news/Codex-R600-UVD-FIx-Linux-7.5";
        state
            .store
            .save_link_preview(
                url,
                &LinkPreview {
                    title: "Codex R600 UVD fix".into(),
                    image_url: Some("https://www.phoronix.com/thumbnail.jpg".into()),
                    id: 0,
                    has_local_image: false,
                },
            )
            .unwrap();
        state
            .store
            .save_preview_image(url, Some(("image/png", b"\x89PNG\r\n\x1a\n")))
            .unwrap();
        let token = state.csrf.get_token("post").unwrap();
        let mut request = Request::new(Method::Post, "/posts")
            .with_header("Authorization", DEFAULT_ADMIN)
            .with_header("content-type", "application/x-www-form-urlencoded")
            .with_body(format!(
                "_token={}&body=&embed_url={url}&category=Work",
                token.value()
            ));
        assert_eq!(handle(&state, &mut request).unwrap().status(), 303);
        let post = state.store.get_post(1).unwrap();
        assert_eq!(post.embed_url.as_deref(), Some(url));
        for path in ["/", "/posts/1"] {
            let html = get(&state, path, "", false).unwrap();
            let html = html.body_str().unwrap();
            assert!(html.contains("Codex R600 UVD fix"));
            assert!(html.contains(r#"src="/previews/1/image""#));
            assert!(!html.contains("thumbnail.jpg"));
            assert!(html.contains(&format!("href=\"{url}\"")));
        }
        let token = state.csrf.get_token("edit-1").unwrap();
        let mut edit = Request::new(Method::Post, "/admin/posts/1/edit")
            .with_header("Authorization", DEFAULT_ADMIN)
            .with_header("content-type", "application/x-www-form-urlencoded")
            .with_body(format!(
                "_token={}&body=Edited&embed_url={url}&category=Work",
                token.value()
            ));
        assert_eq!(handle(&state, &mut edit).unwrap().status(), 303);
        assert_eq!(state.store.get_post(1).unwrap().body, "Edited");

        for (body, link) in [("", ""), ("text", "javascript:alert(1)")] {
            let token = state.csrf.get_token("post").unwrap();
            let mut request = Request::new(Method::Post, "/posts")
                .with_header("content-type", "application/x-www-form-urlencoded")
                .with_body(format!(
                    "_token={}&body={body}&embed_url={link}&category=Work",
                    token.value()
                ));
            assert_eq!(handle(&state, &mut request).unwrap().status(), 400);
            assert_eq!(state.store.posts().len(), 1);
        }
    }

    #[test]
    fn existing_soundcloud_profile_posts_render_as_web_links() {
        use crate::preview::LinkPreview;

        let state = state();
        let url = "https://soundcloud.com/nativerigo";
        state.store.add_post(NewPost {
            body: "<p>Profile</p>".into(),
            embed_url: Some(url.into()),
            image_data: None,
            category: "Work".into(),
        });
        for path in ["/", "/posts/1"] {
            let response = get(&state, path, "", false).unwrap();
            let html = response.body_str().unwrap();
            assert!(html.contains(&format!("href=\"{url}\"")));
            assert!(!html.contains("w.soundcloud.com/player/"));
        }
        state
            .store
            .save_link_preview(
                url,
                &LinkPreview {
                    title: "RIGO".into(),
                    image_url: None,
                    id: 0,
                    has_local_image: false,
                },
            )
            .unwrap();
        let response = get(&state, "/posts/1", "", false).unwrap();
        assert!(response.body_str().unwrap().contains("RIGO"));
    }

    #[test]
    fn visitor_posts_stay_private_until_admin_approval() {
        use serenade_security::CsrfTokenManager;

        let state = state();
        let token = state.csrf.get_token("post").unwrap();
        let mut submit = Request::new(Method::Post, "/posts")
            .with_header("content-type", "application/x-www-form-urlencoded")
            .with_body(format!(
                "_token={}&body=uniquependingtext&category=life",
                token.value()
            ));
        let response = handle(&state, &mut submit).unwrap();
        assert_eq!(response.status(), 200);
        assert!(
            response
                .body_str()
                .unwrap()
                .contains("after admin approval")
        );
        assert_eq!(state.store.pending_posts().unwrap().len(), 1);
        assert_eq!(state.store.latest_id().unwrap(), 0);
        assert!(
            !get(&state, "/", "", false)
                .unwrap()
                .body_str()
                .unwrap()
                .contains("uniquependingtext")
        );
        assert!(
            !get(&state, "/search", "q=uniquependingtext", false)
                .unwrap()
                .body_str()
                .unwrap()
                .contains("/posts/1")
        );
        assert_eq!(
            get(&state, "/posts/1", "", false)
                .unwrap_err()
                .status_code(),
            404
        );
        assert_eq!(
            get(&state, "/posts/1/image", "", false)
                .unwrap_err()
                .status_code(),
            404
        );
        assert_eq!(
            get(&state, "/admin/pending-posts/1/image", "", false)
                .unwrap_err()
                .status_code(),
            404
        );
        assert!(state.store.add_comment(1, "hidden".into()).is_none());
        assert!(state.store.like_post(1).is_none());

        let admin =
            &mut Request::new(Method::Get, "/admin").with_header("Authorization", DEFAULT_ADMIN);
        let admin_html = handle(&state, admin).unwrap();
        assert!(admin_html.body_str().unwrap().contains("uniquependingtext"));

        let token = state.csrf.get_token("approve-post-1").unwrap();
        let mut unauthorized = Request::new(Method::Post, "/admin/pending-posts/1/approve")
            .with_header("content-type", "application/x-www-form-urlencoded")
            .with_body(format!("_token={}", token.value()));
        assert_eq!(
            handle(&state, &mut unauthorized).unwrap_err().status_code(),
            401
        );
        let mut invalid_csrf = Request::new(Method::Post, "/admin/pending-posts/1/approve")
            .with_header("Authorization", DEFAULT_ADMIN)
            .with_header("content-type", "application/x-www-form-urlencoded")
            .with_body("_token=invalid");
        assert_eq!(
            handle(&state, &mut invalid_csrf).unwrap_err().status_code(),
            400
        );
        let mut approve = Request::new(Method::Post, "/admin/pending-posts/1/approve")
            .with_header("Authorization", DEFAULT_ADMIN)
            .with_header("content-type", "application/x-www-form-urlencoded")
            .with_body(format!("_token={}", token.value()));
        assert_eq!(handle(&state, &mut approve).unwrap().status(), 303);
        assert!(state.store.pending_posts().unwrap().is_empty());
        assert_eq!(state.store.latest_id().unwrap(), 1);
        assert!(
            get(&state, "/posts/1", "", false)
                .unwrap()
                .body_str()
                .unwrap()
                .contains("uniquependingtext")
        );
        assert!(
            get(&state, "/search", "q=uniquependingtext", false)
                .unwrap()
                .body_str()
                .unwrap()
                .contains("/posts/1")
        );
    }

    #[test]
    fn admin_can_preview_and_reject_pending_images() {
        use serenade_security::CsrfTokenManager;

        let state = state();
        state
            .store
            .add_pending_post(&NewPost {
                body: "<p>Pending</p>".into(),
                embed_url: None,
                image_data: Some("data:image/png;base64,YQ==".into()),
                category: "life".into(),
            })
            .unwrap();
        assert_eq!(
            get(&state, "/posts/1/image", "", false)
                .unwrap_err()
                .status_code(),
            404
        );
        let mut preview = Request::new(Method::Get, "/admin/pending-posts/1/image")
            .with_header("Authorization", DEFAULT_ADMIN);
        assert_eq!(handle(&state, &mut preview).unwrap().status(), 200);
        let token = state.csrf.get_token("reject-post-1").unwrap();
        let mut reject = Request::new(Method::Post, "/admin/pending-posts/1/reject")
            .with_header("Authorization", DEFAULT_ADMIN)
            .with_header("content-type", "application/x-www-form-urlencoded")
            .with_body(format!("_token={}", token.value()));
        assert_eq!(handle(&state, &mut reject).unwrap().status(), 303);
        assert!(state.store.pending_posts().unwrap().is_empty());
        assert_eq!(
            get(&state, "/posts/1", "", false)
                .unwrap_err()
                .status_code(),
            404
        );
    }

    #[test]
    fn fresh_demo_includes_meet_serenade_without_duplicates() {
        let store = FeedStore::open_memory();
        seed_if_empty(&store);
        let posts = store.posts();
        assert_eq!(posts.len(), 2);
        assert_eq!(posts[0].id, 2);
        assert_eq!(posts[0].category, "Work");
        assert_eq!(
            posts[0].body,
            "<h2>Meet Serenade</h2><p>Serenade is a Rust framework for building dependable web applications, with practical tools for routing, forms, security, and server-rendered HTML.</p>"
        );
        assert!(posts[1].body.contains("Hello World"));

        seed_if_empty(&store);
        assert_eq!(store.posts().len(), 2);
    }

    #[test]
    fn pending_post_prevents_demo_reseeding() {
        let store = FeedStore::open_memory();
        store
            .add_pending_post(&NewPost {
                body: "Pending".into(),
                embed_url: None,
                image_data: None,
                category: "life".into(),
            })
            .unwrap();
        seed_if_empty(&store);
        assert_eq!(store.pending_posts().unwrap().len(), 1);
        assert_eq!(store.latest_id().unwrap(), 0);
    }

    fn state() -> AppState {
        let locale = Locale::new("en").expect("locale");
        let mut translator = Translator::new(locale.clone());
        translator
            .load_path(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("translations"))
            .expect("translations");
        AppState {
            store: FeedStore::open_memory(),
            index: MemorySearchAdapter::new(),
            csrf: HmacCsrfTokenManager::new(DEFAULT_CSRF.as_bytes()),
            matcher: UrlMatcher::new(routes("/admin").expect("routes")),
            admin_token: DEFAULT_ADMIN.into(),
            translator,
            negotiator: LocaleNegotiator::new(locale.clone())
                .with_allowed(vec![
                    locale,
                    Locale::new("fr").expect("fr"),
                    Locale::new("nl").expect("nl"),
                    Locale::new("ru").expect("ru"),
                    Locale::new("uk").expect("uk"),
                ])
                .with_cookie_name(LOCALE_COOKIE),
            profiler: Arc::new(ProfileStore::new(50)),
            notifier: NullTransport::new(),
            theme_css: None,
            theme_preload_image: None,
            footer_html: None,
            head_html: None,
            show_admin_link: true,
            favicon_file: None,
            site: SiteConfig::default(),
        }
    }

    fn get(state: &AppState, path: &str, query: &str, ajax: bool) -> Result<Response, HttpError> {
        let mut request = Request::new(Method::Get, path).with_query(query);
        if ajax {
            request = request.with_header("x-myfeed-ajax", "1");
        }
        handle(state, &mut request)
    }

    #[test]
    fn editing_accepts_images_up_to_the_default_limit() {
        use serenade_security::CsrfTokenManager;

        let state = state();
        seed_if_empty(&state.store);
        let token = state.csrf.get_token("edit-2").expect("CSRF token");
        let boundary = "myfeed-test-boundary";
        for size in [600 * 1024, MAX_IMAGE_BYTES, MAX_IMAGE_BYTES + 1] {
            let mut body = format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"_token\"\r\n\r\n{}\r\n\
                 --{boundary}\r\nContent-Disposition: form-data; name=\"body\"\r\n\r\n<p>edited</p>\r\n\
                 --{boundary}\r\nContent-Disposition: form-data; name=\"image\"; filename=\"image.png\"\r\n\
                 Content-Type: image/png\r\n\r\n",
                token.value()
            )
            .into_bytes();
            body.extend(vec![b'a'; size]);
            body.extend(format!("\r\n--{boundary}--\r\n").as_bytes());
            let mut request = Request::new(Method::Post, "/admin/posts/2/edit")
                .with_header("Authorization", format!("Bearer {DEFAULT_ADMIN}"))
                .with_header(
                    "content-type",
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .with_body(body);
            let response = handle(&state, &mut request).expect("edit response");
            let expected = if size <= MAX_IMAGE_BYTES {
                "/posts/2"
            } else {
                "/admin/posts/2/edit"
            };
            assert_eq!(response.headers().get("location"), Some(expected));
            let image = get(&state, "/posts/2/image", "", false).expect("stored image");
            assert_eq!(image.body().len(), size.min(MAX_IMAGE_BYTES));
        }
    }

    #[test]
    fn public_navigation_omits_the_current_page() {
        let state = state();
        for locale in ["en", "fr"] {
            for (page, present, absent) in [
                ("/", "href=\"/search\"", "href=\"/\""),
                ("/search", "href=\"/\"", "href=\"/search\""),
            ] {
                let mut request = Request::new(Method::Get, page)
                    .with_header("cookie", format!("_locale={locale}"));
                let response = handle(&state, &mut request).expect("page");
                let html = response.body_str().expect("page HTML");
                let nav = html
                    .split("<nav ")
                    .nth(1)
                    .expect("navigation")
                    .split("</nav>")
                    .next()
                    .expect("navigation end");
                assert!(nav.contains(present), "{page} {locale}");
                assert!(!nav.contains(absent), "{page} {locale}");
                assert!(nav.contains("href=\"/admin\""), "{page} {locale}");
            }
        }
    }

    #[test]
    fn public_tagline_links_to_serenade_in_both_languages() {
        let state = state();
        for (locale, expected) in [
            ("en", "Open public wall · self-hosted with "),
            ("fr", "Mur public ouvert · auto-hébergé avec "),
        ] {
            for page in ["/", "/search"] {
                let mut request = Request::new(Method::Get, page)
                    .with_header("cookie", format!("_locale={locale}"));
                let response = handle(&state, &mut request).expect("page");
                let html = response.body_str().expect("page HTML");
                assert!(
                    html.contains(&format!(
                        r#"{expected}<a href="https://serenade.rs/">Serenade</a>"#
                    )),
                    "{page} {locale}"
                );
            }
        }
    }

    #[test]
    fn custom_admin_path_moves_routes_and_hides_public_links() {
        let mut state = state();
        let prefix = "/private-test";
        state.matcher = UrlMatcher::new(routes(prefix).expect("custom routes"));
        state.show_admin_link = false;
        seed_if_empty(&state.store);

        for page in ["/", "/search"] {
            let response = get(&state, page, "", false).expect("public page");
            let html = response.body_str().expect("public HTML");
            assert!(!html.contains("class=\"admin-link"));
            assert!(!html.contains(prefix));
        }
        assert_eq!(
            get(&state, "/admin", "", false)
                .expect_err("old admin path")
                .status_code(),
            404
        );
        let login = get(&state, prefix, "", false).expect("custom login");
        let html = login.body_str().expect("login HTML");
        assert!(html.contains("action=\"/private-test/login\""));
        let token = html
            .split("name=\"_token\"")
            .nth(1)
            .expect("CSRF field")
            .split("value=\"")
            .nth(1)
            .expect("CSRF value")
            .split('"')
            .next()
            .expect("CSRF token");
        let mut request = Request::new(Method::Post, "/private-test/login")
            .with_header("content-type", "application/x-www-form-urlencoded")
            .with_body(format!("_token={token}&token={DEFAULT_ADMIN}"));
        let response = handle(&state, &mut request).expect("login");
        assert_eq!(response.status(), 303);
        assert_eq!(response.headers().get("location"), Some(prefix));
        let cookie = response.headers().get("set-cookie").expect("login cookie");

        let mut request = Request::new(Method::Get, prefix).with_header("cookie", cookie);
        let dashboard = handle(&state, &mut request).expect("dashboard");
        let html = dashboard.body_str().expect("dashboard HTML");
        assert!(html.contains("/private-test/categories"));
        assert!(html.contains("/private-test/logout"));

        for page in [
            "/private-test/categories",
            "/private-test/categories/new",
            "/private-test/posts/2/edit",
        ] {
            let mut request = Request::new(Method::Get, page).with_header("cookie", cookie);
            let response = handle(&state, &mut request).expect("admin page");
            assert_eq!(response.status(), 200);
            assert!(
                response
                    .body_str()
                    .expect("HTML")
                    .contains("/private-test/")
            );
            assert!(!response.body_str().expect("HTML").contains("/admin/"));
        }
        let mut edit = Request::new(Method::Post, "/private-test/posts/2/edit")
            .with_header("cookie", cookie)
            .with_header("content-type", "application/x-www-form-urlencoded")
            .with_body("_token=invalid");
        assert_eq!(
            handle(&state, &mut edit)
                .expect("invalid edit")
                .headers()
                .get("location"),
            Some("/private-test/posts/2/edit")
        );
    }

    #[test]
    fn admin_path_rejects_reserved_and_invalid_segments() {
        assert_eq!(admin_path("custom-123").expect("valid"), "/custom-123");
        assert_eq!(admin_path("/custom_123").expect("valid"), "/custom_123");
        for value in [
            "",
            "/",
            "posts",
            "search",
            "_profiler",
            "x/y",
            "//x",
            "{id}",
            "a?b",
            "..",
        ] {
            assert!(admin_path(value).is_err(), "{value}");
        }
    }

    #[test]
    fn configured_favicon_serves_the_site_icon() {
        let mut state = state();
        let default = get(&state, "/favicon.ico", "", false).expect("default icon");
        assert_eq!(default.status(), 200);
        assert_eq!(default.body(), include_bytes!("../assets/favicon.ico"));

        let path = std::env::temp_dir().join(format!(
            "serenade-myfeed-favicon-test-{}.ico",
            std::process::id()
        ));
        std::fs::write(&path, b"example icon").expect("write icon");
        state.favicon_file = Some(path.clone());
        let response = get(&state, "/favicon.ico", "", false).expect("custom icon");
        assert_eq!(response.status(), 200);
        assert_eq!(response.body(), b"example icon");
        assert_eq!(response.headers().get("content-type"), Some("image/x-icon"));
        assert_eq!(response.headers().get("cache-control"), Some("no-store"));
        std::fs::remove_file(path).expect("remove icon");
        assert_eq!(
            get(&state, "/favicon.ico", "", false)
                .expect("missing icon response")
                .status(),
            500
        );
    }

    #[test]
    fn custom_footer_preserves_default_and_removes_about() {
        let mut state = state();
        let default = get(&state, "/", "", false).expect("default feed");
        let html = default.body_str().expect("default HTML");
        assert!(html.contains("href=\"#about-myfeed\""));
        assert!(html.contains("id=\"about-myfeed\""));

        state.footer_html =
            Some(r#"Built with <a href="https://serenade.rs/">Serenade</a>"#.into());
        let customized = get(&state, "/", "", false).expect("customized feed");
        let html = customized.body_str().expect("customized HTML");
        assert!(html.contains(r#"Built with <a href="https://serenade.rs/">Serenade</a>"#));
        assert!(!html.contains("about-myfeed"));
        assert!(!html.contains("Bootstrap + Quill"));
    }

    #[test]
    fn configured_theme_css_is_live_and_not_cached() {
        let directory =
            std::env::temp_dir().join(format!("serenade-myfeed-theme-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("create theme test directory");
        let path = directory.join("theme.css");
        std::fs::write(&path, "body.myfeed { color: teal; }").expect("write theme");

        let mut state = state();
        state.theme_css = Some(path.clone());
        let response = get(&state, "/assets/myfeed.css", "", false).expect("theme response");
        let body = response.body_str().expect("CSS body");
        assert!(body.starts_with("/* MyFeed: Bootstrap purple theme */"));
        assert!(body.ends_with("body.myfeed { color: teal; }"));
        assert_eq!(
            response.headers().get("content-type"),
            Some("text/css; charset=utf-8")
        );
        assert_eq!(response.headers().get("cache-control"), Some("no-store"));

        std::fs::write(&path, "body.myfeed { color: olive; }").expect("update theme");
        let refreshed = get(&state, "/assets/myfeed.css", "", false).expect("refreshed theme");
        assert!(
            refreshed
                .body_str()
                .expect("refreshed CSS body")
                .ends_with("body.myfeed { color: olive; }")
        );

        std::fs::remove_file(path).expect("remove theme file");
        std::fs::remove_dir(directory).expect("remove theme test directory");
    }

    #[test]
    fn theme_assets_are_served_only_from_the_configured_theme() {
        let directory = std::env::temp_dir().join(format!(
            "serenade-myfeed-theme-images-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).expect("create theme directory");
        let image = directory.join("header.webp");
        std::fs::write(&image, b"example image").expect("write image");
        let mut state = state();
        assert_eq!(
            get(&state, "/assets/theme/header.webp", "", false)
                .expect_err("no theme")
                .status_code(),
            404
        );
        state.theme_css = Some(directory.join("theme.css"));
        let response = get(&state, "/assets/theme/header.webp", "", false).expect("image");
        assert_eq!(response.body(), b"example image");
        assert_eq!(response.headers().get("content-type"), Some("image/webp"));
        assert_eq!(response.headers().get("cache-control"), Some("no-cache"));
        let etag = response
            .headers()
            .get("etag")
            .expect("image etag")
            .to_owned();
        let mut request = Request::new(Method::Get, "/assets/theme/header.webp")
            .with_header("if-none-match", &etag);
        let unchanged = handle(&state, &mut request).expect("unchanged image");
        assert_eq!(unchanged.status(), 304);
        assert_eq!(unchanged.body(), b"");
        std::fs::write(&image, b"changed image").expect("replace image");
        let mut request = Request::new(Method::Get, "/assets/theme/header.webp")
            .with_header("if-none-match", &etag);
        let changed = handle(&state, &mut request).expect("changed image");
        assert_eq!(changed.status(), 200);
        assert_eq!(changed.body(), b"changed image");
        assert_ne!(changed.headers().get("etag"), Some(etag.as_str()));

        let script = directory.join("decor.js");
        std::fs::write(&script, b"example script").expect("write script");
        let response = get(&state, "/assets/theme/decor.js", "", false).expect("script");
        assert_eq!(response.body(), b"example script");
        assert_eq!(
            response.headers().get("content-type"),
            Some("text/javascript; charset=utf-8")
        );
        assert_eq!(response.headers().get("cache-control"), Some("no-store"));

        for path in [
            "/assets/theme/missing.png",
            "/assets/theme/theme.css",
            "/assets/theme/..%2Fheader.webp",
            "/assets/theme/.header.webp",
        ] {
            assert_eq!(
                get(&state, path, "", false)
                    .expect_err("invalid or missing image")
                    .status_code(),
                404,
                "{path}"
            );
        }
        std::fs::remove_file(script).expect("remove script");
        std::fs::remove_file(image).expect("remove image");
        std::fs::remove_dir(directory).expect("remove theme directory");
    }

    #[test]
    fn configured_theme_image_is_preloaded_only_on_full_public_headers() {
        let mut state = state();
        let response = get(&state, "/", "", false).expect("feed");
        assert_eq!(response.headers().get("link"), None);
        state.theme_preload_image = Some("header.webp".into());
        for path in ["/", "/search"] {
            let response = get(&state, path, "", false).expect("public page");
            assert_eq!(
                response.headers().get("link"),
                Some("</assets/theme/header.webp>; rel=preload; as=image")
            );
        }
        let fragment = get(&state, "/", "", true).expect("feed fragment");
        assert_eq!(fragment.headers().get("link"), None);
        let admin = get(&state, "/admin", "", false).expect("admin");
        assert_eq!(admin.headers().get("link"), None);
    }

    #[test]
    fn default_theme_preload_uses_existing_header_unless_overridden() {
        let directory = std::env::temp_dir().join(format!(
            "serenade-myfeed-theme-preload-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).expect("create theme directory");
        let theme = directory.join("theme.css");
        assert_eq!(
            theme_preload_image(Some(&theme), None).expect("missing header"),
            None
        );
        assert_eq!(theme_preload_image(None, None).expect("no theme"), None);
        let header = directory.join("header.webp");
        std::fs::write(&header, b"image").expect("write header");
        assert_eq!(
            theme_preload_image(Some(&theme), None)
                .expect("default header")
                .as_deref(),
            Some("header.webp")
        );
        assert_eq!(
            theme_preload_image(Some(&theme), Some("other.png".into()))
                .expect("custom header")
                .as_deref(),
            Some("other.png")
        );
        assert!(theme_preload_image(Some(&theme), Some("../header.webp".into())).is_err());
        assert!(theme_preload_image(None, Some("header.webp".into())).is_err());
        std::fs::remove_file(header).expect("remove header");
        std::fs::remove_dir(directory).expect("remove theme directory");
    }

    #[test]
    fn missing_configured_theme_returns_an_explicit_error() {
        let mut state = state();
        state.theme_css = Some(
            std::env::temp_dir()
                .join(format!(
                    "serenade-myfeed-theme-missing-{}",
                    std::process::id()
                ))
                .join("missing.css"),
        );

        let response = get(&state, "/assets/myfeed.css", "", false).expect("error response");
        assert_eq!(response.status(), 500);
        assert_eq!(
            response.body_str(),
            Some("Configured MyFeed theme CSS could not be read.")
        );
        assert_eq!(response.headers().get("cache-control"), Some("no-store"));
    }

    #[test]
    fn initial_html_and_fragments_have_bounded_media_free_cards() {
        let state = state();
        let data = format!(
            "data:image/png;base64,{}",
            BASE64.encode(vec![1; MAX_IMAGE_BYTES])
        );
        for _ in 0..25 {
            state.store.add_post(NewPost {
                body: "<p>image fixture</p>".into(),
                image_data: Some(data.clone()),
                embed_url: None,
                category: "life".into(),
            });
        }
        let response = get(&state, "/", "", false).expect("initial page");
        let html = response.body_str().expect("html");
        assert_eq!(html.matches("<article ").count(), 20);
        assert!(!html.contains("data:image/"));
        assert!(html.contains("/posts/25/image"));
        assert!(html.contains("data-image-preview"));
        assert!(html.contains("id=\"image-modal\""));
        assert!(html.len() < 150_000, "initial HTML: {} bytes", html.len());
        let fragment = get(&state, "/", "before=6&ceiling=25", true).expect("fragment");
        let html = fragment.body_str().expect("fragment html");
        assert_eq!(html.matches("<article ").count(), 5);
        assert!(!html.contains("<html"));
        assert!(!html.contains("<script"));
        assert!(!html.contains("data:image/"));
        assert!(html.contains("data-image-preview"));
        assert!(!html.contains("id=\"image-modal\""));
        assert!(html.contains("data-has-older=\"false\""));
        let old = get(&state, "/posts/1", "", false).expect("old post");
        assert!(
            old.body_str()
                .expect("post html")
                .contains("id=\"image-modal\"")
        );
        assert_eq!(
            old.body_str()
                .expect("post html")
                .matches("<article ")
                .count(),
            1
        );
        let legacy = get(&state, "/", "around=1", true).expect("legacy anchor");
        assert!(
            legacy
                .body_str()
                .expect("legacy html")
                .contains("id=\"post-1\"")
        );
    }

    #[test]
    fn image_routes_preserve_bytes_and_revalidate_after_editing() {
        let state = state();
        seed_if_empty(&state.store);
        let first = get(&state, "/posts/2/image", "", false).expect("image");
        assert_eq!(first.body(), include_bytes!("../assets/meet-serenade.png"));
        assert_eq!(first.headers().get("content-type"), Some("image/png"));
        let etag = first.headers().get("etag").expect("etag");
        let mut request =
            Request::new(Method::Get, "/posts/2/image").with_header("if-none-match", etag);
        assert_eq!(handle(&state, &mut request).expect("cached").status(), 304);
        state.store.update_post(
            2,
            &NewPost {
                body: "edited".into(),
                category: "life".into(),
                embed_url: None,
                image_data: Some("data:image/png;base64,aGVsbG8=".into()),
            },
        );
        let changed = handle(&state, &mut request).expect("edited image");
        assert_eq!(changed.status(), 200);
        assert_eq!(changed.body(), b"hello");
        assert_ne!(changed.headers().get("etag"), Some(etag));
        assert_eq!(
            get(&state, "/posts/1/image", "", false)
                .expect_err("no image")
                .status_code(),
            404
        );
        assert!(state.store.delete_post(2));
        assert_eq!(
            get(&state, "/posts/2/image", "", false)
                .expect_err("deleted")
                .status_code(),
            404
        );
        let bad = state.store.add_post(NewPost {
            body: "bad image fixture".into(),
            category: "life".into(),
            embed_url: None,
            image_data: Some("data:image/png;base64,!!!!".into()),
        });
        assert_eq!(
            get(&state, &format!("/posts/{}/image", bad.id), "", false)
                .expect_err("invalid image")
                .status_code(),
            500
        );
    }

    #[test]
    fn appended_admin_cards_keep_csrf_actions_and_translations() {
        let state = state();
        for _ in 0..25 {
            state.store.add_post(NewPost {
                body: "<p>admin fixture</p>".into(),
                category: "life".into(),
                embed_url: None,
                image_data: None,
            });
        }
        let mut request = Request::new(Method::Get, "/")
            .with_query("before=6&ceiling=25")
            .with_header("x-myfeed-ajax", "1")
            .with_header("authorization", format!("Bearer {DEFAULT_ADMIN}"))
            .with_header("cookie", "_locale=fr");
        let fragment = handle(&state, &mut request).expect("admin fragment");
        let html = fragment.body_str().expect("html");
        assert_eq!(html.matches("data-clitorine-delete ").count(), 5);
        assert!(html.contains("Commentaires"));
        assert!(html.contains("/admin/posts/5/edit"));
        let token = html
            .split("data-delete-token=\"")
            .nth(1)
            .expect("delete token")
            .split('"')
            .next()
            .expect("token");
        let mut delete = Request::new(Method::Post, "/admin/posts/5/delete")
            .with_header("authorization", format!("Bearer {DEFAULT_ADMIN}"))
            .with_header("content-type", "application/x-www-form-urlencoded")
            .with_body(format!("_token={token}"));
        assert_eq!(handle(&state, &mut delete).expect("delete").status(), 303);
        assert!(
            state
                .store
                .get_summary(5)
                .expect("deleted lookup")
                .is_none()
        );
        let mut invalid = Request::new(Method::Post, "/admin/posts/4/delete")
            .with_header("authorization", format!("Bearer {DEFAULT_ADMIN}"))
            .with_header("content-type", "application/x-www-form-urlencoded")
            .with_body("_token=invalid");
        handle(&state, &mut invalid).expect("invalid CSRF redirect");
        assert!(
            state
                .store
                .get_summary(4)
                .expect("protected post")
                .is_some()
        );
        let mut edit = Request::new(Method::Get, "/admin/posts/4/edit")
            .with_header("authorization", format!("Bearer {DEFAULT_ADMIN}"));
        let response = handle(&state, &mut edit).expect("edit page");
        assert!(
            response
                .body_str()
                .expect("html")
                .contains("href=\"/posts/4\"")
        );
        assert_eq!(response.status(), 200);
    }

    #[test]
    fn cursors_and_comment_routes_have_explicit_contracts() {
        let state = state();
        assert!(
            get(&state, "/", "", false)
                .expect("empty")
                .body_str()
                .expect("html")
                .contains("No posts yet")
        );
        for query in [
            "before=0",
            "before=-1",
            "before=abc",
            "before=",
            "before=1&before=2",
            "around=&around=1",
            "around=1&around=",
            "around=0",
            "around=abc",
            "before=2&after=3",
            "around=3&ceiling=2",
            "before",
            "before=18446744073709551615",
        ] {
            assert_eq!(
                get(&state, "/", query, true)
                    .expect_err(query)
                    .status_code(),
                400
            );
        }

        let post = state.store.add_post(NewPost {
            body: "comments".into(),
            category: "life".into(),
            embed_url: None,
            image_data: None,
        });
        for i in 0..12 {
            let comment = state
                .store
                .add_comment(post.id, format!("approved {i}"))
                .expect("comment");
            assert!(state.store.approve_comment(comment.id));
        }
        state
            .store
            .add_comment(post.id, "PRIVATE PENDING FIXTURE".into())
            .expect("pending");
        let path = format!("/posts/{}/comments", post.id);
        let preview = get(&state, &path, "", true).expect("comments");
        let html = preview.body_str().expect("comments html");
        assert_eq!(html.matches("data-comment-id=").count(), 10);
        assert!(!html.contains("PRIVATE PENDING"));
        let next = get(&state, &path, "after=10", true).expect("next comments");
        assert_eq!(
            next.body_str()
                .expect("html")
                .matches("data-comment-id=")
                .count(),
            2
        );
        assert!(
            get(&state, &path, "after=10", false)
                .expect("no-JS comments")
                .body_str()
                .expect("document")
                .contains("<html")
        );
        let missing = get(&state, "/", "around=100", true).expect("deleted anchor");
        assert_eq!(missing.headers().get("x-myfeed-missing"), Some("1"));
        assert_eq!(
            get(&state, "/feed/latest", "", false)
                .expect("latest")
                .body_str(),
            Some("1")
        );
    }

    #[test]
    fn empty_jump_opens_feed() {
        let state = state();
        seed_if_empty(&state.store);
        let response = get(&state, "/", "around=", false).expect("empty jump");
        assert_eq!(response.status(), 200);
        let html = response.body_str().expect("feed HTML");
        assert!(html.contains("Hello World"));
        assert!(html.contains("Meet Serenade"));
        assert!(html.contains("<iframe"));
        assert!(!html.contains("data-release-media"));
        assert!(!html.contains("id=\"feed-jump\""));

        let fragment = get(&state, "/", "around=", true).expect("empty jump fragment");
        assert_eq!(fragment.status(), 200);
        assert_eq!(fragment.headers().get("x-myfeed-missing"), Some("0"));
        assert!(fragment.body_str().expect("fragment").contains("post-2"));
    }

    #[test]
    fn seed_preserves_complete_meet_serenade_post() {
        let store = FeedStore::open_memory();
        seed_if_empty(&store);
        let post = store.get_post(2).expect("seeded Post #2");
        assert_eq!(
            post.body,
            "<h2>Meet Serenade</h2><p>Serenade is a Rust framework for building dependable web applications, with practical tools for routing, forms, security, and server-rendered HTML.</p>"
        );
        assert_eq!(post.category, "Work");
        assert!(post.embed_url.is_none());
        let image = post.image_data.expect("original attached image");
        let encoded = image
            .strip_prefix("data:image/png;base64,")
            .expect("PNG data URL");
        let decoded = base64::Engine::decode(&BASE64, encoded).expect("valid base64");
        assert_eq!(decoded, include_bytes!("../assets/meet-serenade.png"));
        assert_eq!(decoded.len(), 207_360);

        seed_if_empty(&store);
        assert_eq!(store.posts().len(), 2);
    }

    #[test]
    fn public_pages_include_analytics_and_admin_pages_omit_it() {
        let state = state();
        seed_if_empty(&state.store);
        for path in ["/", "/search", "/posts/1"] {
            let html = get(&state, path, "", false)
                .unwrap_or_else(|_| panic!("{path}"))
                .body_str()
                .expect("public HTML")
                .to_owned();
            assert!(html.contains("G-LX5NNQER1V"), "{path}");
            assert!(html.contains("consent-banner"), "{path}");
        }
        let admin = get(&state, "/admin", "", false).expect("admin login");
        let html = admin.body_str().expect("admin HTML");
        assert!(!html.contains("G-LX5NNQER1V"));
        assert!(!html.contains("consent-banner"));
    }

    #[test]
    fn healthz_and_posts_get_redirect_work_at_root_and_base_path() {
        let root_state = state();
        let health = get(&root_state, "/healthz", "", false).expect("healthz");
        assert_eq!(health.status(), 200);
        assert_eq!(health.body_str().unwrap(), "ok");

        let posts_redir = get(&root_state, "/posts", "", false).expect("GET /posts");
        assert_eq!(posts_redir.status(), 303);
        assert_eq!(posts_redir.headers().get("location"), Some("/"));

        let mut wall_state = state();
        wall_state.site.base_path = "/wall".into();
        wall_state.matcher =
            UrlMatcher::new(routes_with_base("/studio-wall", "/wall").expect("wall routes"));
        wall_state.show_admin_link = false;

        let wall_health = get(&wall_state, "/wall/healthz", "", false).expect("wall healthz");
        assert_eq!(wall_health.status(), 200);

        let no_slash = get(&wall_state, "/wall", "", false).expect("/wall redirect");
        assert_eq!(no_slash.status(), 303);
        assert_eq!(no_slash.headers().get("location"), Some("/wall/"));

        let wall_posts = get(&wall_state, "/wall/posts", "", false).expect("/wall/posts redirect");
        assert_eq!(wall_posts.status(), 303);
        assert_eq!(wall_posts.headers().get("location"), Some("/wall/"));

        let wall_js = get(&wall_state, "/wall/assets/myfeed.js", "", false).expect("myfeed.js");
        assert_eq!(wall_js.status(), 200);
    }

    #[test]
    fn base_path_whitelabel_admin_only_and_five_locales_render() {
        use serenade_security::CsrfTokenManager;

        let mut s = state();
        s.site = SiteConfig {
            base_path: "/wall".into(),
            brand: "Studio Notes - Wall".into(),
            tagline: Some("Studio notes".into()),
            home_url: Some("https://studio.example/".into()),
            nav_links: vec![crate::state::NavLink {
                label: "Works".into(),
                url: "https://studio.example/en/works".into(),
            }],
            post_mode: PostMode::AdminOnly,
            max_image_bytes: 8 * 1024 * 1024,
            max_image_data: max_image_data_for(8 * 1024 * 1024),
            ..SiteConfig::default()
        };
        s.site.analytics_enabled = false;
        s.site.seed_sample = false;
        s.matcher =
            UrlMatcher::new(routes_with_base("/secret-wall", "/wall").expect("wall routes"));
        s.show_admin_link = false;

        let post = s.store.add_post(NewPost {
            body: "<p>Fresque</p>".into(),
            embed_url: None,
            image_data: Some("data:image/png;base64,iVBORw0KGgo=".into()),
            category: "Work".into(),
        });

        let feed = get(&s, "/wall/", "", false).expect("wall feed");
        let html = feed.body_str().unwrap();
        assert!(html.contains("Studio Notes - Wall"));
        assert!(html.contains("Studio notes"));
        assert!(html.contains("https://studio.example/en/works"));
        assert!(html.contains("data-base-path=\"/wall\""));
        assert!(html.contains("/wall/assets/myfeed.css"));
        assert!(html.contains("/wall/assets/myfeed.js"));
        assert!(html.contains("/wall/locale/nl"));
        assert!(html.contains("/wall/locale/ru"));
        assert!(html.contains("/wall/locale/uk"));
        assert!(html.contains(&format!("/wall/posts/{}/image", post.id)));
        assert!(
            !html.contains("composer-trigger"),
            "admin_only must hide visitor composer"
        );
        assert!(
            !html.contains("consent-banner"),
            "analytics=0 must hide consent banner"
        );

        let token = s.csrf.get_token("post").unwrap();
        let mut req = Request::new(Method::Post, "/wall/posts")
            .with_header("content-type", "application/x-www-form-urlencoded")
            .with_body(format!("_token={}&body=hello&category=Work", token.value()).into_bytes());
        let err = handle(&s, &mut req).unwrap_err();
        assert_eq!(err.status_code(), 403);

        let login_token = s.csrf.get_token("admin-login").unwrap();
        let mut login_req = Request::new(Method::Post, "/wall/secret-wall/login")
            .with_header("content-type", "application/x-www-form-urlencoded")
            .with_body(
                format!("_token={}&token={DEFAULT_ADMIN}", login_token.value()).into_bytes(),
            );
        let login_response = handle(&s, &mut login_req).expect("admin login");
        assert_eq!(login_response.status(), 303);
        assert_eq!(
            login_response.headers().get("location"),
            Some("/wall/secret-wall")
        );
        assert!(
            login_response
                .headers()
                .get("set-cookie")
                .unwrap()
                .contains("Path=/wall;")
        );

        let nl = get(&s, "/wall/locale/nl", "", false).expect("nl locale");
        assert_eq!(nl.status(), 303);
        assert_eq!(nl.headers().get("location"), Some("/wall/"));
        assert!(
            nl.headers()
                .get("set-cookie")
                .unwrap()
                .contains("_locale=nl; Path=/wall;")
        );

        let ru = get(&s, "/wall/locale/ru", "", false).expect("ru locale");
        assert!(
            ru.headers()
                .get("set-cookie")
                .unwrap()
                .contains("_locale=ru; Path=/wall;")
        );

        let uk = get(&s, "/wall/locale/uk", "", false).expect("uk locale");
        assert_eq!(uk.status(), 303);
        assert_eq!(uk.headers().get("location"), Some("/wall/"));
        assert!(
            uk.headers()
                .get("set-cookie")
                .unwrap()
                .contains("_locale=uk; Path=/wall;")
        );
    }

    #[test]
    fn nav_links_and_base_path_validation() {
        assert_eq!(normalize_base_path("").unwrap(), "");
        assert_eq!(normalize_base_path("/").unwrap(), "");
        assert_eq!(normalize_base_path("/wall/").unwrap(), "/wall");
        assert!(normalize_base_path("wall").is_err());
        assert!(normalize_base_path("/wall/../bad").is_err());
        assert!(parse_nav_links(r#"[{"label":"Bad","url":"javascript:alert(1)"}]"#).is_err());
        assert_eq!(
            parse_nav_links(r#"[{"label":"Home","url":"https://example.com/"}]"#)
                .unwrap()
                .len(),
            1
        );
    }

    fn mounted_state(base_path: &str, admin_path: &str) -> AppState {
        let mut s = state();
        s.site.base_path = base_path.to_owned();
        s.matcher =
            UrlMatcher::new(routes_with_base(admin_path, base_path).expect("mounted routes"));
        s
    }

    fn multipart_body(boundary: &str, token: &str, image: Option<&[u8]>) -> Vec<u8> {
        let mut body = Vec::new();
        for (name, value) in [
            ("_token", token),
            ("body", "<p>edited</p>"),
            ("category", "Work"),
        ] {
            body.extend(
                format!(
                    "--{boundary}C1LFContent-Disposition: form-data; name=Q{name}QC1LFC1LF{value}C1LF"
                )
                .replace("C1LF", "\r\n")
                .replace('Q', "\"")
                .as_bytes(),
            );
        }
        if let Some(image) = image {
            body.extend(
                format!(
                    "--{boundary}C1LFContent-Disposition: form-data; name=QimageQ; filename=Qimage.pngQC1LFContent-Type: image/pngC1LFC1LF"
                )
                .replace("C1LF", "\r\n")
                .replace('Q', "\"")
                .as_bytes(),
            );
            body.extend_from_slice(image);
            body.extend_from_slice(b"\r\n");
        }
        body.extend(
            format!("--{boundary}--C1LF")
                .replace("C1LF", "\r\n")
                .as_bytes(),
        );
        body
    }

    #[test]
    fn mounted_admin_session_ignores_legacy_root_cookie_and_logout_clears_it() {
        use serenade_security::CsrfTokenManager;

        let s = mounted_state("/wall", "/secret-wall");
        let login_token = s.csrf.get_token("admin-login").unwrap();
        let mut login_req = Request::new(Method::Post, "/wall/secret-wall/login")
            .with_header("content-type", "application/x-www-form-urlencoded")
            .with_body(
                format!("_token={}&token={DEFAULT_ADMIN}", login_token.value()).into_bytes(),
            );
        let login = handle(&s, &mut login_req).expect("admin login");
        let cookie = login.headers().get("set-cookie").unwrap().to_owned();
        assert!(
            cookie.starts_with(&format!(
                "myfeed_admin_mounted_2fwall={DEFAULT_ADMIN}; Path=/wall;"
            )),
            "{cookie}"
        );

        let mut legacy = Request::new(Method::Get, "/wall/secret-wall")
            .with_header("cookie", format!("myfeed_admin={DEFAULT_ADMIN}"));
        let legacy_page = handle(&s, &mut legacy).expect("legacy cookie request");
        assert!(
            legacy_page.body_str().unwrap().contains("Admin token"),
            "legacy root cookie must not authenticate under a base path"
        );

        let mut current = Request::new(Method::Get, "/wall/secret-wall").with_header(
            "cookie",
            format!("myfeed_admin_mounted_2fwall={DEFAULT_ADMIN}"),
        );
        let current_page = handle(&s, &mut current).expect("mounted cookie request");
        assert!(!current_page.body_str().unwrap().contains("Admin token"));

        let logout_token = s.csrf.get_token("admin-logout").unwrap();
        let mut logout_req = Request::new(Method::Post, "/wall/secret-wall/logout")
            .with_header("content-type", "application/x-www-form-urlencoded")
            .with_header(
                "cookie",
                format!("myfeed_admin_mounted_2fwall={DEFAULT_ADMIN}"),
            )
            .with_body(format!("_token={}", logout_token.value()).into_bytes());
        let logout = handle(&s, &mut logout_req).expect("logout");
        let cleared = logout.headers().get("set-cookie").unwrap();
        assert!(
            cleared.starts_with("myfeed_admin_mounted_2fwall=; Path=/wall;")
                && cleared.contains("Max-Age=0"),
            "{cleared}"
        );

        let root = state();
        assert_eq!(root.site.admin_cookie_name(), "myfeed_admin");
    }

    #[test]
    fn base_path_is_exposed_on_the_html_element_for_head_scripts() {
        let s = mounted_state("/wall", "/admin");
        let feed = get(&s, "/wall/", "", false).expect("feed");
        let html = feed.body_str().unwrap();
        assert!(
            html.contains("<html lang=\"en\" data-base-path=\"/wall\">"),
            "{html}"
        );
        assert!(
            crate::analytics::HEAD_SCRIPT
                .contains("document.documentElement.getAttribute(\"data-base-path\")")
        );
    }

    #[test]
    fn category_admin_pages_keep_the_base_path_in_assets() {
        let s = mounted_state("/wall", "/admin");
        let mut request = Request::new(Method::Get, "/wall/admin/categories")
            .with_header("Authorization", format!("Bearer {DEFAULT_ADMIN}"));
        let response = handle(&s, &mut request).expect("categories");
        assert_eq!(response.status(), 200);
        let html = response.body_str().unwrap();
        assert!(html.contains("href=\"/wall/assets/myfeed.css"), "{html}");
        assert!(html.contains("src=\"/wall/assets/myfeed.js"), "{html}");
        assert!(!html.contains("href=\"/assets/myfeed.css"));
    }

    #[test]
    fn composer_forms_carry_the_configured_image_limit() {
        let mut s = state();
        s.site.max_image_bytes = 4 * 1024 * 1024;
        let feed = get(&s, "/", "", false).expect("feed");
        assert!(
            feed.body_str()
                .unwrap()
                .contains("data-max-image-bytes=\"4194304\"")
        );
    }

    #[test]
    fn payload_limit_keeps_room_for_forms_and_large_images() {
        assert_eq!(payload_limit_for(1), 2 * MAX_IMAGE_BYTES);
        assert_eq!(payload_limit_for(MAX_IMAGE_BYTES), 2 * MAX_IMAGE_BYTES);
        assert_eq!(payload_limit_for(20 * 1024 * 1024), 21 * 1024 * 1024);
    }

    #[test]
    fn uploads_above_the_default_multipart_limit_reach_the_image_check() {
        use serenade_security::CsrfTokenManager;

        let mut s = state();
        seed_if_empty(&s.store);
        s.site.max_image_bytes = 20 * 1024 * 1024;
        s.site.max_image_data = max_image_data_for(s.site.max_image_bytes);
        let token = s.csrf.get_token("edit-2").unwrap();
        let boundary = "myfeed-large-boundary";
        let image = vec![b'a'; 9 * 1024 * 1024];
        let mut request = Request::new(Method::Post, "/admin/posts/2/edit")
            .with_header("Authorization", format!("Bearer {DEFAULT_ADMIN}"))
            .with_header(
                "content-type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .with_body(multipart_body(boundary, token.value(), Some(&image)));
        let response = handle(&s, &mut request).expect("edit response");
        assert_eq!(response.headers().get("location"), Some("/posts/2"));
        assert!(s.store.image_data(2).unwrap().is_some());
    }

    #[test]
    fn text_only_edit_keeps_an_image_larger_than_a_lowered_limit() {
        use serenade_security::CsrfTokenManager;

        let mut s = state();
        seed_if_empty(&s.store);
        let before = s.store.image_data(2).unwrap().expect("seed image");
        s.site.max_image_bytes = 16;
        s.site.max_image_data = max_image_data_for(16);
        let token = s.csrf.get_token("edit-2").unwrap();
        let boundary = "myfeed-keep-boundary";
        let mut request = Request::new(Method::Post, "/admin/posts/2/edit")
            .with_header("Authorization", format!("Bearer {DEFAULT_ADMIN}"))
            .with_header(
                "content-type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .with_body(multipart_body(boundary, token.value(), None));
        let response = handle(&s, &mut request).expect("edit response");
        assert_eq!(response.headers().get("location"), Some("/posts/2"));
        assert_eq!(
            s.store.image_data(2).unwrap().as_deref(),
            Some(before.as_str())
        );
        let post = s.store.get_post(2).unwrap();
        assert!(post.body.contains("edited"), "{}", post.body);
    }

    #[test]
    fn profiler_back_link_points_to_the_mounted_root() {
        let root = state();
        let page = get(&root, "/_profiler", "", false).expect("root profiler");
        assert!(
            page.body_str()
                .unwrap()
                .contains("<a href=\"/\">Back to app</a>"),
            "root profiler keeps the host root link"
        );

        let mounted = mounted_state("/wall", "/admin");
        let page = get(&mounted, "/wall/_profiler", "", false).expect("mounted profiler");
        let html = page.body_str().unwrap();
        assert!(html.contains("<a href=\"/wall/\">Back to app</a>"),);
        assert!(!html.contains("<a href=\"/\">Back to app</a>"), "{html}");
    }

    #[test]
    fn stored_image_over_a_lowered_limit_is_still_served() {
        let mut s = state();
        seed_if_empty(&s.store);
        let stored = s.store.image_data(2).unwrap().expect("seed image");
        let before = get(&s, "/posts/2/image", "", false).expect("image before");
        assert_eq!(before.status(), 200);
        let before_body = before.body().to_vec();
        assert!(!before_body.is_empty(), "stored image body");

        s.site.max_image_bytes = 1;
        s.site.max_image_data = max_image_data_for(1);
        assert!(stored.len() > s.site.max_image_data);
        let after = get(&s, "/posts/2/image", "", false).expect("image after lowered limit");
        assert_eq!(after.status(), 200);
        assert_eq!(after.body(), before_body.as_slice());
    }

    #[test]
    fn mounted_admin_cookie_names_differ_per_base_path() {
        let name = |base: &str| mounted_state(base, "/admin").site.admin_cookie_name();
        assert_eq!(state().site.admin_cookie_name(), "myfeed_admin");
        assert_eq!(name("/wall"), "myfeed_admin_mounted_2fwall");
        let names = [
            name("/wall"),
            name("/wall/inner"),
            name("/wall_inner"),
            name("/wall-inner"),
            name("/other"),
        ];
        let unique: std::collections::HashSet<&String> = names.iter().collect();
        assert_eq!(unique.len(), names.len(), "{names:?}");

        // A sibling mount's session cookie does not authenticate here.
        let s = mounted_state("/wall", "/secret-wall");
        let sibling = name("/wall/inner");
        let mut request = Request::new(Method::Get, "/wall/secret-wall")
            .with_header("cookie", format!("{sibling}={DEFAULT_ADMIN}"));
        let page = handle(&s, &mut request).expect("sibling cookie request");
        assert!(page.body_str().unwrap().contains("Admin token"));
        let own = s.site.admin_cookie_name();
        let mut request = Request::new(Method::Get, "/wall/secret-wall")
            .with_header("cookie", format!("{own}={DEFAULT_ADMIN}"));
        let page = handle(&s, &mut request).expect("own cookie request");
        assert!(!page.body_str().unwrap().contains("Admin token"));
    }

    #[test]
    fn base_path_rejects_dot_segments_and_prefixes_matching_routes() {
        assert!(normalize_base_path("/wall/.").is_err());
        assert!(normalize_base_path("/./wall").is_err());
        assert_eq!(normalize_base_path("/v1.2").unwrap(), "/v1.2");
        assert_eq!(prefixed_url("/feed", "/feed/latest"), "/feed/feed/latest");
        assert_eq!(prefixed_url("/feed", "/"), "/feed/");
        assert_eq!(prefixed_url("/admin", "/admin"), "/admin/admin");
        assert_eq!(prefixed_url("", "/feed/latest"), "/feed/latest");

        let s = mounted_state("/feed", "/admin");
        let latest = get(&s, "/feed/feed/latest", "", true).expect("mounted latest");
        assert_eq!(latest.status(), 200);
    }

    fn get_with_host(state: &AppState, path: &str, host: &str) -> Response {
        let mut request = Request::new(Method::Get, path).with_header("host", host);
        handle(state, &mut request).expect("page")
    }

    #[test]
    fn theme_footer_is_rendered_on_every_public_page() {
        let mut state = state();
        seed_if_empty(&state.store);
        let id = state.store.latest_id().expect("latest");
        for custom in [false, true] {
            state.footer_html = custom.then(|| "<span id=\"custom-footer\">Custom</span>".into());
            for path in [
                "/".to_owned(),
                "/search?q=meet".to_owned(),
                format!("/posts/{id}"),
            ] {
                let (path, query) = path.split_once('?').unwrap_or((path.as_str(), ""));
                let response = get(&state, path, query, false).expect("public page");
                assert_eq!(response.status(), 200, "{path}");
                let html = response.body_str().expect("html");
                assert_eq!(html.matches("<footer").count(), 1, "{path}");
                if custom {
                    assert!(html.contains("id=\"custom-footer\""), "{path}");
                    assert!(!html.contains("about-myfeed"), "{path}");
                } else {
                    assert!(html.contains("href=\"#about-myfeed\""), "{path}");
                    assert_eq!(html.matches("id=\"about-myfeed\"").count(), 1, "{path}");
                }
            }
        }
    }

    #[test]
    fn public_pages_get_default_head_metadata() {
        let mut state = state();
        seed_if_empty(&state.store);
        state.site.public_url = Some("https://feed.example".into());
        let feed = get_with_host(&state, "/", "ignored.example");
        let html = feed.body_str().expect("feed");
        assert!(html.contains("<title>MyFeed</title>"));
        assert!(html.contains("<meta name=\"description\""));
        assert!(html.contains("<link rel=\"canonical\" href=\"https://feed.example/\" />"));
        assert!(html.contains("<meta property=\"og:type\" content=\"website\" />"));
        assert!(html.contains("<meta property=\"og:url\" content=\"https://feed.example/\" />"));

        let search = get_with_host(&state, "/search", "ignored.example");
        let html = search.body_str().expect("search");
        assert!(html.contains("<title>MyFeed · Search</title>"));
        assert!(html.contains("href=\"https://feed.example/search\""));

        let post = state.store.add_post(NewPost {
            body: "<p>Tom &amp; Jerry <strong>escape</strong> together</p>".into(),
            embed_url: None,
            image_data: Some(format!(
                "data:image/png;base64,{}",
                BASE64.encode(include_bytes!("../assets/favicon.png"))
            )),
            category: "life".into(),
        });
        let page = get_with_host(&state, &format!("/posts/{}", post.id), "ignored.example");
        let html = page.body_str().expect("post");
        assert!(
            html.contains("<title>Tom &amp; Jerry escape together · MyFeed</title>"),
            "{html}"
        );
        assert!(html.contains(
            "<meta property=\"og:description\" content=\"Tom &amp; Jerry escape together\" />"
        ));
        assert!(html.contains("<meta property=\"og:type\" content=\"article\" />"));
        let image = format!("https://feed.example/posts/{}/image", post.id);
        assert!(html.contains(&format!(
            "<meta property=\"og:image\" content=\"{image}\" />"
        )));
        let canonical = format!("https://feed.example/posts/{}", post.id);
        assert!(html.contains(&format!("<link rel=\"canonical\" href=\"{canonical}\" />")));
    }

    #[test]
    fn head_metadata_uses_request_host_and_theme_head_html() {
        let mut state = state();
        state.head_html = Some("<meta name=\"theme-color\" content=\"#123456\" />".into());
        let response = get_with_host(&state, "/", "wall.example:8443");
        let html = response.body_str().expect("feed");
        assert!(html.contains("<link rel=\"canonical\" href=\"http://wall.example:8443/\" />"));
        assert!(html.contains("<meta name=\"theme-color\" content=\"#123456\" />"));

        let mut request = Request::new(Method::Get, "/")
            .with_header("host", "wall.example")
            .with_header("x-forwarded-proto", "https");
        let response = handle(&state, &mut request).expect("feed");
        assert!(
            response
                .body_str()
                .expect("feed")
                .contains("href=\"https://wall.example/\"")
        );
    }

    #[test]
    fn split_brand_renders_two_links_only_when_configured() {
        let mut state = mounted_state("/wall", "/admin");
        let single = get(&state, "/wall/", "", false).expect("feed");
        let html = single.body_str().expect("feed");
        assert!(html.contains(
            r#"<a class="myfeed-brand-link text-decoration-none text-reset" href="/wall">MyFeed</a>"#
        ));
        assert!(!html.contains("myfeed-brand-primary"));

        state.site.brand_split = Some(crate::state::BrandSplit {
            primary: "Example Owner".into(),
            primary_url: "https://example.com/".into(),
            secondary: "Wall".into(),
        });
        for path in ["/wall/", "/wall/search"] {
            let response = get(&state, path, "", false).expect("page");
            let html = response.body_str().expect("page");
            assert!(
                html.contains(r#"href="https://example.com/">Example Owner</a>"#),
                "{path}"
            );
            assert!(html.contains(r#"href="/wall">Wall</a>"#), "{path}");
        }
    }

    #[test]
    fn stored_images_above_the_serving_cap_are_refused() {
        let mut state = state();
        let bytes = include_bytes!("../assets/favicon.png");
        let post = state.store.add_post(NewPost {
            body: "<p>image</p>".into(),
            embed_url: None,
            image_data: Some(format!("data:image/png;base64,{}", BASE64.encode(bytes))),
            category: "life".into(),
        });
        let path = format!("/posts/{}/image", post.id);
        let served = get(&state, &path, "", false).expect("image");
        assert_eq!(served.status(), 200);
        assert_eq!(
            served.headers().get("content-length"),
            Some(bytes.len().to_string().as_str())
        );
        assert_eq!(
            served.headers().get("cache-control"),
            Some("public, max-age=300, must-revalidate")
        );
        assert!(served.headers().get("etag").is_some());

        state.site.max_served_image_bytes = bytes.len() - 1;
        let refused = get(&state, &path, "", false).expect_err("refused image");
        assert_eq!(refused.status_code(), 413);
    }

    #[test]
    fn default_image_limits_are_five_and_twenty_mib() {
        let site = SiteConfig::default();
        assert_eq!(site.max_image_bytes, 5 * 1024 * 1024);
        assert_eq!(site.max_served_image_bytes, 20 * 1024 * 1024);
        assert_eq!(site.max_image_data, max_image_data_for(5 * 1024 * 1024));
    }

    #[test]
    fn stored_preview_thumbnails_are_served_locally_under_the_base_path() {
        use crate::preview::LinkPreview;

        const PNG: &[u8] = b"\x89PNG\r\n\x1a\nlocal";
        let state = mounted_state("/wall", "/admin");
        let url = "https://example.com/article";
        state
            .store
            .save_link_preview(
                url,
                &LinkPreview {
                    title: "Stored article".into(),
                    image_url: Some("https://cdn.example.com/remote-thumb.png".into()),
                    id: 0,
                    has_local_image: false,
                },
            )
            .unwrap();
        state.store.add_post(NewPost {
            body: "<p>Article</p>".into(),
            embed_url: Some(url.into()),
            image_data: None,
            category: "Work".into(),
        });
        let preview = state.store.link_preview(url).unwrap().unwrap();

        // Without a local copy, the remote thumbnail is not hot-linked.
        let html = get(&state, "/wall/posts/1", "", false).unwrap();
        let html = html.body_str().unwrap();
        assert!(html.contains("Stored article"));
        assert!(!html.contains("remote-thumb.png"));
        assert!(!html.contains("/previews/"));
        assert_eq!(
            get(
                &state,
                &format!("/wall/previews/{}/image", preview.id),
                "",
                false
            )
            .unwrap_err()
            .status_code(),
            404
        );

        state
            .store
            .save_preview_image(url, Some(("image/png", PNG)))
            .unwrap();
        let html = get(&state, "/wall/posts/1", "", false).unwrap();
        let html = html.body_str().unwrap();
        let src = format!("/wall/previews/{}/image", preview.id);
        assert!(html.contains(&format!("src=\"{src}\"")));
        assert!(html.contains("onerror"));
        assert!(!html.contains("remote-thumb.png"));

        let image = get(&state, &src, "", false).unwrap();
        assert_eq!(image.status(), 200);
        assert_eq!(image.body(), PNG);
        assert_eq!(image.headers().get("content-type"), Some("image/png"));
        assert_eq!(
            image.headers().get("x-content-type-options"),
            Some("nosniff")
        );
        assert!(
            image
                .headers()
                .get("cache-control")
                .is_some_and(|value| value.contains("max-age"))
        );
        let etag = image.headers().get("etag").unwrap().to_owned();
        let mut conditional = Request::new(Method::Get, &src).with_header("if-none-match", &etag);
        assert_eq!(handle(&state, &mut conditional).unwrap().status(), 304);

        for path in ["/wall/previews/999/image", "/wall/previews/abc/image"] {
            assert!(get(&state, path, "", false).is_err(), "{path}");
        }
        // The unmounted path is not served under a base path.
        assert!(
            get(
                &state,
                &format!("/previews/{}/image", preview.id),
                "",
                false
            )
            .map_or(true, |response| response.status() != 200)
        );
    }
}
