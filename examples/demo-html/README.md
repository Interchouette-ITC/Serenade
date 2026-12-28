# demo-html (MyFeed)

Beginner Serenade demo: an **open public feed** you can self-host.

Server-rendered HTML + Bootstrap 5 + Quill + [`serenade-form`](../../crates/serenade-form) (CSRF + HTML escape) + Actix `listen`.

## Run

```bash
# preferred mode command:
make html
# or: make myfeed (legacy alias)
# direct package run:
cargo run -p serenade-demo-html
```

Open <http://127.0.0.1:8080/>.

Click a post image to view it at its original size in a modal. Images larger
than the viewport can be scrolled; the image link also works without JavaScript.

### Docker

From the repository root, build and run MyFeed with Compose:

```bash
make myfeed-up
# To build the image without starting the service:
make myfeed-image
```

Open <http://127.0.0.1:8080/>. The database is stored in the Compose-managed
`myfeed-data` volume and survives container restarts. Stop the service with `make myfeed-down`.
The container uses the app's documented development admin token and CSRF secret by default.
Set `MYFEED_ADMIN_TOKEN` and `MYFEED_CSRF_SECRET` in the environment before `make myfeed-up`
for any non-local deployment.

CI and local publishing use the same Make targets:
`make docker-build-dev` builds and tags `:dev` / `:latest` for Docker Hub and GHCR
(`make myfeed-image` is an alias).

The mode command defaults to `demo-html`. Named app arguments are for choosing among multiple
registered HTML apps; today there is only one. Use `make html-all` to run every registered HTML
app.

The demo stores posts in `.myfeed.sqlite` and inserts the "Hello World" and "Meet Serenade" starter posts when the database is
empty. Code changes rebuild normally, but changing the seed text will not update an existing
database. To preview the starter post in a fresh database without replacing your existing posts:

```bash
MYFEED_DB=/tmp/demo-html-preview.sqlite make html
```

To customize the appearance without changing the shared app, set
`MYFEED_THEME_CSS` to a readable CSS file. It is appended after the built-in
theme; changes are served on refresh without restarting the server. An invalid
path is reported at startup, and a file that becomes unreadable returns an
explicit error instead of silently using the default theme. If a `favicon.ico`
file exists alongside the configured stylesheet at startup, MyFeed serves it
instead of the default icon.

Theme assets placed alongside the stylesheet can be referenced as
`/assets/theme/filename.webp` or `/assets/theme/filename.js` (PNG, JPEG, WebP,
GIF and JavaScript are supported). These files are public; images are cached
with revalidation, while JavaScript is served without caching. Filenames use
letters, digits, hyphens or underscores before the extension. Symbolic links
are not served. Only use JavaScript from trusted sources.

If `header.webp` exists alongside the configured theme stylesheet at startup,
it is preloaded on full feed and search pages. Set `MYFEED_THEME_PRELOAD_IMAGE`
to a different theme image filename to override it. This requires
`MYFEED_THEME_CSS` and should match the image used by the theme.

### Optional performance profiling

Default builds (and CI) do **not** enable hotpath. For a local function-timing report:

```bash
cargo run -p serenade-demo-html --features hotpath
```

