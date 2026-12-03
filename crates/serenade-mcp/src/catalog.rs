//! Opt-in tool catalog rows shared by remote MCP and `WebMCP` projections.

use serde::Serialize;
use serde_json::{Value, json};

use crate::annotations::{SafetyHints, safety_hints_for_method};

/// Which agent surfaces may see a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub struct ToolExposure {
    /// Remote MCP (`/mcp` Streamable HTTP or stdio).
    pub remote_mcp: bool,
    /// Browser `WebMCP` (session cookie + CSRF).
    pub webmcp: bool,
}

impl ToolExposure {
    /// Exposed on both remote MCP and `WebMCP`.
    #[must_use]
    pub const fn both() -> Self {
        Self {
            remote_mcp: true,
            webmcp: true,
        }
    }

    /// Remote MCP only.
    #[must_use]
    pub const fn remote_only() -> Self {
        Self {
            remote_mcp: true,
            webmcp: false,
        }
    }

    /// `WebMCP` only.
    #[must_use]
    pub const fn webmcp_only() -> Self {
        Self {
            remote_mcp: false,
            webmcp: true,
        }
    }
}

/// One opt-in tool description apps can serialize into `tools/list` or `WebMCP` `tools.json`.
///
/// `PartialEq` only: `input_schema` is `serde_json::Value`, which is not `Eq`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[allow(clippy::derive_partial_eq_without_eq)]
pub struct ToolRow {
    /// Stable tool name (`snake_case`).
    pub name: String,
    /// Human description.
    pub description: String,
    /// HTTP method of the backing route.
    pub method: String,
    /// Path template of the backing route.
    pub path: String,
    /// Opt-in surfaces.
    pub exposure: ToolExposure,
    /// Derived safety hints.
    pub annotations: SafetyHints,
    /// JSON Schema for tool arguments (`path` / `query` / `body`).
    #[serde(rename = "inputSchema")]
    pub input_schema: Value,
}

impl ToolRow {
    /// Builds a row, fills annotations from `method`, and a default `inputSchema`
    /// that declares `{path}` template params plus empty `query` / `body` objects.
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        method: impl Into<String>,
        path: impl Into<String>,
        exposure: ToolExposure,
    ) -> Self {
        let method = method.into();
        let path = path.into();
        let annotations = safety_hints_for_method(&method);
        let input_schema = default_input_schema(&path);
        Self {
            name: name.into(),
            description: description.into(),
            method,
            path,
            exposure,
            annotations,
            input_schema,
        }
    }

    /// Replaces the default `inputSchema` with an app-provided schema.
    #[must_use]
    pub fn with_input_schema(mut self, schema: Value) -> Self {
        self.input_schema = schema;
        self
    }
}

/// Default argument schema: path params from `{name}` segments, plus query/body bags.
///
/// When the route has placeholders, the top-level `path` object is required so
/// clients cannot validate an empty `{}` and still omit path args.
#[must_use]
pub fn default_input_schema(path: &str) -> Value {
    let mut path_props = serde_json::Map::new();
    let mut required = Vec::new();
    for param in path_template_params(path) {
        path_props.insert(param.clone(), json!({ "type": "string" }));
        required.push(Value::String(param));
    }
    let has_path_params = !required.is_empty();
    let mut schema = json!({
        "type": "object",
        "properties": {
            "path": {
                "type": "object",
                "properties": path_props,
                "required": required,
            },
            "query": { "type": "object" },
            "body": { "type": "object" }
        }
    });
    if has_path_params {
        schema["required"] = json!(["path"]);
    }
    schema
}

fn path_template_params(path: &str) -> Vec<String> {
    let mut params = Vec::new();
    let mut rest = path;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            break;
        };
        let name = after[..end].trim();
        if !name.is_empty() && !params.iter().any(|p| p == name) {
            params.push(name.to_owned());
        }
        rest = &after[end + 1..];
    }
    params
}

/// Keeps rows that opt into remote MCP.
#[must_use]
pub fn filter_by_exposure<'a>(
    rows: impl IntoIterator<Item = &'a ToolRow>,
    remote_mcp: bool,
    webmcp: bool,
) -> Vec<&'a ToolRow> {
    rows.into_iter()
        .filter(|row| (remote_mcp && row.exposure.remote_mcp) || (webmcp && row.exposure.webmcp))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_respects_flags() {
        let remote = ToolRow::new("list", "List", "GET", "/items", ToolExposure::remote_only());
        let browser = ToolRow::new("add", "Add", "POST", "/items", ToolExposure::webmcp_only());
        let both = ToolRow::new("get", "Get", "GET", "/items/{id}", ToolExposure::both());
        let rows = [remote, browser, both];
        assert_eq!(filter_by_exposure(&rows, true, false).len(), 2);
        assert_eq!(filter_by_exposure(&rows, false, true).len(), 2);
        assert_eq!(filter_by_exposure(&rows, true, true).len(), 3);
    }

    #[test]
    fn default_schema_lists_path_params() {
        let row = ToolRow::new(
            "get",
            "Get",
            "GET",
            "/items/{id}/sku/{sku}",
            ToolExposure::both(),
        );
        let path_props = &row.input_schema["properties"]["path"]["properties"];
        assert_eq!(path_props["id"]["type"], "string");
        assert_eq!(path_props["sku"]["type"], "string");
        let required = row.input_schema["properties"]["path"]["required"]
            .as_array()
            .expect("required");
        assert!(required.iter().any(|v| v == "id"));
        assert!(required.iter().any(|v| v == "sku"));
        assert_eq!(row.input_schema["required"], json!(["path"]));
        let plain = ToolRow::new("list", "List", "GET", "/items", ToolExposure::both());
        assert!(plain.input_schema.get("required").is_none());
    }

    #[test]
    fn serializes_input_schema_camel_case_key() {
        let row = ToolRow::new("list", "List", "GET", "/items", ToolExposure::both());
        let json = serde_json::to_value(&row).expect("serialize");
        assert!(json.get("inputSchema").is_some());
        assert!(json.get("input_schema").is_none());
        assert_eq!(json["annotations"]["readOnlyHint"], true);
    }

    #[test]
    fn with_input_schema_replaces_default() {
        let custom = json!({ "type": "object", "properties": { "q": { "type": "string" } } });
        let row = ToolRow::new("search", "Search", "GET", "/search", ToolExposure::both())
            .with_input_schema(custom.clone());
        assert_eq!(row.input_schema, custom);
    }

    #[test]
    fn path_template_skips_empty_duplicates_and_unclosed() {
        assert_eq!(path_template_params("/items/{}/x/{id}/{id}/{"), vec!["id"]);
        assert_eq!(path_template_params("/broken/{id"), Vec::<String>::new());
    }
}
