//! HTML page builders (user plain text via escape; post bodies via ammonia).

use std::fmt::Write as _;

use serenade_http::RouteCollection;
use serenade_view::{asset, escape_attr, escape_html, partial, path};

use crate::analytics::{HEAD_SCRIPT, banner_html};
use crate::embed::{article_html, embed_html};
use crate::emoji::picker_html;
use crate::i18n::Ui;
use crate::preview::LinkPreview;
use crate::state::{SiteConfig, prefixed_url};
use crate::store::{Comment, CommentBatch, FeedBatch, Post};

const BOOTSTRAP_CSS: &str =
    "https://cdn.jsdelivr.net/npm/bootstrap@5.3.3/dist/css/bootstrap.min.css";
const BOOTSTRAP_JS: &str =
    "https://cdn.jsdelivr.net/npm/bootstrap@5.3.3/dist/js/bootstrap.bundle.min.js";
const QUILL_CSS: &str = "https://cdn.jsdelivr.net/npm/quill@2.0.3/dist/quill.snow.css";
const QUILL_JS: &str = "https://cdn.jsdelivr.net/npm/quill@2.0.3/dist/quill.js";

/// Full HTML document with Bootstrap, Quill, and Clitorine.
#[cfg(test)]
#[must_use]
pub fn document(title: &str, body: &str, composer_open: bool, lang: &str, host: &str) -> String {
    render_document(title, body, composer_open, lang, true, host, "")
}

/// Public HTML document configured with site base path and analytics toggle.
#[must_use]
pub fn document_for_site(
    title: &str,
    body: &str,
    composer_open: bool,
    lang: &str,
    host: &str,
    site: &SiteConfig,
) -> String {
    render_document(
        title,
        body,
        composer_open,
        lang,
        site.analytics_enabled,
        host,
        &site.base_path,
    )
}

/// Admin HTML document without analytics or the consent banner.
#[cfg(test)]
#[must_use]
pub fn admin_document(title: &str, body: &str, composer_open: bool, lang: &str) -> String {
    render_document(title, body, composer_open, lang, false, "", "")
}

/// Admin HTML document with optional base path.
#[must_use]
pub fn admin_document_with_base(
    title: &str,
    body: &str,
    composer_open: bool,
    lang: &str,
    base_path: &str,
) -> String {
    render_document(title, body, composer_open, lang, false, "", base_path)
}

fn render_document(
    title: &str,
    body: &str,
    composer_open: bool,
    lang: &str,
    analytics: bool,
    host: &str,
    base_path: &str,
) -> String {
    let open_flag = if composer_open { "1" } else { "0" };
    let css = prefixed_url(
        base_path,
        &asset("myfeed.css?v=14").unwrap_or_else(|_| "/assets/myfeed.css?v=14".into()),
    );
    let js = prefixed_url(
        base_path,
        &asset("myfeed.js?v=11").unwrap_or_else(|_| "/assets/myfeed.js?v=11".into()),
    );
    let favicon = prefixed_url(base_path, "/favicon.ico");
    let analytics_head = if analytics { HEAD_SCRIPT } else { "" };
    let analytics_banner = if analytics { banner_html(host) } else { "" };
    format!(
        r#"<!DOCTYPE html>
<html lang="{lang}" data-base-path="{base_path}">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<link rel="icon" type="image/x-icon" href="{favicon}" />
<title>{title}</title>
<link rel="stylesheet" href="{BOOTSTRAP_CSS}" />
<link rel="stylesheet" href="{QUILL_CSS}" />
<link rel="stylesheet" href="{css}" />
{analytics_head}
</head>
<body class="myfeed" data-composer-open="{open_flag}" data-base-path="{base_path}">
{body}
{analytics_banner}
<script src="{BOOTSTRAP_JS}"></script>
<script src="{QUILL_JS}"></script>
<script src="{js}"></script>
</body>
</html>"#,
        lang = escape_attr(lang),
        favicon = escape_attr(&favicon),
        title = escape_html(title),
        css = escape_attr(&css),
        js = escape_attr(&js),
        base_path = escape_attr(base_path),
    )
}

