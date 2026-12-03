//! Opt-in tool catalog rows shared by remote MCP and `WebMCP` projections.

use serde::Serialize;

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
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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
}

impl ToolRow {
    /// Builds a row and fills annotations from `method`.
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        method: impl Into<String>,
        path: impl Into<String>,
        exposure: ToolExposure,
    ) -> Self {
        let method = method.into();
        let annotations = safety_hints_for_method(&method);
        Self {
            name: name.into(),
            description: description.into(),
            method,
            path: path.into(),
            exposure,
            annotations,
        }
    }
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
}
