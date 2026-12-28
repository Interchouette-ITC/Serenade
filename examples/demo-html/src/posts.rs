use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serenade_form::{Form, FormStatus, UploadedFile};
use serenade_http::{HttpError, Request, Response};
use serenade_view::path;

use crate::embed::is_allowed_embed;
use crate::feed::feed_with_flash;
use crate::forms::{build_edit_form, build_login_form, build_post_bind_form};
use crate::html::{admin_login_page, edit_post_page, html_response, redirect};
use crate::preview;
use crate::sanitize::{plain_len, sanitize_post_html};
use crate::search::{index_delete, index_upsert};
use crate::state::{AppState, MAX_BODY_CHARS, PostMode, is_admin, max_image_data_for, ui_for};
use crate::store::NewPost;
use std::hash::{Hash, Hasher};

pub fn handle_post_image(state: &AppState, request: &Request) -> Result<Response, HttpError> {
    let id = route_post_id(request)?;
    let data = state.store.image_data(id);
    image_response(request, data, state.site.max_served_image_bytes)
}

pub fn handle_pending_post_image(
    state: &AppState,
    request: &Request,
) -> Result<Response, HttpError> {
    if !is_admin(request, &state.admin_token, &state.site.admin_cookie_name()) {
        return Err(HttpError::not_found("image missing"));
    }
    let id = route_post_id(request)?;
    image_response(
        request,
        state.store.pending_image_data(id),
        state.site.max_served_image_bytes,
    )
}

/// Serves a stored image.
///
/// The upload limit applies only to new uploads. Serving uses its own cap
/// (`MYFEED_MAX_SERVED_IMAGE_BYTES`, 20 MiB by default, the highest configurable
/// upload limit), so images stored before a limit reduction stay viewable while a
/// stored image above the cap is refused with HTTP 413 instead of being decoded
/// and sent.
fn image_response(
    request: &Request,
    data: rusqlite::Result<Option<String>>,
    max_served_bytes: usize,
) -> Result<Response, HttpError> {
    let data = data
        .map_err(|err| {
            tracing::error!(%err, "read post image");
            HttpError::failed("Could not load image.")
        })?
        .ok_or_else(|| HttpError::not_found("image missing"))?;
    if data.len() > max_image_data_for(max_served_bytes) {
        return Err(HttpError::status(
            413,
            "stored image exceeds the serving limit",
        ));
    }
    let (mime, bytes) = decode_image(&data, usize::MAX, usize::MAX)?;
    if bytes.len() > max_served_bytes {
        return Err(HttpError::status(
            413,
            "stored image exceeds the serving limit",
        ));
    }
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hash);
    mime.hash(&mut hash);
    let etag = format!("\"{:x}\"", hash.finish());
    let length = bytes.len().to_string();
    let response = if request
        .headers()
        .get("if-none-match")
        .is_some_and(|value| value == etag)
    {
        Response::new(304)
    } else {
        Response::new(200)
            .with_header("content-type", mime)
            .with_body(bytes)
    };
    Ok(response
        .with_header("content-length", length)
        .with_header("etag", etag)
        .with_header("cache-control", "public, max-age=300, must-revalidate")
        .with_header("x-content-type-options", "nosniff"))
}

fn decode_image(
    data: &str,
    max_bytes: usize,
    max_data: usize,
) -> Result<(&str, Vec<u8>), HttpError> {
    let fail = || {
        tracing::error!("Invalid stored MyFeed image");
        HttpError::failed("Invalid stored image.")
    };
    if data.len() > max_data {
        return Err(fail());
    }
    let (prefix, encoded) = data.split_once(";base64,").ok_or_else(fail)?;
    let mime = prefix.strip_prefix("data:").ok_or_else(fail)?;
    if !matches!(
        mime,
        "image/png" | "image/jpeg" | "image/jpg" | "image/webp" | "image/gif"
    ) {
        return Err(fail());
    }
    let bytes = BASE64.decode(encoded).map_err(|_| fail())?;
    if bytes.is_empty() || bytes.len() > max_bytes {
        return Err(fail());
    }
    Ok((mime, bytes))
}

fn sanitize_image_data(raw: &str, max_data: usize) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.len() > max_data {
        return None;
    }
    if !(raw.starts_with("data:image/png;base64,")
        || raw.starts_with("data:image/jpeg;base64,")
        || raw.starts_with("data:image/jpg;base64,")
        || raw.starts_with("data:image/webp;base64,")
        || raw.starts_with("data:image/gif;base64,"))
    {
        return None;
    }
    if !raw
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '/' | ';' | ',' | '+' | '=' | '_'))
    {
        return None;
    }
    Some(raw.to_owned())
}

