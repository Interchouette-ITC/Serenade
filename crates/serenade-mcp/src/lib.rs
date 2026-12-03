//! HTTP-agnostic helpers for app-owned MCP and `WebMCP` surfaces.
//!
//! Serenade does not mount an MCP transport. Apps choose stdio or Streamable HTTP
//! (typically via `rmcp` on an Axum adapter) and use these helpers for shared
//! annotations, catalog rows, and browser `WebMCP` head tags.
//!
//! See `docs-dev/MCP.md`.

#![deny(missing_docs)]

mod annotations;
mod catalog;
mod webmcp;

pub use annotations::{SafetyHints, safety_hints_for_method};
pub use catalog::{ToolExposure, ToolRow, default_input_schema, filter_by_exposure};
pub use webmcp::{
    WEBMCP_SCRIPT_PATH, csrf_meta_tag, form_tool_marker, head_tags, webmcp_script_source,
};

/// Compile-time crate version for diagnostics.
#[must_use]
pub const fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_non_empty() {
        assert_ne!(super::version(), "");
    }
}