fn locale_switcher(ui: &Ui<'_>, routes: &RouteCollection) -> String {
    partial(|| {
        let active = ui.locale().language();
        let mut buttons = String::new();
        for (code, key) in [
            ("en", "lang_en"),
            ("fr", "lang_fr"),
            ("nl", "lang_nl"),
            ("ru", "lang_ru"),
            ("uk", "lang_uk"),
        ] {
            let class = if active == code {
                "btn btn-sm btn-primary"
            } else {
                "btn btn-sm btn-outline-secondary"
            };
            let href = path(routes, "locale_set", &[("code", code)])
                .unwrap_or_else(|_| format!("/locale/{code}"));
            let _ = write!(
                buttons,
                r#"<a class="{class}" href="{href}">{label}</a>"#,
                href = escape_attr(&href),
                label = escape_html(&ui.t(key)),
            );
        }
        format!(r#"<span class="btn-group" role="group" aria-label="Language">{buttons}</span>"#)
    })
}

fn public_admin_link(ui: &Ui<'_>, href: &str, show: bool) -> String {
    if !show {
        return String::new();
    }
    format!(
        r#"<a class="admin-link btn btn-outline-primary btn-sm" href="{}">{}</a>"#,
        escape_attr(href),
        escape_html(&ui.t("nav_admin")),
    )
}

fn public_brand_html(site: &SiteConfig, feed_href: &str) -> String {
    if let Some(split) = &site.brand_split {
        let link = |href: &str, label: &str, part: &str| {
            format!(
                r#"<a class="myfeed-brand-link myfeed-brand-{part} text-decoration-none text-reset" href="{href}">{label}</a>"#,
                href = escape_attr(href),
                label = escape_html(label),
            )
        };
        return format!(
            r#"{} <span class="myfeed-brand-separator" aria-hidden="true">&middot;</span> {}"#,
            link(&split.primary_url, &split.primary, "primary"),
            link(feed_href, &split.secondary, "secondary"),
        );
    }
    let brand = escape_html(&site.brand);
    let href = site.home_url.as_deref().unwrap_or(feed_href);
    format!(
        r#"<a class="myfeed-brand-link text-decoration-none text-reset" href="{href}">{brand}</a>"#,
        href = escape_attr(href)
    )
}

fn public_tagline(ui: &Ui<'_>, site: &SiteConfig) -> String {
    if let Some(custom) = &site.tagline {
        return escape_html(custom);
    }
    escape_html(&ui.t("tagline"))
        .replace("Serenade", r#"<a href="https://serenade.rs/">Serenade</a>"#)
}

fn extra_nav_links(site: &SiteConfig) -> String {
    let mut out = String::new();
    for link in &site.nav_links {
        let _ = write!(
            out,
            r#"<a class="link-secondary myfeed-extra-link" href="{href}">{label}</a>"#,
            href = escape_attr(&link.url),
            label = escape_html(&link.label),
        );
    }
    out
}

/// Inputs for the public feed page.
pub struct FeedView<'a> {
    /// Page metadata rendered into `<head>`.
    pub head: &'a PageHead<'a>,
    /// Translated chrome.
    pub ui: &'a Ui<'a>,
    /// Bounded, already-rendered feed window.
    pub feed_html: &'a str,
    /// Composer HTML.
    pub post_form_html: &'a str,
    pub admin: bool,
    /// Optional flash message and whether it is an error.
    pub flash: Option<(&'a str, bool)>,
    /// Open the composer collapse.
    pub composer_open: bool,
    /// Named routes for `path()` helpers.
    pub routes: &'a RouteCollection,
    pub footer_html: Option<&'a str>,
    pub show_admin_link: bool,
    /// Request `Host` used to pick the analytics profile.
    pub host: &'a str,
    /// Site branding, base path, nav links, and posting policy.
    pub site: &'a SiteConfig,
}

fn composer_help(ui: &Ui<'_>, admin: bool) -> String {
    escape_html(&ui.t(if admin {
        "composer_help"
    } else {
        "composer_help_pending"
    }))
}

fn composer_section(view: &FeedView<'_>) -> String {
    let ui = view.ui;
    if view.post_form_html.is_empty() {
        String::new()
    } else {
        format!(
            r#"<section class="card post-card mb-4">
      <div class="card-body p-4">
        <h2 class="h5 mb-2">{composer_title}</h2>
        <p class="text-secondary small mb-3">{composer_help}</p>
        <label class="visually-hidden" for="composer-trigger">{composer_trigger}</label>
        <input id="composer-trigger" type="text" class="form-control form-control-lg composer-trigger mb-2" placeholder="{composer_placeholder}" readonly autocomplete="off" />
        <div class="collapse" id="composer-panel">
          {post_form_html}
        </div>
      </div>
    </section>"#,
            composer_title = escape_html(&ui.t("composer_title")),
            composer_help = composer_help(ui, view.admin),
            composer_trigger = escape_html(&ui.t("composer_trigger")),
            composer_placeholder = escape_attr(&ui.t("composer_placeholder")),
            post_form_html = view.post_form_html,
        )
    }
}

/// Public feed page.
#[must_use]
pub fn feed_page(view: &FeedView<'_>) -> String {
    let ui = view.ui;
    let site = view.site;
    let flash_html = flash_banner(view.flash);
    let feed_href = path(view.routes, "feed", &[]).unwrap_or_else(|_| site.url("/"));
    let search_href = path(view.routes, "search", &[]).unwrap_or_else(|_| site.url("/search"));
    let admin_href = path(view.routes, "admin", &[]).unwrap_or_else(|_| site.url("/admin"));
    let composer_section = composer_section(view);
    let body = format!(
        r#"
<div class="myfeed-shell">
  <header class="myfeed-public-header d-flex flex-wrap align-items-start gap-3 mb-4 pb-3 border-bottom">
    <div class="me-auto">
      <h1 class="myfeed-brand">{brand_html}</h1>
      <p class="myfeed-tag">{tagline}</p>
    </div>
    <nav class="myfeed-nav d-flex flex-wrap align-items-center gap-3 pt-2">
      {extra_nav}
      {langs}
      <a class="link-secondary" href="{search_href}">{nav_search}</a>
      {admin_link}
    </nav>
  </header>
  <main>
    {flash_html}
    {composer_section}
    <div id="feed-controller" data-loading="{loading}" data-error="{load_error}"
      data-blocked="{blocked}" data-missing="{missing}">
      <a href="{feed_href}" id="feed-new-posts" class="btn btn-primary mb-3" hidden>{new_posts}</a>
      <p id="feed-status" role="status" aria-live="polite"></p>
      {feed_html}
    </div>
  </main>
  {footer}
</div>
{delete_modal}
{image_modal}
"#,
        brand_html = public_brand_html(site, &feed_href),
        tagline = public_tagline(ui, site),
        extra_nav = extra_nav_links(site),
        langs = locale_switcher(ui, view.routes),
        feed_href = escape_attr(&feed_href),
        search_href = escape_attr(&search_href),
        admin_link = public_admin_link(ui, &admin_href, view.show_admin_link),
        nav_search = escape_html(&ui.t("nav_search")),
        footer = public_footer_html(ui, view.footer_html),
        delete_modal = if view.admin {
            delete_post_modal(ui)
        } else {
            String::new()
        },
        feed_html = view.feed_html,
        loading = escape_attr(&ui.t("feed_loading")),
        load_error = escape_attr(&ui.t("feed_error")),
        blocked = escape_attr(&ui.t("feed_blocked")),
        missing = escape_attr(&ui.t("feed_missing")),
        new_posts = escape_html(&ui.t("feed_new_posts")),
        image_modal = image_modal(ui),
    );
    let document = document_for_site(
        &view.head.title,
        &body,
        view.composer_open,
        ui.locale().language(),
        view.host,
        site,
    );
    with_page_head(&document, view.head)
}

fn flash_banner(flash: Option<(&str, bool)>) -> String {
    flash.map_or(String::new(), |(msg, is_err)| {
        let class = if is_err {
            "alert alert-danger"
        } else {
            "alert alert-success"
        };
        format!(
            r#"<div class="{class}" role="alert">{msg}</div>"#,
            msg = escape_html(msg)
        )
    })
}

/// One escaped search hit row (href + snippet already prepared by the caller).
pub struct SearchHitView<'a> {
    /// Anchor to the post on the feed.
    pub href: &'a str,
    /// Plain-text snippet.
    pub snippet: &'a str,
    /// Category label.
    pub category: &'a str,
}

/// Public search page (`GET /search?q=`).
#[must_use]
pub fn search_page(
    ui: &Ui<'_>,
    routes: &RouteCollection,
    query: &str,
    hits: &[SearchHitView<'_>],
    show_admin_link: bool,
    site: &SiteConfig,
    chrome: &PublicChrome<'_>,
) -> String {
    let feed_href = path(routes, "feed", &[]).unwrap_or_else(|_| site.url("/"));
    let search_href = path(routes, "search", &[]).unwrap_or_else(|_| site.url("/search"));
    let admin_href = path(routes, "admin", &[]).unwrap_or_else(|_| site.url("/admin"));
    let results_html = if query.trim().is_empty() {
        format!(
            r#"<p class="text-secondary mb-0">{msg}</p>"#,
            msg = escape_html(&ui.t("search_empty_query")),
        )
    } else if hits.is_empty() {
        format!(
            r#"<p class="text-secondary mb-0">{msg}</p>"#,
            msg = escape_html(&ui.t("search_no_results")),
        )
    } else {
        let mut rows = String::new();
        let count = i64::try_from(hits.len()).unwrap_or(i64::MAX);
        let _ = write!(
            rows,
            r#"<p class="text-secondary small mb-3">{summary}</p><ul class="list-unstyled d-flex flex-column gap-3">"#,
            summary = escape_html(&ui.tn("search_results", count)),
        );
        for hit in hits {
            let _ = write!(
                rows,
                r#"<li class="card post-card"><div class="card-body p-3">
  <a class="stretched-link text-decoration-none" href="{href}"><span class="fw-semibold">{snippet}</span></a>
  <div class="text-secondary small mt-1">{category}</div>
</div></li>"#,
                href = escape_attr(hit.href),
                snippet = escape_html(hit.snippet),
                category = escape_html(hit.category),
            );
        }
        rows.push_str("</ul>");
        rows
    };
    let body = format!(
        r#"
<div class="myfeed-shell">
  <header class="myfeed-public-header d-flex flex-wrap align-items-start gap-3 mb-4 pb-3 border-bottom">
    <div class="me-auto">
      <h1 class="myfeed-brand">{brand_html}</h1>
      <p class="myfeed-tag">{tagline}</p>
    </div>
    <nav class="myfeed-nav d-flex flex-wrap align-items-center gap-3 pt-2">
      {extra_nav}
      {langs}
      <a class="link-secondary" href="{feed_href}">{nav_feed}</a>
      {admin_link}
    </nav>
  </header>
  <main>
    <section class="card post-card mb-4">
      <div class="card-body p-4">
        <h2 class="h5 mb-2">{search_title}</h2>
        <p class="text-secondary small mb-3">{search_help}</p>
        <form class="row g-2 align-items-end" method="get" action="{search_action}">
          <div class="col-sm">
            <label class="form-label" for="search-q">{search_title}</label>
            <input id="search-q" class="form-control form-control-lg" type="search" name="q" value="{query}" placeholder="{search_placeholder}" autocomplete="off" />
          </div>
          <div class="col-sm-auto">
            <button class="btn btn-primary btn-lg w-100" type="submit">{search_submit}</button>
          </div>
        </form>
      </div>
    </section>
    <section aria-live="polite">
      {results_html}
    </section>
  </main>
  {footer}
</div>
"#,
        footer = public_footer_html(ui, chrome.footer_html),
        brand_html = public_brand_html(site, &feed_href),
        tagline = public_tagline(ui, site),
        extra_nav = extra_nav_links(site),
        langs = locale_switcher(ui, routes),
        feed_href = escape_attr(&feed_href),
        admin_link = public_admin_link(ui, &admin_href, show_admin_link),
        nav_feed = escape_html(&ui.t("nav_feed")),
        search_title = escape_html(&ui.t("search_title")),
        search_help = escape_html(&ui.t("search_help")),
        search_action = escape_attr(&search_href),
        query = escape_attr(query),
        search_placeholder = escape_attr(&ui.t("search_placeholder")),
        search_submit = escape_html(&ui.t("search_submit")),
    );
    let document = document_for_site(
        &chrome.head.title,
        &body,
        false,
        ui.locale().language(),
        chrome.host,
        site,
    );
    with_page_head(&document, chrome.head)
}

pub fn feed_window(ui: &Ui<'_>, batch: &FeedBatch, cards: &str, base_path: &str) -> String {
    let newest = batch.posts.first().map_or(0, |post| post.id);
    let oldest = batch.posts.last().map_or(0, |post| post.id);
    let feed_root = prefixed_url(base_path, "/");
    let link = |direction: &str, id: u64, available: bool, label: &str| {
        format!(
            r#"<a data-feed-load="{direction}" class="btn btn-outline-primary my-3"
            href="{feed_root}?{param}={id}&amp;ceiling={ceiling}" {hidden}>{label}</a>"#,
            param = if direction == "older" {
                "before"
            } else {
                "after"
            },
            ceiling = batch.ceiling,
            hidden = if available { "" } else { "hidden" },
            label = escape_html(&ui.t(label)),
        )
    };
    format!(
        r#"<section id="feed-window" data-ceiling="{ceiling}" data-newest="{newest}"
        data-oldest="{oldest}" data-has-older="{has_older}" data-has-newer="{has_newer}">
        <div data-feed-spacer="top" aria-hidden="true"></div>
        {newer}
        <section id="wall" class="d-flex flex-column gap-4">{cards}{empty}</section>
        {older}
        <div data-feed-spacer="bottom" aria-hidden="true"></div>
        <p data-feed-end {end_hidden} class="text-secondary">{end}</p>
        </section>"#,
        ceiling = batch.ceiling,
        has_older = batch.has_older,
        has_newer = batch.has_newer,
        newer = link("newer", newest, batch.has_newer, "feed_newer"),
        older = link("older", oldest, batch.has_older, "feed_more"),
        empty = if batch.posts.is_empty() {
            escape_html(&ui.t("empty_wall"))
        } else {
            String::new()
        },
        end_hidden = if batch.has_older { "hidden" } else { "" },
        end = escape_html(&ui.t("feed_end")),
    )
}

fn delete_post_modal(ui: &Ui<'_>) -> String {
    format!(
        r#"<div class="modal fade" id="delete-post-modal" tabindex="-1" aria-labelledby="delete-post-modal-label" aria-hidden="true">
  <div class="modal-dialog modal-dialog-centered modal-sm">
    <div class="modal-content">
      <div class="modal-header">
        <h2 class="modal-title fs-6" id="delete-post-modal-label">{title}</h2>
        <button type="button" class="btn-close" data-bs-dismiss="modal" aria-label="{close}"></button>
      </div>
      <div class="modal-body small text-secondary">
        {body}
      </div>
      <div class="modal-footer">
        <button type="button" class="btn btn-outline-secondary btn-sm" data-bs-dismiss="modal">{cancel}</button>
        <form id="delete-post-confirm-form" method="POST" action="">
          <span id="delete-post-csrf"></span>
          <button type="submit" class="btn btn-danger btn-sm">{delete}</button>
        </form>
      </div>
    </div>
  </div>
</div>"#,
        title = escape_html(&ui.t("delete_title")),
        close = escape_attr(&ui.t("close")),
        body = escape_html(&ui.t("delete_body")),
        cancel = escape_html(&ui.t("cancel")),
        delete = escape_html(&ui.t("delete")),
    )
}

fn about_modal(ui: &Ui<'_>) -> String {
    format!(
        r#"<div class="modal fade" id="about-myfeed" tabindex="-1" aria-labelledby="about-myfeed-label" aria-hidden="true">
  <div class="modal-dialog modal-dialog-centered">
    <div class="modal-content">
      <div class="modal-header">
        <h2 class="modal-title fs-5" id="about-myfeed-label">{title}</h2>
        <button type="button" class="btn-close" data-bs-dismiss="modal" aria-label="{close}"></button>
      </div>
      <div class="modal-body">
        <p>{body}</p>
        <p class="mb-0">{thanks}</p>
      </div>
      <div class="modal-footer">
        <button type="button" class="btn btn-primary" data-bs-dismiss="modal">{close_btn}</button>
      </div>
    </div>
  </div>
</div>"#,
        title = escape_html(&ui.t("about_title")),
        close = escape_attr(&ui.t("close")),
        body = escape_html(&ui.t("about_body")),
        thanks = escape_html(&ui.t("about_thanks")),
        close_btn = escape_html(&ui.t("close")),
    )
}

fn image_modal(ui: &Ui<'_>) -> String {
    format!(
        r#"<div class="modal fade" id="image-modal" tabindex="-1" aria-label="{title}" aria-hidden="true">
  <div class="modal-dialog modal-dialog-centered image-modal-dialog">
    <div class="modal-content image-modal-content">
      <div class="modal-header border-0 py-2">
        <button type="button" class="btn-close ms-auto" data-bs-dismiss="modal" aria-label="{close}"></button>
      </div>
      <div class="modal-body image-modal-body"><img alt="" /></div>
    </div>
  </div>
</div>"#,
        title = escape_attr(&ui.t("image_view")),
        close = escape_attr(&ui.t("close")),
    )
}

/// Rendered forms and moderation actions shown inside a post card.
pub struct PostCardForms<'a> {
    pub comment_form: &'a str,
    pub like_form: &'a str,
    pub admin_actions: &'a str,
}

pub fn post_card(
    ui: &Ui<'_>,
    post: &Post,
    comments: &CommentBatch,
    forms: &PostCardForms<'_>,
    preview: Option<&LinkPreview>,
    base_path: &str,
) -> String {
    let PostCardForms {
        comment_form,
        like_form,
        admin_actions,
    } = *forms;
    let embed = post
        .embed_url
        .as_deref()
        .and_then(|url| embed_html(url).or_else(|| article_html(url, preview, base_path)))
        .unwrap_or_default();
    let img_url = prefixed_url(base_path, &format!("/posts/{}/image", post.id));
    let post_url = prefixed_url(base_path, &format!("/posts/{}", post.id));
    let image = if post.has_image {
        format!(
            r#"<div class="feed-image embed-media my-2"><a href="{img_url}" data-image-preview aria-label="{label}"><img class="img-fluid rounded" src="{img_url}" alt="posted image" loading="lazy" decoding="async" /></a></div>"#,
            img_url = escape_attr(&img_url),
            label = escape_attr(&ui.t("image_view")),
        )
    } else {
        String::new()
    };
    let comments_html = comment_window(ui, post.id, comments, base_path);
    let when = if post.created_at.is_empty() {
        String::new()
    } else {
        format!(" · {}", escape_html(&post.created_at))
    };
    format!(
        r#"
<article class="card post-card" id="post-{id}">
  <div class="card-body p-4">
    <div class="d-flex justify-content-between align-items-start gap-2 mb-2">
      <p class="text-secondary small mb-0"><a href="{post_url}">Post #{id}</a> · {category}{when}</p>
      <div class="d-flex flex-wrap align-items-center gap-2">
        <span class="badge text-bg-light border" data-like-count>{likes}</span>
        {like_form}
        {admin_actions}
      </div>
    </div>
    <div class="post-body mb-2">{body}</div>
    {image}
    {embed}
    <div class="border-top pt-3 mt-3">
      <h3 class="h6">{comments_title}</h3>
      <div data-comment-status role="status" aria-live="polite"></div>
      {comments_html}
      {comment_form}
    </div>
  </div>
</article>
"#,
        id = post.id,
        category = escape_html(&post.category),
        likes = escape_html(&ui.tn("likes", i64::try_from(post.likes).unwrap_or(0))),
        comments_title = escape_html(&ui.t("comments")),
        body = post.body,
    )
}

pub fn comment_window(ui: &Ui<'_>, post_id: u64, batch: &CommentBatch, base_path: &str) -> String {
    let mut html = String::from("<div data-comment-window>");
    for comment in &batch.comments {
        let _ = write!(
            html,
            r#"<p class="mb-2 small" data-comment-id="{id}">{body}</p>"#,
            id = comment.id,
            body = escape_html(&comment.body),
        );
    }
    if batch.comments.is_empty() {
        let _ = write!(
            html,
            r#"<p class="text-secondary small">{}</p>"#,
            escape_html(&ui.t("no_comments"))
        );
    }
    for (parameter, available, id, label) in [
        (
            "before",
            batch.has_older,
            batch.comments.first().map_or(0, |c| c.id),
            "comments_previous",
        ),
        (
            "after",
            batch.has_newer,
            batch.comments.last().map_or(0, |c| c.id),
            "comments_more",
        ),
    ] {
        if available {
            let _ = write!(
                html,
                r#"<a data-comments-load href="{comments_url}?{parameter}={id}" class="btn btn-sm btn-outline-secondary me-2">{label}</a>"#,
                comments_url = escape_attr(&prefixed_url(
                    base_path,
                    &format!("/posts/{post_id}/comments")
                )),
                label = escape_html(&ui.t(label)),
            );
        }
    }
    html.push_str("</div>");
    html
}

pub fn single_post_page(
    ui: &Ui<'_>,
    card: &str,
    admin: bool,
    host: &str,
    site: &SiteConfig,
    footer_html: Option<&str>,
    head: &PageHead<'_>,
) -> String {
    let feed_href = site.url("/");
    let body = format!(
        r#"<main class="myfeed-shell" data-feed-labels data-loading="{loading}" data-error="{error}">
        <nav class="mb-3"><a href="{feed_href}">{feed}</a></nav>
        {card}{footer}</main>{modal}{image_modal}"#,
        feed_href = escape_attr(&feed_href),
        feed = escape_html(&ui.t("nav_feed")),
        loading = escape_attr(&ui.t("feed_loading")),
        error = escape_attr(&ui.t("feed_error")),
        modal = if admin {
            delete_post_modal(ui)
        } else {
            String::new()
        },
        image_modal = image_modal(ui),
        footer = public_footer_html(ui, footer_html),
    );
    let document = document_for_site(
        &head.title,
        &body,
        false,
        ui.locale().language(),
        host,
        site,
    );
    with_page_head(&document, head)
}

pub struct PendingComments<'a> {
    pub comments: &'a [Comment],
    pub forms: &'a [(u64, String, String)],
}

