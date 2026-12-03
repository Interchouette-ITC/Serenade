//! Browser `WebMCP` head tags and a minimal registration shim.
//!
//! `WebMCP` is a W3C community-group draft. Browsers may lack `modelContext`.
//! The shim no-ops silently when unsupported.
//!
//! Registration follows the draft [`ModelContext::registerTool`] path (and
//! [`waitForToolsUntil`] while tools load). If an experimental UA only exposes
//! `provideContext({ tools })`, that path is used as a fallback.

use std::fmt::Write as _;

/// Conventional same-origin path apps may serve for the shim script.
pub const WEBMCP_SCRIPT_PATH: &str = "/_serenade/webmcp.js";

/// Escapes a value for a double-quoted HTML attribute (`&`, `<`, `>`, `"`, `'`).
fn escape_attr(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Neutralizes `--` so values stay inside an HTML comment.
fn sanitize_comment_text(input: &str) -> String {
    input.replace("--", "- -")
}

/// CSRF meta tag when a token is available.
#[must_use]
pub fn csrf_meta_tag(token: Option<&str>) -> String {
    match token {
        Some(token) if !token.is_empty() => {
            let token = escape_attr(token);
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
    let script_src = escape_attr(script_src);
    let _ = write!(out, r#"<script src="{script_src}" defer></script>"#);
    out
}

/// HTML comment marker apps can embed in a form for `WebMCP` form-tool discovery.
///
/// `name` and `description` have `--` sequences neutralized so they cannot close
/// the comment early.
#[must_use]
pub fn form_tool_marker(name: &str, description: &str) -> String {
    let name = sanitize_comment_text(name);
    let description = sanitize_comment_text(description);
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
  function substitutePath(template, pathArgs) {{
    var path = template || "/";
    if (pathArgs) {{
      Object.keys(pathArgs).forEach(function (k) {{
        path = path.split("{{" + k + "}}").join(encodeURIComponent(String(pathArgs[k])));
      }});
    }}
    return path;
  }}
  function buildTool(tool) {{
    return {{
      name: tool.name,
      description: tool.description || "",
      inputSchema: tool.inputSchema || {{ type: "object", properties: {{}} }},
      annotations: tool.annotations || {{}},
      execute: async function (args, options) {{
        var signal = options && options.signal;
        var ok = await Promise.resolve(confirmDestructive(tool));
        if (!ok) return {{ content: [{{ type: "text", text: "cancelled" }}], isError: true }};
        var method = (tool.method || "GET").toUpperCase();
        var path = substitutePath(tool.path, args && args.path);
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
    }};
  }}
  function registerAll(tools) {{
    var api = ctx();
    if (!api) return;
    var list = (Array.isArray(tools) ? tools : tools.tools || []).map(buildTool);
    if (typeof api.registerTool === "function") {{
      var done = Promise.allSettled(list.map(function (t) {{ return api.registerTool(t); }}));
      if (typeof api.waitForToolsUntil === "function") api.waitForToolsUntil(done);
      return;
    }}
    if (typeof api.provideContext === "function") {{
      api.provideContext({{ tools: list }});
    }}
  }}
  if (!ctx()) return;
  var loading = fetch(toolsUrl, {{ credentials: "same-origin" }})
    .then(function (r) {{ return r.ok ? r.json() : []; }})
    .then(function (tools) {{
      if (!ctx()) return;
      registerAll(tools);
    }})
    .catch(function () {{}});
  if (ctx() && typeof ctx().waitForToolsUntil === "function") ctx().waitForToolsUntil(loading);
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
    fn csrf_meta_escapes_attribute() {
        let html = csrf_meta_tag(Some(r#"ab"c&d<e>'f"#));
        assert!(html.contains("content=\"ab&quot;c&amp;d&lt;e&gt;&#39;f\""));
        assert!(!html.contains(r#"content="ab"c"#));
    }

    #[test]
    fn head_tags_escape_script_src() {
        let html = head_tags(None, r#"/x"onload=alert(1)"#);
        assert!(html.contains(r#"src="/x&quot;onload=alert(1)""#));
        assert!(!html.contains(r#"src="/x"onload"#));
    }

    #[test]
    fn script_mentions_tools_url() {
        let js = webmcp_script_source("/v1/webmcp/tools.json");
        assert!(js.contains("/v1/webmcp/tools.json"));
        assert!(js.contains("modelContext"));
        assert!(js.contains("if (!ctx()) return;"));
        assert!(js.contains("registerTool"));
        assert!(js.contains("waitForToolsUntil"));
        assert!(js.contains("provideContext"));
        assert!(js.contains(r#".split("{" + k + "}").join("#));
        let escaped = webmcp_script_source(r#"/path"with'quotes"#);
        assert!(escaped.contains(r#""/path\"with'quotes""#));
    }

    #[test]
    fn form_marker_escapes_name() {
        let m = form_tool_marker("add_todo", "Add item");
        assert!(m.contains("add_todo"));
        assert!(m.contains("Add item"));
    }

    #[test]
    fn form_marker_neutralizes_comment_breakers() {
        let m = form_tool_marker("a-->b", "x--y");
        assert_eq!(
            m,
            r#"<!-- serenade-webmcp-tool name="a- ->b" description="x- -y" -->"#
        );
        assert_eq!(m.matches("-->").count(), 1);
    }
}
