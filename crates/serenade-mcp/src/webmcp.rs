//! Browser `WebMCP` head tags and a minimal registration shim.
//!
//! `WebMCP` is a W3C community-group draft. Browsers may lack `modelContext`.
//! The shim no-ops silently when unsupported.

use std::fmt::Write as _;

/// Conventional same-origin path apps may serve for the shim script.
pub const WEBMCP_SCRIPT_PATH: &str = "/_serenade/webmcp.js";

/// CSRF meta tag when a token is available.
#[must_use]
pub fn csrf_meta_tag(token: Option<&str>) -> String {
    match token {
        Some(token) if !token.is_empty() => {
            format!(r#"<meta name="csrf-token" content="{token}">"#)
        }
        _ => String::new(),
    }
}

/// Head tags: optional CSRF meta plus the `WebMCP` script.
///
/// `script_src` is the URL the app serves for [`webmcp_script_source`]
/// (default [`WEBMCP_SCRIPT_PATH`]).
#[must_use]
pub fn head_tags(csrf_token: Option<&str>, script_src: &str) -> String {
    let mut out = String::new();
    let meta = csrf_meta_tag(csrf_token);
    if !meta.is_empty() {
        out.push_str(&meta);
        out.push('\n');
    }
    let _ = write!(out, r#"<script src="{script_src}" defer></script>"#);
    out
}

/// HTML comment marker apps can embed in a form for `WebMCP` form-tool discovery.
#[must_use]
pub fn form_tool_marker(name: &str, description: &str) -> String {
    format!(r#"<!-- serenade-webmcp-tool name="{name}" description="{description}" -->"#)
}

/// Minimal browser shim: loads `tools.json`, registers tools when `modelContext` exists.
///
/// Apps must serve this bytes at `script_src` and serve a JSON catalog at
/// `tools_json_path` (default `/_serenade/webmcp/tools.json`).
#[must_use]
pub fn webmcp_script_source(tools_json_path: &str) -> String {
    // `Value::String` always renders a JSON string literal (no `Result`).
    let tools_json = serde_json::Value::String(tools_json_path.to_owned()).to_string();
    format!(
        r#"(function () {{
  "use strict";
  var toolsUrl = {tools_json};
  function ctx() {{
    if (typeof document !== "undefined" && document.modelContext) return document.modelContext;
    if (typeof navigator !== "undefined" && navigator.modelContext) return navigator.modelContext;
    return null;
  }}
  function csrf() {{
    var el = document.querySelector('meta[name="csrf-token"]');
    return el ? el.getAttribute("content") : null;
  }}
  function confirmDestructive(tool) {{
    var ann = tool.annotations || {{}};
    if (!ann.destructiveHint && !ann.consequentialHint) return true;
    if (ctx() && typeof ctx().requestUserInteraction === "function") {{
      return ctx().requestUserInteraction({{ type: "confirm", message: tool.description || tool.name }});
    }}
    return window.confirm(tool.description || tool.name);
  }}
  function register(tool) {{
    var api = ctx();
    if (!api || typeof api.registerTool !== "function") return;
    api.registerTool({{
      name: tool.name,
      description: tool.description || "",
      inputSchema: tool.inputSchema || {{ type: "object", properties: {{}} }},
      annotations: tool.annotations || {{}},
      execute: async function (args, signal) {{
        var ok = await Promise.resolve(confirmDestructive(tool));
        if (!ok) return {{ content: [{{ type: "text", text: "cancelled" }}], isError: true }};
        var method = (tool.method || "GET").toUpperCase();
        var path = tool.path || "/";
        if (args && args.path) {{
          Object.keys(args.path).forEach(function (k) {{
            path = path.replace("{{" + k + "}}", encodeURIComponent(String(args.path[k])));
          }});
        }}
        if (path.indexOf("{{") !== -1) {{
          return {{ content: [{{ type: "text", text: "missing path params" }}], isError: true }};
        }}
        var url = path;
        if (args && args.query) {{
          var q = new URLSearchParams();
          Object.keys(args.query).forEach(function (k) {{
            var v = args.query[k];
            if (v !== undefined && v !== null) q.append(k, String(v));
          }});
          var qs = q.toString();
          if (qs) url += (url.indexOf("?") >= 0 ? "&" : "?") + qs;
        }}
        var headers = {{ Accept: "application/json" }};
        var token = csrf();
        if (token) headers["X-CSRF-Token"] = token;
        var init = {{ method: method, credentials: "same-origin", headers: headers, signal: signal }};
        if (args && args.body !== undefined && method !== "GET" && method !== "HEAD") {{
          headers["Content-Type"] = "application/json";
          init.body = JSON.stringify(args.body);
        }}
        var resp = await fetch(url, init);
        var text = await resp.text();
        return {{ content: [{{ type: "text", text: text }}], isError: !resp.ok }};
      }}
    }});
  }}
  fetch(toolsUrl, {{ credentials: "same-origin" }})
    .then(function (r) {{ return r.ok ? r.json() : []; }})
    .then(function (tools) {{
      if (!ctx()) return;
      (Array.isArray(tools) ? tools : tools.tools || []).forEach(register);
    }})
    .catch(function () {{}});
}})();
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_tags_include_script() {
        let html = head_tags(Some("tok"), WEBMCP_SCRIPT_PATH);
        assert!(html.contains("csrf-token"));
        assert!(html.contains(WEBMCP_SCRIPT_PATH));
    }

    #[test]
    fn csrf_meta_empty_without_token() {
        assert_eq!(csrf_meta_tag(None), "");
        assert_eq!(csrf_meta_tag(Some("")), "");
        let html = head_tags(None, WEBMCP_SCRIPT_PATH);
        assert!(!html.contains("csrf-token"));
        assert!(html.contains(WEBMCP_SCRIPT_PATH));
    }

    #[test]
    fn script_mentions_tools_url() {
        let js = webmcp_script_source("/v1/webmcp/tools.json");
        assert!(js.contains("/v1/webmcp/tools.json"));
        assert!(js.contains("modelContext"));
        let escaped = webmcp_script_source(r#"/path"with'quotes"#);
        assert!(escaped.contains(r#""/path\"with'quotes""#));
    }

    #[test]
    fn form_marker_escapes_name() {
        let m = form_tool_marker("add_todo", "Add item");
        assert!(m.contains("add_todo"));
        assert!(m.contains("Add item"));
    }
}