/// Admin page with logout, comment queue, and category manager.
#[must_use]
pub fn admin_page_with_logout(
    ui: &Ui<'_>,
    routes: &RouteCollection,
    pending: &PendingComments<'_>,
    pending_posts_html: &str,
    logout_form: &str,
    categories_html: &str,
    notice: Option<&str>,
) -> String {
    let notice_html = notice.map_or(String::new(), |notice| {
        format!(
            r#"<div class="alert alert-success" role="alert">{notice}</div>"#,
            notice = escape_html(notice)
        )
    });
    let mut rows = String::new();
    if pending.comments.is_empty() {
        let _ = write!(
            rows,
            r#"<p class="text-secondary mb-0">{msg}</p>"#,
            msg = escape_html(&ui.t("queue_empty"))
        );
    }
    for comment in pending.comments {
        let (approve, reject) = pending
            .forms
            .iter()
            .find(|(id, _, _)| *id == comment.id)
            .map_or(("", ""), |(_, approve, reject)| {
                (approve.as_str(), reject.as_str())
            });
        let _ = write!(
            rows,
            r#"
<div class="card post-card mb-3">
  <div class="card-body">
    <p class="text-secondary small">Comment #{id} on post #{post}</p>
    <p>{body}</p>
    <div class="d-flex gap-2">{approve}{reject}</div>
  </div>
</div>
"#,
            id = comment.id,
            post = comment.post_id,
            body = escape_html(&comment.body),
        );
    }
    let feed_href = path(routes, "feed", &[]).unwrap_or_else(|_| "/".into());
    let admin_href = path(routes, "admin", &[]).unwrap_or_else(|_| "/admin".into());
    let body = format!(
        r#"
<div class="myfeed-shell">
  <header class="d-flex flex-wrap align-items-start gap-3 mb-4 pb-3 border-bottom">
    <div class="me-auto">
      <h1 class="myfeed-brand">{admin_title}</h1>
      <p class="myfeed-tag">{admin_tag}</p>
    </div>
    <nav class="myfeed-nav d-flex align-items-center gap-3 pt-2">
      {langs}
      <a class="link-secondary" href="{feed_href}">{nav_feed}</a>
      <a class="admin-link btn btn-primary btn-sm" href="{admin_href}">{nav_admin}</a>
      {logout_form}
    </nav>
  </header>
  <main class="row g-4">
    <div class="col-lg-7">
      <h2 class="h5 mb-3">{pending_posts_title}</h2>
      {pending_posts_html}
      <h2 class="h5 mb-3">{pending_title}</h2>
      {notice_html}
      {rows}
    </div>
    <div class="col-lg-5">
      <h2 class="h5 mb-3">{categories_title}</h2>
      {categories_html}
    </div>
  </main>
</div>
"#,
        admin_title = escape_html(&ui.t("admin_title")),
        admin_tag = escape_html(&ui.t("admin_tag")),
        langs = locale_switcher(ui, routes),
        feed_href = escape_attr(&feed_href),
        admin_href = escape_attr(&admin_href),
        nav_feed = escape_html(&ui.t("nav_feed")),
        nav_admin = escape_html(&ui.t("nav_admin")),
        pending_title = escape_html(&ui.t("pending_title")),
        pending_posts_title = escape_html(&ui.t("pending_posts_title")),
        categories_title = escape_html(&ui.t("categories_title")),
    );
    admin_document_with_base(
        &ui.t("admin_title"),
        &body,
        false,
        ui.locale().language(),
        feed_href.trim_end_matches('/'),
    )
}

