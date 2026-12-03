# Serenade - developer docs

English only. Workspace crates publish through normal PR flow to `dev`.

The public documentation site is built from Astro/Starlight in [`docs/astro`](../docs/astro).
Its import step reads the guides below directly; do not keep a second hand-edited copy of those
guides in the site. New tutorials and curated learning paths belong in the Starlight content
tree.

## Index

| Doc                          | Topic                                                  |
| ---------------------------- | ------------------------------------------------------ |
| [VISION.md](VISION.md)       | Why Symfony-shaped Rust; what Serenade is not (incl. no core admin generator) |
| [KERNEL.md](KERNEL.md)       | Kernel components; admin / back-office ownership |
| [HTTP_OPS.md](HTTP_OPS.md)   | Request-id, health/ready probes, graceful drain      |
| [CONSOLE.md](CONSOLE.md)     | Console Application, commands, `--env` / ratatui       |
| [RECIPES.md](RECIPES.md)     | Flex-like recipes, `serenade new`, Cargo stays PM      |
| [SECURITY.md](SECURITY.md)   | AuthN/Z, firewall, CSRF, password hashing, session login, OAuth/OIDC (`oauth`), LDAP bind (`ldap`) |
| [FORMS.md](FORMS.md)         | Forms, themes, multipart File, CSRF, XSS       |
| [I18N.md](I18N.md)           | Translator, catalogues, locale, ICU helpers    |
| [PROFILER.md](PROFILER.md)   | Web debug toolbar / per-request profiler       |
| [PERF.md](PERF.md)           | Profiler vs hotpath; optional app perf features |
| [VIEW.md](VIEW.md)           | path / asset / partial helpers; documents, head lifecycle, and delivery modes |
| [SERIALIZER.md](SERIALIZER.md) | JSON + optional TOON (agent context export)  |
| [MYFEED.md](MYFEED.md)       | Beginner demo: open public feed (`examples/demo-html`) |
| [CACHE.md](CACHE.md)         | Cache pools, ArrayAdapter, RedisAdapter (redis-rs)     |
| [SESSION.md](SESSION.md)     | Session bag, flash, SessionStore, cookie + HTTP middleware |
| [SEARCH.md](SEARCH.md)       | Document index contracts, MemorySearchAdapter          |
| [MAILER.md](MAILER.md)       | Email + Mime multipart, Null/File/SMTP transports, DI  |
| [NOTIFIER.md](NOTIFIER.md)   | SMS + push channels, Null/Memory transports, DI        |
| [STRING.md](STRING.md)       | Slug, case transforms, English Inflector helpers       |
| [EXPRESSION.md](EXPRESSION.md) | Safe rule formulas for guards and access checks      |
| [WORKFLOW.md](WORKFLOW.md)   | Places, transitions, guards, marking store, ExpressionGuard |
| [FILESYSTEM.md](FILESYSTEM.md) | Path helpers, dump/mirror, temp files                |
| [PROCESS.md](PROCESS.md)     | Child process spawn, timeout, exit/output              |
| [FINDER.md](FINDER.md)       | Directory walk, name glob, type/depth filters          |
| [HTTP_CLIENT.md](HTTP_CLIENT.md) | Outbound HttpClient, mock + reqwest, DI            |
| [MESSENGER.md](MESSENGER.md)     | Sync bus, in-memory transport, Redis wire frames   |
| [LOCK.md](LOCK.md)               | Named locks, in-memory / filesystem / Redis, DI    |
| [RATE_LIMITER.md](RATE_LIMITER.md) | Rate limiter policies, helpers, HTTP 429, DI     |
| [SCHEDULER.md](SCHEDULER.md)     | Scheduler triggers, handlers, console, DI         |
| [OBSERVABILITY.md](OBSERVABILITY.md) | Tracing init, channels, `var/log` file sinks    |
| [OPENAPI.md](OPENAPI.md)             | utoipa helpers; Swagger / Redoc / RapiDoc / Scalar |
| [MCP.md](MCP.md)                     | App-owned MCP / WebMCP helpers (`serenade-mcp`); sidecar pattern |
| [ERRORS.md](ERRORS.md)       | `thiserror` / Display / Debug / API error habits       |
| [BUNDLES.md](BUNDLES.md)     | Bundle model; admin CRUD is not FrameworkBundle        |
| [ADMIN.md](ADMIN.md)         | Optional `serenade-admin` CRUD (MyFeed categories dogfood) |
| [WASM.md](WASM.md)           | Wasm host plumbing (wasmtime CM + Wasmer WASIX)        |
| [PERSISTENCE.md](PERSISTENCE.md) | Adapter pattern, repository traits, `UnitOfWork` |
| [RUSTASHOP.md](RUSTASHOP.md) | Illustrative RustaShop crate map (example, not locked) |

