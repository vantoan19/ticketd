//! A reviewed provider behind the broker's Streamable HTTP transport.

pub(super) mod transport;

use serde_json::Value;
use ticketd_core::{
    connector_calls::ConnectorChangePassage,
    connector_setup::{ConnectorId, ToolKind},
};

use super::{Input, PreparedChange, PreparedRead, ReadAnswer, ReadError, ReadTool};

/// Describes the visible tools and normalizes requests without invoking the service.
/// Prepared inputs are the exact MCP arguments. The broker owns credentials, the
/// live tool check, approvals and all requests on the wire.
pub trait RemoteConnector: Send + Sync {
    fn id(&self) -> ConnectorId;
    fn address(&self) -> &str;
    fn service(&self) -> &'static str;

    fn read_tools(&self) -> Vec<ReadTool>;
    fn change_tools(&self) -> Vec<ReadTool>;
    fn kind(&self, tool: &str) -> ToolKind;

    /// Require provider-specific fields in the reviewed and live wire schema.
    fn supports(&self, _tool: &str, _input_schema: &Value) -> bool {
        true
    }

    fn prepare_read(&self, tool: &str, input: Input) -> Result<PreparedRead, ReadError>;
    fn prepare_change(&self, tool: &str, input: Input) -> Result<PreparedChange, ReadError>;
    fn compare(
        &self,
        change: &PreparedChange,
        current: ReadAnswer,
    ) -> Result<Vec<ConnectorChangePassage>, ReadError>;

    /// Project an MCP complete result. A change projection may report
    /// uncertainty, for example when the service applied only part of an edit.
    fn project_read(&self, call: &PreparedRead, result: Value) -> Result<ReadAnswer, ReadError>;
    fn project_change(&self, call: &PreparedChange, result: Value) -> Result<ReadAnswer, ReadError>;

    /// Recognize provider-specific guidance in an unsuccessful read result.
    fn read_error(&self, _result: &Value) -> Option<ReadError> {
        None
    }
}