pub fn pending_posts_panel(
    ui: &Ui<'_>,
    posts: &[Post],
    forms: &[(u64, String, String, Option<String>)],
) -> String {
    if posts.is_empty() {
        return format!(
            r#"<p class="text-secondary mb-3">{}</p>"#,
            escape_html(&ui.t("queue_empty"))
        );
    }
    let mut html = String::new();
    for post in posts {
        let (_, approve, reject, image) = forms
            .iter()
            .find(|(id, ..)| *id == post.id)
            .expect("pending post forms");
        let image_html = image.as_ref().map_or_else(String::new, |src| {
            format!(
                r#"<img class="img-fluid rounded my-2" src="{}" alt="{}" loading="lazy">"#,
                escape_attr(src),
                escape_attr(&ui.t("pending_post_image"))
            )
        });
        let link = post.embed_url.as_ref().map_or_else(String::new, |url| {
            format!(
                r#"<p><a href="{url}" target="_blank" rel="noopener noreferrer">{url}</a></p>"#,
                url = escape_attr(url)
            )
        });
        let _ = write!(
            html,
            r#"<div class="card post-card mb-3"><div class="card-body">
<p class="text-secondary small">{label} #{id} · {category}</p>
<div class="post-body">{body}</div>{image}{link}
<div class="d-flex gap-2">{approve}{reject}</div>
</div></div>"#,
            label = escape_html(&ui.t("pending_post_label")),
            id = post.id,
            category = escape_html(&post.category),
            body = post.body,
            image = image_html,
        );
    }
    html
}

