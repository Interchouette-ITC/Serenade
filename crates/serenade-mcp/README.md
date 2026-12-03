# serenade-mcp

HTTP-agnostic helpers for application-owned MCP and WebMCP surfaces.

Serenade does **not** mount `/mcp` or speak JSON-RPC. Apps choose a transport
(typically `rmcp` Streamable HTTP on an Axum adapter, or stdio) and keep tool
calls on their real API auth pipeline.

## What this crate provides

| Piece | Role |
| --- | --- |
| `SafetyHints` / `safety_hints_for_method` | MCP annotations from HTTP verbs |
| `ToolRow` / `ToolExposure` | Opt-in catalog rows for remote MCP and WebMCP |
| `head_tags` / `webmcp_script_source` | Browser WebMCP bootstrap (no-op without `modelContext`) |

## Non-goals

- Embedding `rmcp` or choosing Actix vs Axum
- Auto-exposing every HTTP route as a tool
- Replacing app OpenAPI / utoipa schemas

See `docs-dev/MCP.md`.