fn uploaded_image_to_data_url(
    file: &UploadedFile,
    max_bytes: usize,
    max_data: usize,
) -> Result<String, &'static str> {
    let bytes = file
        .as_bytes()
        .ok_or("Image upload rejected (type or size).")?;
    if bytes.is_empty() || bytes.len() > max_bytes {
        return Err("Image upload rejected (type or size).");
    }
    let mime = file.content_type().unwrap_or("");
    let mime = match mime {
        "image/png" | "image/jpeg" | "image/jpg" | "image/webp" | "image/gif" => mime,
        _ => return Err("Image upload rejected (type or size)."),
    };
    let encoded = BASE64.encode(bytes);
    let data = format!("data:{mime};base64,{encoded}");
    sanitize_image_data(&data, max_data).ok_or("Image upload rejected (type or size).")
}

async fn parse_new_post(
    state: &AppState,
    form: &Form,
    existing_image: Option<&str>,
) -> Result<NewPost, &'static str> {
    let raw_body = form.get("body").unwrap_or("").trim();
    let body = sanitize_post_html(raw_body);
    let embed_raw = form.get("embed_url").unwrap_or("").trim();
    let mut embed_url = if embed_raw.is_empty() {
        None
    } else if preview::web_url(embed_raw).is_some() {
        Some(embed_raw.to_owned())
    } else {
        return Err("Link must be a valid HTTP or HTTPS URL.");
    };
    if (plain_len(&body) == 0 && embed_url.is_none()) || plain_len(&body) > MAX_BODY_CHARS {
        return Err("Post text or a link is required (max 2000 characters).");
    }
    let image_data = if let Some(file) = form.file("image") {
        Some(uploaded_image_to_data_url(
            file,
            state.site.max_image_bytes,
            state.site.max_image_data,
        )?)
    } else {
        // No replacement uploaded: keep the stored image even if the configured
        // limit was lowered after it was saved. The limit still applies to uploads.
        existing_image.map(str::to_owned)
    };
    let category = form.get("category").unwrap_or("").trim();
    let category = if state.store.has_category(category) {
        category.to_owned()
    } else {
        state
            .store
            .categories()
            .into_iter()
            .next()
            .unwrap_or_else(|| "Life".to_owned())
    };
    if preview::web_url(embed_raw).is_some_and(|url| url.host_str() == Some("on.soundcloud.com")) {
        match preview::resolve_soundcloud_short_link(embed_raw).await {
            Ok(url) => embed_url = Some(url),
            Err(error) => {
                tracing::warn!(%error, "SoundCloud short link could not be resolved; retaining clickable link");
            }
        }
    }
    Ok(NewPost {
        body,
        embed_url,
        image_data,
        category,
    })
}

/// Refreshes the cached link preview of a post's link.
///
/// On creation, a cached preview that already has a local thumbnail is reused.
/// A cached preview without a local thumbnail is fetched again, and editing a
/// post always fetches the preview again, so stale or missing thumbnails are
/// replaced. When a refresh fails, the previously stored preview is kept.
async fn cache_article_preview(
    state: &AppState,
    new: &NewPost,
    refresh: bool,
) -> Result<(), HttpError> {
    let Some(url) = new
        .embed_url
        .as_deref()
        .filter(|url| !is_allowed_embed(url))
    else {
        return Ok(());
    };
    let database_error = |err: rusqlite::Error| {
        tracing::error!(%err, "MyFeed article preview database failure");
        HttpError::failed("Could not save article preview.")
    };
    if !refresh
        && state
            .store
            .link_preview(url)
            .map_err(database_error)?
            .is_some_and(|cached| cached.has_local_image)
    {
        return Ok(());
    }
    refresh_article_preview(state, url)
        .await
        .map_err(database_error)
}