/// Login form when admin cookie is missing.
#[must_use]
pub fn admin_login_page(
    ui: &Ui<'_>,
    routes: &RouteCollection,
    login_form: &str,
    err: Option<&str>,
) -> String {
    let err_html = err.map_or(String::new(), |msg| {
        format!(
            r#"<div class="alert alert-danger" role="alert">{msg}</div>"#,
            msg = escape_html(msg)
        )
    });
    let feed_href = path(routes, "feed", &[]).unwrap_or_else(|_| "/".into());
    let body = format!(
        r#"
<div class="myfeed-shell">
  <header class="d-flex flex-wrap align-items-start gap-3 mb-4 pb-3 border-bottom">
    <div class="me-auto">
      <h1 class="myfeed-brand">{admin_title}</h1>
      <p class="myfeed-tag">{admin_login_tag}</p>
    </div>
    <nav class="myfeed-nav d-flex align-items-center gap-3 pt-2">
      {langs}
      <a class="link-secondary" href="{feed_href}">{nav_feed}</a>
    </nav>
  </header>
  <main class="card post-card">
    <div class="card-body p-4">
      {err_html}
      <p class="text-secondary small">{admin_login_help}</p>
      {login_form}
    </div>
  </main>
</div>
"#,
        admin_title = escape_html(&ui.t("admin_title")),
        admin_login_tag = escape_html(&ui.t("admin_login_tag")),
        langs = locale_switcher(ui, routes),
        feed_href = escape_attr(&feed_href),
        nav_feed = escape_html(&ui.t("nav_feed")),
        admin_login_help = escape_html(&ui.t("admin_login_help")),
    );
    admin_document_with_base(
        &ui.t("admin_title"),
        &body,
        false,
        ui.locale().language(),
        feed_href.trim_end_matches('/'),
    )
}