## Design rules

1. **Choice, not prescription** - persistence, ORM, HTTP server for the _application_ are application decisions. Serenade exposes contracts and adapters.
2. **Kernel vs product** - Serenade owns cross-cutting infrastructure; products own domain (commerce, CMS, etc.).
3. **Bundles compose components** - like Symfony bundles, not monolithic framework magic.
4. **Explicit extension points** - events, tagged services, middleware; Wasm host **plumbing** in Serenade ([WASM.md](WASM.md)), WIT/sandbox **ABI and fixtures** at the product layer.

## Related product

[RustaShop](https://github.com/Interchouette-ITC/RustaShop) documents its own HTTP house pattern (Actix kernel + Axum MCP) in `docs-dev/FOUNDATIONS.md`. That is a **RustaShop** choice, not a Serenade requirement.

## Issues

| Epic | Focus |
| --- | --- |
| [#1](https://github.com/Interchouette-ITC/Serenade/issues/1) | Meta: framework foundations |
| [#2-#8](https://github.com/Interchouette-ITC/Serenade/issues/2) | Kernel, DI, events, HTTP, routing, config, console |
| [#9-#16](https://github.com/Interchouette-ITC/Serenade/issues/9) | Cache, security, messenger, serializer, validator, contracts, bundles, testing |
| [#17](https://github.com/Interchouette-ITC/Serenade/issues/17) | Cargo workspace and CI |
| [#18-#20](https://github.com/Interchouette-ITC/Serenade/issues/18) | Starter tasks (workspace, bundles, Actix adapter) |
| [#30](https://github.com/Interchouette-ITC/Serenade/issues/30) | Flex-like recipes and app scaffolding |
| [#56](https://github.com/Interchouette-ITC/Serenade/issues/56) | Web Debug Toolbar / Profiler (logs + DB/query panels) |
| [#57](https://github.com/Interchouette-ITC/Serenade/issues/57) | Observability / structured logging (Monolog-like) |
| [#110](https://github.com/Interchouette-ITC/Serenade/issues/110) | Forms, CSRF, HTML escape |
| [#111](https://github.com/Interchouette-ITC/Serenade/issues/111) | View helpers (`path` / `asset` / partials) |
| [#122](https://github.com/Interchouette-ITC/Serenade/issues/122) | Admin generator stance (not in kernel / FrameworkBundle) |
| [#177](https://github.com/Interchouette-ITC/Serenade/issues/177) | Implement optional `serenade-admin` CRUD bundle |
| [#123](https://github.com/Interchouette-ITC/Serenade/issues/123) | Docs: lock admin generator as core non-goal |
| [#124](https://github.com/Interchouette-ITC/Serenade/issues/124) | Parked: optional Admin CRUD bundle (EasyAdmin-shaped) |

Config packages prefer **TOML**; console is the `bin/console` analogue (optional ratatui for rich TUI). Composer maps to **Cargo**, not a second package manager.

Consumer: [RustaShop #49](https://github.com/Interchouette-ITC/RustaShop/issues/49).
