//! MCP access levels and their OAuth scope strings (D243 items 1 and 2).

pub use xitekit_core::auth::{McpLevel, McpMaxLevel};

/// The scope string of `level`: `mcp:read`, `mcp:write` or `mcp:full`.
#[must_use]
pub fn scope_of(level: McpLevel) -> String {
    format!("mcp:{}", level.as_str())
}

/// The highest level a space-separated OAuth `scope` asks for (`offline_access` and unknown
/// values ignored), or `None` when it names no `mcp:*` scope.
#[must_use]
pub fn level_from_scopes(scope: &str) -> Option<McpLevel> {
    scope
        .split(' ')
        .filter_map(|value| {
            let name = value.strip_prefix("mcp:")?;
            McpLevel::ALL
                .into_iter()
                .find(|level| level.as_str() == name)
        })
        .max()
}

/// The level a call runs at: the token's level, capped by the actor's cap now (D243 item 2).
/// `None` when the actor may hold no MCP access: the call answers `401`.
#[must_use]
pub fn effective_level(token: McpLevel, cap: McpMaxLevel) -> Option<McpLevel> {
    cap.level().map(|cap| token.min(cap))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_name_the_highest_level() {
        assert_eq!(
            level_from_scopes("offline_access mcp:read mcp:write"),
            Some(McpLevel::Write)
        );
        assert_eq!(level_from_scopes("mcp:admin openid"), None);
        assert_eq!(level_from_scopes(""), None);
        assert_eq!(
            level_from_scopes("MCP:FULL"),
            None,
            "scopes are case-sensitive"
        );
    }

    #[test]
    fn the_cap_narrows_and_none_ends() {
        assert_eq!(
            effective_level(McpLevel::Full, McpMaxLevel::Read),
            Some(McpLevel::Read)
        );
        assert_eq!(
            effective_level(McpLevel::Read, McpMaxLevel::Full),
            Some(McpLevel::Read)
        );
        assert_eq!(effective_level(McpLevel::Write, McpMaxLevel::None), None);
    }
}