/// Fetches a link preview and stores its thumbnail locally.
///
/// Database errors are returned; network failures are logged and leave the
/// stored preview unchanged.
async fn refresh_article_preview(state: &AppState, url: &str) -> rusqlite::Result<()> {
    let fetched = match preview::fetch(url).await {
        Ok(fetched) => fetched,
        Err(err) => {
            tracing::warn!(%err, "Article preview unavailable; retaining clickable link");
            return Ok(());
        }
    };
    let image = match fetched.image_url.as_deref() {
        Some(image_url) => {
            match preview::fetch_image(image_url, state.site.max_image_bytes).await {
                Ok(image) => Some(image),
                Err(err) => {
                    tracing::warn!(%err, "Article preview thumbnail unavailable");
                    None
                }
            }
        }
        None => None,
    };
    state.store.save_link_preview(url, &fetched)?;
    match image {
        Some(image) => {
            state
                .store
                .save_preview_image(url, Some((image.content_type, &image.bytes)))?;
        }
        // The page no longer advertises an image: drop the stored copy. When the
        // page still advertises one that could not be downloaded, keep the old copy.
        None if fetched.image_url.is_none() => state.store.save_preview_image(url, None)?,
        None => {}
    }
    Ok(())
}

/// Stores local thumbnails for previews saved before thumbnails were kept locally.
///
/// Runs in the background at startup, one preview at a time. Previews whose page
/// or image cannot be fetched stay without a thumbnail until the next restart or
/// until their post is edited.
pub async fn backfill_preview_images(state: &AppState) {
    let urls = match state.store.previews_without_local_image() {
        Ok(urls) => urls,
        Err(err) => {
            tracing::warn!(%err, "Could not list link previews to backfill");
            return;
        }
    };
    if urls.is_empty() {
        return;
    }
    tracing::info!(count = urls.len(), "Backfilling link preview thumbnails");
    for url in urls {
        if is_allowed_embed(&url) {
            continue;
        }
        if let Err(err) = refresh_article_preview(state, &url).await {
            tracing::warn!(%err, "Could not store backfilled link preview");
        }
    }
}

/// Serves a locally stored link preview thumbnail.
pub fn handle_preview_image(state: &AppState, request: &Request) -> Result<Response, HttpError> {
    let id = request
        .attributes()
        .get::<String>("id")
        .and_then(|id| id.parse::<i64>().ok())
        .filter(|id| *id > 0)
        .ok_or_else(|| HttpError::bad_request("bad preview id"))?;
    let (content_type, bytes) = state
        .store
        .preview_image(id)
        .map_err(|err| {
            tracing::error!(%err, "read link preview image");
            HttpError::failed("Could not load preview image.")
        })?
        .ok_or_else(|| HttpError::not_found("preview image missing"))?;
    if preview::sniff_image_type(&bytes) != Some(content_type.as_str()) {
        return Err(HttpError::not_found("preview image missing"));
    }
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hash);
    content_type.hash(&mut hash);
    let etag = format!("\"{:x}\"", hash.finish());
    let length = bytes.len().to_string();
    let response = if request
        .headers()
        .get("if-none-match")
        .is_some_and(|value| value == etag)
    {
        Response::new(304)
    } else {
        Response::new(200)
            .with_header("content-type", content_type)
            .with_body(bytes)
    };
    Ok(response
        .with_header("content-length", length)
        .with_header("etag", etag)
        .with_header("cache-control", "public, max-age=300, must-revalidate")
        .with_header("x-content-type-options", "nosniff"))
}

pub async fn handle_post_create(
    state: &AppState,
    request: &Request,
) -> Result<Response, HttpError> {
    let admin = is_admin(request, &state.admin_token, &state.site.admin_cookie_name());
    if state.site.post_mode == PostMode::AdminOnly && !admin {
        return Err(HttpError::status(
            403,
            "Posting is restricted to the site owner.",
        ));
    }
    let categories = state.store.categories();
    let mut form = build_post_bind_form("post", &categories, state.site.max_image_bytes);
    match form.handle_request(request, &state.csrf) {
        Ok(FormStatus::Bound) if form.is_valid() => {
            match parse_new_post(state, &form, None).await {
                Ok(new) => {
                    cache_article_preview(state, &new, false).await?;
                    if admin || state.site.post_mode == PostMode::Open {
                        let post = state.store.add_post(new);
                        index_upsert(state, &post).map_err(|error| {
                            tracing::error!(%error, id = post.id, "index published post");
                            HttpError::failed("Could not index published post.")
                        })?;
                        Ok(redirect(&state.site.url("/")))
                    } else {
                        state.store.add_pending_post(&new).map_err(|error| {
                            tracing::error!(%error, "save pending post");
                            HttpError::failed("Could not save pending post.")
                        })?;
                        let message = ui_for(state, request).t("post_pending_notice");
                        feed_with_flash(state, request, Some(&message), false, false)
                    }
                }
                Err(msg) => feed_with_flash(state, request, Some(msg), true, true),
            }
        }
        Ok(FormStatus::Bound) => {
            feed_with_flash(state, request, Some("Post body is required."), true, true)
        }
        Ok(FormStatus::NotSubmitted) => Ok(redirect(&state.site.url("/"))),
        Err(_) => feed_with_flash(
            state,
            request,
            Some("Invalid form or CSRF token. Reload and try again."),
            true,
            true,
        ),
    }
}

