//! MCP safety annotations derived from HTTP verbs (Autumn-compatible floor).

use serde::Serialize;

/// Hints agents and UIs use before calling a tool.
///
/// Serialized as camelCase (`readOnlyHint`, `destructiveHint`, `consequentialHint`)
/// so remote MCP and the browser shim share the same wire names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SafetyHints {
    /// True when the HTTP method is a pure read (`GET` / `HEAD`).
    pub read_only_hint: bool,
    /// True when the HTTP method is destructive (`DELETE`).
    pub destructive_hint: bool,
    /// True for any non-read method (writes may be consequential).
    pub consequential_hint: bool,
}

/// Maps an HTTP method to MCP safety hints.
///
/// Unknown methods are treated as writes (`read_only_hint = false`) without
/// forcing `destructive_hint`.
#[must_use]
pub fn safety_hints_for_method(method: &str) -> SafetyHints {
    let upper = method.trim().to_ascii_uppercase();
    match upper.as_str() {
        "GET" | "HEAD" => SafetyHints {
            read_only_hint: true,
            destructive_hint: false,
            consequential_hint: false,
        },
        "DELETE" => SafetyHints {
            read_only_hint: false,
            destructive_hint: true,
            consequential_hint: true,
        },
        _ => SafetyHints {
            read_only_hint: false,
            destructive_hint: false,
            consequential_hint: true,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_is_read_only() {
        let hints = safety_hints_for_method("get");
        assert!(hints.read_only_hint);
        assert!(!hints.destructive_hint);
        assert!(!hints.consequential_hint);
    }

    #[test]
    fn delete_is_destructive() {
        let hints = safety_hints_for_method("DELETE");
        assert!(!hints.read_only_hint);
        assert!(hints.destructive_hint);
        assert!(hints.consequential_hint);
    }

    #[test]
    fn post_is_consequential_not_destructive() {
        let hints = safety_hints_for_method("POST");
        assert!(!hints.read_only_hint);
        assert!(!hints.destructive_hint);
        assert!(hints.consequential_hint);
    }

    #[test]
    fn serializes_camel_case_for_shim() {
        let json = serde_json::to_value(safety_hints_for_method("DELETE")).expect("serialize");
        assert_eq!(json["destructiveHint"], true);
        assert_eq!(json["consequentialHint"], true);
        assert_eq!(json["readOnlyHint"], false);
        assert!(json.get("destructive_hint").is_none());
    }
}