/// Edit an existing post (admin).
#[must_use]
pub fn edit_post_page(
    ui: &Ui<'_>,
    routes: &RouteCollection,
    post_id: u64,
    form_html: &str,
    err: Option<&str>,
) -> String {
    let err_html = err.map_or(String::new(), |msg| {
        format!(
            r#"<div class="alert alert-danger" role="alert">{msg}</div>"#,
            msg = escape_html(msg)
        )
    });
    let feed_href = path(routes, "feed", &[]).unwrap_or_else(|_| "/".into());
    let admin_href = path(routes, "admin", &[]).unwrap_or_else(|_| "/admin".into());
    let body = format!(
        r#"
<div class="myfeed-shell">
  <header class="d-flex flex-wrap align-items-start gap-3 mb-4 pb-3 border-bottom">
    <div class="me-auto">
      <h1 class="myfeed-brand">Edit post #{post_id}</h1>
      <p class="myfeed-tag">Update body, media, or category</p>
    </div>
    <nav class="myfeed-nav d-flex align-items-center gap-3 pt-2">
      <a class="link-secondary" href="{feed_href}">Feed</a>
      <a class="admin-link btn btn-outline-primary btn-sm" href="{admin_href}">Admin</a>
    </nav>
  </header>
  <main class="card post-card">
    <div class="card-body p-4">
      {err_html}
      {form_html}
    </div>
  </main>
</div>
"#
    );
    admin_document_with_base(
        &format!("Edit post #{post_id}"),
        &body,
        false,
        ui.locale().language(),
        feed_href.trim_end_matches('/'),
    )
}