pub fn route_post_id(request: &Request) -> Result<u64, HttpError> {
    request
        .attributes()
        .get::<String>("id")
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|id| *id > 0 && i64::try_from(*id).is_ok())
        .ok_or_else(|| HttpError::bad_request("bad post id"))
}

pub fn handle_post_edit_get(state: &AppState, request: &Request) -> Result<Response, HttpError> {
    if !is_admin(request, &state.admin_token, &state.site.admin_cookie_name()) {
        let login = build_login_form(&state.csrf, state.matcher.collection())?;
        return Ok(html_response(
            401,
            admin_login_page(
                &ui_for(state, request),
                state.matcher.collection(),
                &login,
                Some("Sign in first."),
            ),
        ));
    }
    let id = route_post_id(request)?;
    let Some(post) = state.store.get_post(id) else {
        return Err(HttpError::not_found("post missing"));
    };
    let categories = state.store.categories();
    let form = build_edit_form(
        &state.csrf,
        state.matcher.collection(),
        &categories,
        &post,
        &state.site.base_path,
        state.site.max_image_bytes,
    )?;
    Ok(html_response(
        200,
        edit_post_page(
            &ui_for(state, request),
            state.matcher.collection(),
            id,
            &form,
            None,
        ),
    ))
}

pub async fn handle_post_edit_post(
    state: &AppState,
    request: &Request,
) -> Result<Response, HttpError> {
    if !is_admin(request, &state.admin_token, &state.site.admin_cookie_name()) {
        let login = build_login_form(&state.csrf, state.matcher.collection())?;
        return Ok(html_response(
            401,
            admin_login_page(
                &ui_for(state, request),
                state.matcher.collection(),
                &login,
                Some("Sign in first."),
            ),
        ));
    }
    let id = route_post_id(request)?;
    let Some(post) = state.store.get_post(id) else {
        return Err(HttpError::not_found("post missing"));
    };
    let form_name = format!("edit-{id}");
    let categories = state.store.categories();
    let mut form = build_post_bind_form(form_name, &categories, state.site.max_image_bytes);
    let existing_image = post.image_data.clone();
    match form.handle_request(request, &state.csrf) {
        Ok(FormStatus::Bound) if form.is_valid() => {
            match parse_new_post(state, &form, existing_image.as_deref()).await {
                Ok(new) => {
                    cache_article_preview(state, &new, true).await?;
                    let _ = state.store.update_post(id, &new);
                    if let Some(post) = state.store.get_post(id) {
                        index_upsert(state, &post).map_err(|error| {
                            tracing::error!(%error, id, "index edited post");
                            HttpError::failed("Could not index edited post.")
                        })?;
                    }
                    Ok(redirect(&state.site.url(&format!("/posts/{id}"))))
                }
                Err(msg) => {
                    let categories = state.store.categories();
                    let form_html = build_edit_form(
                        &state.csrf,
                        state.matcher.collection(),
                        &categories,
                        &post,
                        &state.site.base_path,
                        state.site.max_image_bytes,
                    )?;
                    Ok(html_response(
                        400,
                        edit_post_page(
                            &ui_for(state, request),
                            state.matcher.collection(),
                            id,
                            &form_html,
                            Some(msg),
                        ),
                    ))
                }
            }
        }
        _ => Ok(redirect(&path(
            state.matcher.collection(),
            "admin_post_edit_get",
            &[("id", &id.to_string())],
        )?)),
    }
}

pub fn handle_post_delete(state: &AppState, request: &Request) -> Result<Response, HttpError> {
    if !is_admin(request, &state.admin_token, &state.site.admin_cookie_name()) {
        let login = build_login_form(&state.csrf, state.matcher.collection())?;
        return Ok(html_response(
            401,
            admin_login_page(
                &ui_for(state, request),
                state.matcher.collection(),
                &login,
                Some("Sign in first."),
            ),
        ));
    }
    let id = route_post_id(request)?;
    let mut form = Form::builder(format!("delete-{id}")).build();
    if form.handle_request(request, &state.csrf).is_err() {
        return Ok(redirect(&state.site.url("/")));
    }
    let _ = state.store.delete_post(id);
    index_delete(state, id);
    Ok(redirect(&state.site.url("/")))
}
