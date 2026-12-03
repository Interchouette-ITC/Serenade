---
title: "MCP and WebMCP (app-owned)"
description: "Serenade stays HTTP-agnostic. Applications that want Model Context Protocol surfaces own the transport, tool opt-in list, and auth. This guide describes the supported pattern and the helpers in serenade-mcp."
---

Serenade stays HTTP-agnostic. Applications that want Model Context Protocol
surfaces own the transport, tool opt-in list, and auth. This guide describes
the supported pattern and the helpers in `serenade-mcp`.

Coding-agent documentation MCP (`serenade-rangular-mcp`) is a separate product
and is not covered here.

## Remote MCP vs WebMCP

| Surface    | Agent                    | Credential                    | Typical URL                                            |
| ---------- | ------------------------ | ----------------------------- | ------------------------------------------------------ |
| Remote MCP | IDE / server agent       | Bearer (or stdio local trust) | `https://app.example/mcp` or `https://mcp.app.example` |
| WebMCP     | Agent in the browser tab | Session cookie + CSRF         | Same-origin script + `tools.json`                      |

Do not collapse the two. A tool safe for a bearer agent is not automatically
safe for a browser agent (and the reverse).

## Recommended wiring

1. Keep the commerce or domain API on the HTTP adapter the app already chose
   (Actix or Axum via Serenade kernels).
2. Run MCP as a **sidecar** process that speaks Streamable HTTP with `rmcp`.
   The `rmcp` Streamable HTTP server is Tower-native, so apps usually mount it
   with the **Axum** Serenade adapter even when the API is Actix.
3. Proxy each tool call to the real API with the caller's credentials
   forwarded. Do not re-implement business auth inside the MCP binary.
4. Opt in tools explicitly. Never auto-expose every route.
5. Put a reverse proxy in front so merchants see `/mcp` (or `mcp.*`) while the
   sidecar listens on an internal port.

```text
Client → https://app.example/mcp → proxy → mcp sidecar (:internal)
                                      ↓ HTTP + Authorization
                                 app API (Actix or Axum)
```

## Helpers (`serenade-mcp`)

```rust
use serenade_mcp::{
    ToolExposure, ToolRow, filter_by_exposure, head_tags, safety_hints_for_method,
    webmcp_script_source, WEBMCP_SCRIPT_PATH,
};

let row = ToolRow::new(
    "list_items",
    "List items",
    "GET",
    "/api/items/{id}",
    ToolExposure::both(),
);
// Default `inputSchema` lists `{id}` under `path`; override with `with_input_schema`.
assert!(row.input_schema["properties"]["path"]["properties"]["id"].is_object());
assert!(safety_hints_for_method("GET").read_only_hint);

// Browser layout head:
let _ = head_tags(Some(csrf_token), WEBMCP_SCRIPT_PATH);
let _ = webmcp_script_source("/_serenade/webmcp/tools.json");
let remote_only = filter_by_exposure(&[row], true, false);
```

Serve the shim bytes from `webmcp_script_source` at `WEBMCP_SCRIPT_PATH` (or
your own path). Serve a JSON array (or `{ "tools": [...] }`) of opted-in
WebMCP tools at the tools URL. When `document.modelContext` /
`navigator.modelContext` is missing, the shim does nothing. Registration uses
the draft `registerTool` / `waitForToolsUntil` APIs, with `provideContext` as a
fallback for experimental UAs that only expose that shape.

## Auth posture

- Gate the MCP HTTP envelope in production (initialize / tools/list / tools/call).
- Forward `Authorization` into API calls for admin or token-scoped tools.
- Keep commit / destructive tools behind explicit gates and user confirmation
  on WebMCP (`destructiveHint` / `consequentialHint`).
- Stdio is for local developer agents; do not expose stdio on a public host.

## Experimental notes

WebMCP follows a W3C community-group draft. Browser support is limited. Document
it as experimental in product UIs. Do not claim a polyfill.

## Related

- [OPENAPI.md](../openapi) - utoipa document helpers (apps still own schemas)
- [KERNEL.md](../../concepts/kernel) - HTTP adapters stay optional
- [SERIALIZER.md](../serializer) - optional TOON for agent context packs