/// HTML response helper.
#[must_use]
pub fn html_response(status: u16, body: String) -> serenade_http::Response {
    serenade_http::Response::new(status)
        .with_header("content-type", "text/html; charset=utf-8")
        .with_body(body.into_bytes())
}

/// Static asset response.
#[must_use]
pub fn asset_response(content_type: &str, bytes: &'static [u8]) -> serenade_http::Response {
    serenade_http::Response::new(200)
        .with_header("content-type", content_type)
        .with_header("cache-control", "no-store")
        .with_body(bytes.to_vec())
}

/// Redirect helper (paths are app-controlled).
#[must_use]
pub fn redirect(location: &str) -> serenade_http::Response {
    serenade_http::Response::new(303)
        .with_header("location", location)
        .with_header("content-type", "text/plain; charset=utf-8")
        .with_body(b"redirect".to_vec())
}

/// Redirect with Set-Cookie.
#[must_use]
pub fn redirect_with_cookie(location: &str, cookie: &str) -> serenade_http::Response {
    redirect(location).with_header("set-cookie", cookie)
}

/// Expose picker for the post form builder.
#[must_use]
pub fn emoji_picker() -> String {
    picker_html()
}

/// Shared public footer: the configured trusted HTML, or the default About footer.
fn public_footer_html(ui: &Ui<'_>, footer_html: Option<&str>) -> String {
    let footer = footer_html.map_or_else(
        || {
            format!(
                r##"<a href="#about-myfeed" class="text-secondary" data-bs-toggle="modal" data-bs-target="#about-myfeed">{}</a>
<span class="mx-1">·</span>
{}
<span class="mx-1">·</span>
{}"##,
                escape_html(&ui.t("footer_about")),
                escape_html(&ui.t("footer_stack")),
                escape_html(&ui.t("footer_scroll")),
            )
        },
        str::to_owned,
    );
    let about = if footer_html.is_some() {
        String::new()
    } else {
        about_modal(ui)
    };
    format!(
        r#"<footer class="border-top pt-3 mt-4">
    <p class="mb-0 text-center text-secondary small">
      {footer}
    </p>
  </footer>
  {about}""#
    )
}

/// Shared chrome of public pages other than the feed.
pub struct PublicChrome<'a> {
    /// Configured trusted footer HTML, or `None` for the default footer.
    pub footer_html: Option<&'a str>,
    /// Page metadata rendered into `<head>`.
    pub head: &'a PageHead<'a>,
    /// Request `Host` used to pick the analytics profile.
    pub host: &'a str,
}

/// Per-page metadata rendered into `<head>` of a public page.
#[derive(Debug, Default)]
pub struct PageHead<'a> {
    /// Document title (plain text; escaped when rendered).
    pub title: String,
    /// Meta description.
    pub description: String,
    /// Absolute canonical URL, when the public origin is known.
    pub canonical: Option<String>,
    /// Open Graph type (`website` or `article`).
    pub og_type: &'a str,
    /// Absolute Open Graph image URL, when the page has one.
    pub og_image: Option<String>,
    /// Site name for `og:site_name`.
    pub site_name: &'a str,
    /// Optional trusted HTML appended to `<head>` (theme `head.html` or config).
    pub extra_html: Option<&'a str>,
}

