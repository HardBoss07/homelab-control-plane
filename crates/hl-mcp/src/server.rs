//! In-process MCP JSON-RPC 2.0 server over stdio.

use std::sync::Arc;

use hl_core::{Manifest, PathLayout};
use hl_secrets::TotpGuard;
use serde_json::{Value, json};

use crate::error::{McpError, McpResult};
use crate::providers::{
    ActionExecutor, ComposeLogProvider, DockerStatsProvider, IpcActionExecutor, LogProvider,
    StatsProvider,
};
use crate::redact::Redactor;

/// Protocol version advertised during initialization.
pub const PROTOCOL_VERSION: &str = "2024-11-05";
/// JSON-RPC protocol version string.
pub const JSONRPC_VERSION: &str = "2.0";
/// JSON-RPC code for a malformed request object.
pub const JSONRPC_INVALID_REQUEST: i64 = -32600;
/// JSON-RPC code for an internal server failure.
pub const JSONRPC_INTERNAL_ERROR: i64 = -32603;
/// JSON-RPC code for a payload that is not valid JSON.
pub const JSONRPC_PARSE_ERROR: i64 = -32700;

/// MCP server holding the manifest, redactor, and injectable providers.
#[derive(Debug)]
pub struct McpServer {
    pub(crate) layout: PathLayout,
    pub(crate) manifest: Manifest,
    pub(crate) redactor: Redactor,
    pub(crate) stats: Arc<dyn StatsProvider>,
    pub(crate) logs: Arc<dyn LogProvider>,
    pub(crate) actions: Arc<dyn ActionExecutor>,
    pub(crate) totp_guard: TotpGuard,
}

impl McpServer {
    /// Builds a server with default file-backed providers and IPC actions.
    pub fn new(layout: PathLayout, manifest: Manifest) -> McpResult<Self> {
        let stats = Arc::new(DockerStatsProvider::new());
        let logs = Arc::new(ComposeLogProvider::for_stacks(
            &layout,
            manifest.stacks.keys().cloned(),
        ));
        let actions = Arc::new(IpcActionExecutor::from_env());
        Ok(Self {
            redactor: Redactor::load(&layout),
            layout,
            manifest,
            stats,
            logs,
            actions,
            totp_guard: TotpGuard::default(),
        })
    }

    /// Loads `homelab.toml` from the standard layout and builds a server.
    pub fn from_layout(layout: PathLayout) -> McpResult<Self> {
        let path = layout.manifest_path();
        let text =
            std::fs::read_to_string(&path).map_err(|source| McpError::Io { path, source })?;
        let manifest = Manifest::from_toml_str(&text)?;
        Self::new(layout, manifest)
    }

    /// Replaces the container stats provider.
    #[must_use]
    pub fn with_stats(mut self, stats: Arc<dyn StatsProvider>) -> Self {
        self.stats = stats;
        self
    }

    /// Replaces the log provider.
    #[must_use]
    pub fn with_logs(mut self, logs: Arc<dyn LogProvider>) -> Self {
        self.logs = logs;
        self
    }

    /// Replaces the TOTP-gated action executor.
    #[must_use]
    pub fn with_actions(mut self, actions: Arc<dyn ActionExecutor>) -> Self {
        self.actions = actions;
        self
    }

    /// Returns the redactor attached to this server.
    #[must_use]
    pub fn redactor(&self) -> &Redactor {
        &self.redactor
    }

    /// Handles one JSON-RPC request. Notifications return `None`.
    #[must_use]
    pub fn handle_request(&self, request: &Value) -> Option<Value> {
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let Some(method) = request.get("method").and_then(Value::as_str) else {
            return Some(self.error_response(
                id,
                JSONRPC_INVALID_REQUEST,
                "invalid request: missing method",
            ));
        };
        if method.starts_with("notifications/") {
            return None;
        }

        let params = request.get("params").cloned().unwrap_or(Value::Null);
        match self.dispatch(method, &params) {
            Ok(mut result) => {
                self.redactor.redact_value(&mut result);
                Some(json!({"jsonrpc": JSONRPC_VERSION, "id": id, "result": result}))
            }
            Err(error) => {
                let message = self.redactor.redact(&error.to_string());
                Some(self.error_response(id, JSONRPC_INTERNAL_ERROR, &message))
            }
        }
    }

    /// Handles one newline-delimited JSON request line.
    #[must_use]
    pub fn handle_line(&self, line: &str) -> Option<String> {
        let request: Value = match serde_json::from_str(line) {
            Ok(request) => request,
            Err(error) => {
                let message = self.redactor.redact(&error.to_string());
                let response = self.error_response(Value::Null, JSONRPC_PARSE_ERROR, &message);
                return serde_json::to_string(&response).ok();
            }
        };
        let response = self.handle_request(&request)?;
        serde_json::to_string(&response).ok()
    }

    /// Verifies a TOTP code once against the stored seed.
    pub(crate) fn verify_totp(&self, code: &str) -> McpResult<()> {
        if code.trim().is_empty() {
            return Err(McpError::TotpRequired);
        }
        let seed = crate::identity::load_seed(&self.layout)?;
        let issuer = crate::identity::totp_issuer(&self.manifest);
        self.totp_guard
            .verify(
                &seed,
                &issuer,
                crate::identity::TOTP_ACCOUNT,
                code.trim(),
                homelab_d::clock::now_unix(),
            )
            .map_err(|error| McpError::TotpInvalid(error.to_string()))
    }

    fn dispatch(&self, method: &str, params: &Value) -> McpResult<Value> {
        match method {
            "initialize" => Ok(json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "homelab-mcp", "version": env!("CARGO_PKG_VERSION")}
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(crate::tools::list_tools()),
            "tools/call" => self.call_tool(params),
            other => Err(McpError::InvalidArguments(format!(
                "unknown method '{other}'"
            ))),
        }
    }

    fn call_tool(&self, params: &Value) -> McpResult<Value> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| McpError::InvalidArguments("tools/call requires 'name'".to_owned()))?;
        let arguments = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));

        match crate::tools::call(self, name, &arguments) {
            Ok(value) => {
                let text = serde_json::to_string_pretty(&value)?;
                Ok(json!({
                    "content": [{"type": "text", "text": text}],
                    "isError": false
                }))
            }
            Err(error) => {
                let message = self.redactor.redact(&error.to_string());
                Ok(json!({
                    "content": [{"type": "text", "text": format!("error: {message}")}],
                    "isError": true
                }))
            }
        }
    }

    fn error_response(&self, id: Value, code: i64, message: &str) -> Value {
        json!({
            "jsonrpc": JSONRPC_VERSION,
            "id": id,
            "error": {"code": code, "message": self.redactor.redact(message)}
        })
    }
}
