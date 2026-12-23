//! MCP tool implementations for ctx.

pub mod analysis;
pub mod files;
pub mod search;

use rmcp::model::{ErrorCode, Tool};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

use crate::limits::{cap_mcp_response, clamp_graph_depth, clamp_search_limit};

/// Helper to create an invalid params error.
pub fn invalid_params(msg: impl Into<String>) -> rmcp::ErrorData {
    rmcp::ErrorData::new(ErrorCode::INVALID_PARAMS, msg.into(), None)
}

/// Parse tool parameters from JSON.
pub fn parse_params<T: serde::de::DeserializeOwned>(
    args: Option<&serde_json::Map<String, Value>>,
) -> Result<T, rmcp::ErrorData> {
    let args = args.ok_or_else(|| invalid_params("Missing required parameters"))?;

    serde_json::from_value(Value::Object(args.clone())).map_err(|e| invalid_params(e.to_string()))
}

/// Apply the smaller MCP result cap after parsing untrusted tool arguments.
pub fn bounded_mcp_limit(limit: Option<i32>) -> i32 {
    clamp_search_limit(limit.unwrap_or(20)).min(crate::limits::MAX_MCP_SEARCH_RESULTS)
}

/// Clamp MCP graph traversal depth while preserving zero as no expansion.
pub fn bounded_mcp_depth(depth: Option<i32>) -> i32 {
    clamp_graph_depth(depth.unwrap_or(3))
}

/// Bound the number of initial semantic matches used by smart context.
pub fn bounded_mcp_top(top: Option<usize>) -> usize {
    top.unwrap_or(10)
        .min(crate::limits::MAX_MCP_SEARCH_RESULTS as usize)
}

/// Bound text returned through an MCP tool response.
pub fn bounded_mcp_output(output: String) -> String {
    cap_mcp_response(output)
}

/// Helper to create a JSON schema object from a type.
fn schema_for<T: JsonSchema>() -> Arc<serde_json::Map<String, serde_json::Value>> {
    let schema = schemars::schema_for!(T);
    let value = serde_json::to_value(schema).unwrap_or_default();
    if let serde_json::Value::Object(obj) = value {
        Arc::new(obj)
    } else {
        Arc::new(serde_json::Map::new())
    }
}

/// Get all available tools.
/// Narrow a substring search (`find_symbols_filtered`) to the symbols whose
/// name, or qualified-name suffix, equals `name`. When none does, the substring
/// matches are returned unchanged, so partial names still find something.
pub fn prefer_exact(symbols: Vec<crate::db::Symbol>, name: &str) -> Vec<crate::db::Symbol> {
    let is_exact = |s: &crate::db::Symbol| {
        s.name == name
            || s.qualified_name.as_deref().is_some_and(|q| {
                q == name || q.ends_with(&format!("::{name}")) || q.ends_with(&format!(".{name}"))
            })
    };
    if symbols.iter().any(is_exact) {
        symbols.into_iter().filter(is_exact).collect()
    } else {
        symbols
    }
}

pub fn get_all_tools() -> Vec<Tool> {
    vec![
        // Search tools
        search::search_symbols_tool(),
        search::get_definition_tool(),
        search::find_references_tool(),
        // File tools
        files::get_file_tool(),
        files::get_file_tree_tool(),
        // Analysis tools
        analysis::get_callers_tool(),
        analysis::get_callees_tool(),
        analysis::smart_context_tool(),
    ]
}

// Common parameter types used across tools

/// Parameters for searching symbols.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SearchParams {
    /// The search query (symbol name or pattern).
    pub query: String,
    /// Maximum number of results to return (default: 20).
    #[serde(default = "default_limit")]
    pub limit: Option<i32>,
    /// Filter by symbol kind (function, struct, enum, trait, etc.).
    pub kind: Option<String>,
    /// Filter by file path pattern (glob syntax).
    pub file: Option<String>,
}

/// Parameters for getting a symbol definition.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DefinitionParams {
    /// The symbol name to get the definition for.
    pub symbol: String,
    /// Filter by file path pattern (glob syntax).
    pub file: Option<String>,
    /// Filter by symbol kind.
    pub kind: Option<String>,
}

/// Parameters for finding references.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReferencesParams {
    /// The symbol name to find references to.
    pub symbol: String,
    /// Filter by file path pattern (glob syntax).
    pub file: Option<String>,
}

/// Parameters for getting a file's contents.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GetFileParams {
    /// The file path relative to the project root.
    pub path: String,
}

/// Parameters for listing files.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FileTreeParams {
    /// Optional directory path to list (defaults to project root).
    pub path: Option<String>,
    /// File pattern to match (glob syntax, e.g., "*.rs").
    pub pattern: Option<String>,
    /// Maximum depth to traverse (default: unlimited).
    pub depth: Option<u32>,
}

/// Parameters for getting callers/callees.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CallGraphParams {
    /// The function name to analyze.
    pub function: String,
    /// Filter by file path pattern (glob syntax).
    pub file: Option<String>,
    /// Maximum depth to traverse (default: 3).
    #[serde(default = "default_depth")]
    pub depth: Option<i32>,
}

/// Parameters for smart context selection.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SmartContextParams {
    /// Natural language description of the task.
    pub task: String,
    /// Hard maximum for the complete response, measured with the default
    /// tokenizer (default: 12000).
    #[serde(default = "default_max_tokens")]
    pub max_tokens: Option<usize>,
    /// Call graph expansion depth (default: 2).
    #[serde(default = "default_depth")]
    pub depth: Option<i32>,
    /// Number of initial semantic matches (default: 10).
    #[serde(default = "default_top")]
    pub top: Option<usize>,
    /// Embedding backend: "local" (default), "openai", or "ollama".
    #[serde(default)]
    pub provider: Option<String>,
    /// Deprecated: use `provider: "openai"`. Kept for backward compatibility.
    #[serde(default)]
    pub use_openai: Option<bool>,
}

fn default_limit() -> Option<i32> {
    Some(20)
}

fn default_depth() -> Option<i32> {
    Some(3)
}

fn default_max_tokens() -> Option<usize> {
    Some(crate::smart::DEFAULT_MAX_TOKENS)
}

fn default_top() -> Option<usize> {
    Some(10)
}