/// Plain-text excerpt of sanitized post HTML, collapsed and cut on a word boundary.
#[must_use]
pub fn text_excerpt(html: &str, max_chars: usize) -> String {
    let mut text = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => {
                in_tag = true;
                text.push(' ');
            }
            '>' if in_tag => in_tag = false,
            _ if !in_tag => text.push(ch),
            _ => {}
        }
    }
    let decoded = text
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let collapsed = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    let cut: String = collapsed.chars().take(max_chars).collect();
    let trimmed = cut
        .rsplit_once(' ')
        .map_or(cut.as_str(), |(head, _)| head)
        .trim_end_matches([',', ';', ':', '.', ' ']);
    format!("{trimmed}\u{2026}")
}

fn with_page_head(document: &str, head: &PageHead<'_>) -> String {
    let mut tags = String::new();
    let description = escape_attr(&head.description);
    if !head.description.is_empty() {
        let _ = write!(
            tags,
            "\n<meta name=\"description\" content=\"{description}\" />"
        );
    }
    if let Some(canonical) = &head.canonical {
        let _ = write!(
            tags,
            "\n<link rel=\"canonical\" href=\"{}\" />",
            escape_attr(canonical)
        );
    }
    let og_type = if head.og_type.is_empty() {
        "website"
    } else {
        head.og_type
    };
    let _ = write!(
        tags,
        "\n<meta property=\"og:type\" content=\"{}\" />\n<meta property=\"og:site_name\" content=\"{}\" />\n<meta property=\"og:title\" content=\"{}\" />",
        escape_attr(og_type),
        escape_attr(head.site_name),
        escape_attr(&head.title),
    );
    if !head.description.is_empty() {
        let _ = write!(
            tags,
            "\n<meta property=\"og:description\" content=\"{description}\" />"
        );
    }
    if let Some(canonical) = &head.canonical {
        let _ = write!(
            tags,
            "\n<meta property=\"og:url\" content=\"{}\" />",
            escape_attr(canonical)
        );
    }
    if let Some(image) = &head.og_image {
        let _ = write!(
            tags,
            "\n<meta property=\"og:image\" content=\"{}\" />",
            escape_attr(image)
        );
    }
    if let Some(extra) = head.extra_html {
        tags.push('\n');
        tags.push_str(extra);
    }
    document.replacen("</head>", &format!("{tags}\n</head>"), 1)
}

#[cfg(test)]
mod tests {
    use super::{admin_document, document};

    #[test]
    fn public_document_includes_ga4_consent_bootstrap() {
        let html = document("MyFeed", "<main></main>", false, "en", "myfeed.serenade.rs");
        for expected in [
            "G-LX5NNQER1V",
            "googletagmanager.com/gtag/js?id=",
            "analytics_storage: \"denied\"",
            "ad_storage: \"denied\"",
            "ad_user_data: \"denied\"",
            "ad_personalization: \"denied\"",
            "wait_for_update: 500",
            "itc_consent",
            "Domain=",
            "cookieRoot",
            "send_page_view: false",
            "host === \"serenade.rs\" || host.endsWith(\".serenade.rs\")",
            "host === \"interchouette.net\" || host.endsWith(\".interchouette.net\")",
            "page_view",
            "post_open",
            "feed_page",
            "myfeed:feed-page",
            "feed_search",
            "locale_switch",
            "url.origin === location.origin",
            "page_location",
            "page_referrer",
            "consent-banner__accept",
            "consent-banner__decline",
            "consent-banner__error",
            "consent-banner__cat",
            "/serenade-consent-cat.png",
            "pageConsent",
            "Max-Age=0",
            "pageshow",
            "ic.consent.v1",
            "mirrorStored",
            "hostname.endsWith(\".\" + cookieRoot)",
            "Analytics cookies show us how Serenade is cuddled. Want a bite?",
        ] {
            assert!(html.contains(expected), "missing {expected}");
        }
        assert!(!html.contains("GTM-"));
        assert!(!html.contains("how Serenade is used"));
        assert!(!html.contains("consent-banner--itc"));
    }

    #[test]
    fn public_document_uses_interchouette_profile_for_itc_host() {
        let html = document(
            "MyFeed",
            "<main></main>",
            false,
            "en",
            "myfeed.interchouette.net",
        );
        for expected in [
            "G-TGZKWJK2D3",
            "consent-banner--itc",
            "/Ferris-cookies.png",
            "Want a bite? Want a byte?",
            "Ferris baked analytics cookies.</p>\n    <p class=\"consent-banner__error\" hidden>",
            "interchouette.net",
            "ic.consent.v1",
        ] {
            assert!(html.contains(expected), "missing {expected}");
        }
        assert!(!html.contains("consent-banner__cat"));
        assert!(!html.contains("how Serenade is cuddled"));
    }

    #[test]
    fn admin_document_omits_analytics_and_banner() {
        let html = admin_document("Admin", "<main></main>", false, "en");
        assert!(!html.contains("G-LX5NNQER1V"));
        assert!(!html.contains("G-TGZKWJK2D3"));
        assert!(!html.contains("consent-banner"));
        assert!(!html.contains("itc_consent"));
    }
}