See [`docs-dev/PERF.md`](../../docs-dev/PERF.md) and [hotpath.rs](https://hotpath.rs/).

| Env                  | Default            | Role                                 |
| -------------------- | ------------------ | ------------------------------------ |
| `MYFEED_BIND`        | `127.0.0.1:8080`   | Listen address                       |
| `MYFEED_CSRF_SECRET` | (dev secret)       | HMAC CSRF key                        |
| `MYFEED_ADMIN_TOKEN` | `myfeed-dev-admin` | Admin sign-in token                  |
| `MYFEED_ADMIN_PATH`  | `admin`            | Admin URL segment; hides public admin links when changed |
| `MYFEED_DB`          | `.myfeed.sqlite`   | SQLite file (posts survive restarts) |
| `MYFEED_THEME_CSS`   | (unset)            | Optional CSS file appended to MyFeed |
| `MYFEED_THEME_PRELOAD_IMAGE` | `header.webp` if present | Override the theme image preloaded on public headers |
| `MYFEED_FOOTER_FILE` | (unset)            | Optional trusted HTML file for the footer of every public page (feed, search, single post) |
| `MYFEED_HEAD_FILE`   | `head.html` next to `MYFEED_THEME_CSS` if present | Optional trusted HTML appended to `<head>` on public pages |
| `MYFEED_PUBLIC_URL`  | (unset: request `Host`, scheme from `X-Forwarded-Proto`) | Absolute public origin used for canonical and Open Graph URLs, e.g. `https://feed.example` |
| `MYFEED_DESCRIPTION` | tagline            | Default meta description for pages without their own text |
| `MYFEED_BRAND_PRIMARY` | (unset)          | Optional first part of a two-link site title, e.g. `Example Owner` |
| `MYFEED_BRAND_PRIMARY_URL` | `MYFEED_HOME_URL` | Link of the first title part |
| `MYFEED_BRAND_SECONDARY` | (unset)        | Optional second part of a two-link site title, linking to the feed root, e.g. `Wall` |
| `MYFEED_MAX_IMAGE_BYTES` | `5242880` (5 MiB) | Maximum size of a newly uploaded image, from 1 byte to 20 MiB |
| `MYFEED_MAX_SERVED_IMAGE_BYTES` | `20971520` (20 MiB) | Largest stored image served by the image routes; larger stored images get HTTP 413 |

### Footer, head metadata and split title

The footer (`MYFEED_FOOTER_FILE`, or the default About footer) is rendered on
every public page: the feed, the search page and single post pages. Admin pages
are unchanged.

Public pages get default `<head>` metadata: a meta description, a canonical
link, and Open Graph tags (`og:type`, `og:site_name`, `og:title`,
`og:description`, `og:url`, and `og:image`). A single post page uses an excerpt
of the post text in its `<title>` (`excerpt · site name`) and description, and
uses the post image as `og:image` when the post has one; other pages use the
theme preload image when one is configured. Canonical and Open Graph URLs are
absolute: set `MYFEED_PUBLIC_URL` to the public origin, otherwise they are built
from the request `Host` header (and `X-Forwarded-Proto` behind a proxy). To add
your own tags, put trusted HTML in `MYFEED_HEAD_FILE`, or in a `head.html` file
next to the theme stylesheet; it is appended after the generated tags.

By default the site title is one link (`MYFEED_BRAND`, linking to
`MYFEED_HOME_URL` or the feed root). Set both `MYFEED_BRAND_PRIMARY` and
`MYFEED_BRAND_SECONDARY` to split it into two links: the first part links to
`MYFEED_BRAND_PRIMARY_URL` (or `MYFEED_HOME_URL`), for example an external main
site, and the second part links to the feed root. Setting only one of the two
parts is a startup error.

### Image size limits

New uploads are limited to 5 MiB by default (`MYFEED_MAX_IMAGE_BYTES`, up to
20 MiB). Phone photos are often larger than 1 MiB, so the previous 1 MiB default
rejected many ordinary images. Stored images are served with `Content-Length`,
an `ETag`, and `Cache-Control: public, max-age=300, must-revalidate`, so browsers
can reuse them briefly and revalidate afterwards. The serving cap
(`MYFEED_MAX_SERVED_IMAGE_BYTES`) defaults to 20 MiB, the highest upload limit
that can be configured, so images uploaded under any allowed limit, or stored
before a limit was lowered, stay viewable. A stored image above the cap is not
decoded or sent; the image route answers HTTP 413.

### Link preview thumbnails

When a post links to an article, MyFeed fetches the page metadata with a
link-crawler user agent, so sites that only expose Open Graph tags to crawlers
(such as X) return a title and thumbnail. The thumbnail is downloaded and stored
in the SQLite database, within the `MYFEED_MAX_IMAGE_BYTES` limit, and served
from `/previews/{id}/image` (under the base path when one is configured). Pages
never hot-link the remote image, so thumbnails keep working when the remote URL
expires, and a thumbnail that fails to load is removed from the card.

The `link_previews` table gains `image_data` and `image_type` columns on
startup. Previews saved before the upgrade have no local thumbnail; MyFeed
re-fetches them in the background at startup, one at a time. Editing a post
always refreshes its preview, and creating a post refreshes a cached preview
that has no local thumbnail.

## What you get

- Wider public wall with purple Bootstrap theme
- Composer opens from the top input (Bootstrap collapse)
- Quill WYSIWYG (bold / lists / links) + emoji toolbar icon
- Optional image upload (up to 5 MiB by default, configurable) / YouTube / SoundCloud / `.mp4` / image URL
- SoundCloud tracks and playlists embed a player; profiles and other pages use link previews.
- Public likes; visitor posts and comments are pending until approved
- `/admin` cookie login, moderation queue
- Category CRUD via `serenade-admin` (`/admin/categories`)
- Admin Edit / Delete on each post (after sign-in); posts show date
- `GET /search?q=` in-memory search over post body + category

## Admin

Open `/admin`, enter the token (default `myfeed-dev-admin`). Approve or reject visitor posts and comments, manage categories under `/admin/categories` (list / new / edit / delete with CSRF), edit or delete posts. Posts submitted while signed in as admin appear immediately. Bearer still works for scripts.
When `MYFEED_ADMIN_PATH` is set to a different segment, use that segment instead
of `admin` for the whole admin area. The URL is not authentication; set a strong
admin token.

## Stack

| Layer              | Choice                                                            |
| ------------------ | ----------------------------------------------------------------- |
| HTTP               | `serenade-http-actix::listen`                                     |
| Forms / CSRF / XSS | `serenade-form` + `HmacCsrfTokenManager` + ammonia for Quill HTML |
| UI                 | Bootstrap 5 + Quill (+ Clitorine helpers under `assets/`)         |
| Persistence        | SQLite (default `.myfeed.sqlite`)                                 |

See epic [#112](https://github.com/Interchouette-ITC/Serenade/issues/112) and `docs-dev/MYFEED.md`.

## Component dogfood

| Crate                                     | How this sample uses it                                     |
| ----------------------------------------- | ----------------------------------------------------------- |
| `serenade-string`                         | Category names stored as slugs                              |
| `serenade-notifier`                       | `NullTransport` SMS on comment approve                      |
| `serenade-filesystem` / `serenade-finder` | Translation dir check + `*.toml` discovery                  |
| `serenade-workflow` + `ExpressionGuard`   | Comment approve pending → approved (blocks subject `guest`) |

## About / inspiration

Thanks to [JARVI3 Pulse](https://jarvi3.com/pulse) for inspiring the feed-first shape of this demo. JARVI3 Pulse is original work - not affiliated with Serenade. The in-app **About** link in the footer repeats this note.
