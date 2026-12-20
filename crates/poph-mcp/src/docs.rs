pub const FLOW_LANGUAGE_URI: &str = "poph://docs/flow-language";
pub const MCP_GUIDE_URI: &str = "poph://docs/mcp-guide";

const FLOW_LANGUAGE: &str = include_str!("../../../docs/reference/flow-language.md");
const MCP_GUIDE: &str = include_str!("../../../docs/guides/mcp.md");

pub fn flow_language() -> &'static str {
    FLOW_LANGUAGE
}

pub fn mcp_guide() -> Option<&'static str> {
    Some(MCP_GUIDE)
}
