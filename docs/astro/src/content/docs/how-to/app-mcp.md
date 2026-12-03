---
title: "Exposing an API as MCP tools"
description: "Opt-in MCP and WebMCP for Serenade apps without binding the kernel to a transport."
---

Serenade does not mount `/mcp` inside the kernel. Applications opt tools in,
speak MCP with a library such as `rmcp`, and keep calls on the real API auth
pipeline. Shared helpers live in `serenade-mcp`.

For coding-agent documentation over MCP, see [Coding agents and MCP](/how-to/agent-mcp/).

## Pattern

1. Enable an MCP feature or binary in the **application**, not in Serenade core.
2. Tag or list tools explicitly (name, description, method, path, exposure).
3. Mount Streamable HTTP on an Axum adapter (rmcp's transport is Tower-native),
   or use stdio for local agents.
4. Reverse-proxy `https://app.example/mcp` (or `mcp.app.example`) to the sidecar.
5. For browser agents, serve `serenade_mcp::webmcp_script_source` and a
   `tools.json` catalog; add `head_tags` to the layout.

Full detail: [MCP.md](/markdown/serenade/docs-dev/MCP.md) in the developer docs.

## Auth

Gate the MCP HTTP envelope in production. Forward the caller's
`Authorization` header into API tool calls. Treat WebMCP as session + CSRF
same-origin fetch, with confirmation for destructive tools.

## Non-goals

- Auto-exposing every route
- Framework-mandated Actix or Axum for MCP
- Claiming universal WebMCP browser support
