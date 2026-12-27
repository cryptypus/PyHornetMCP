use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const IPC_PROTOCOL_VERSION: u32 = 1;
pub const MAX_IPC_FRAME_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IpcMessageKind {
    Hello,
    Ping,
    Pong,
    RuntimeEvent,
    ProfileSnapshot,
    ExecuteScript,
    ExecuteResult,
    Shutdown,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IpcEnvelope {
    pub version: u32,
    pub id: String,
    pub kind: IpcMessageKind,
    pub payload: Value,
}

impl IpcEnvelope {
    pub fn new(kind: IpcMessageKind, payload: Value) -> Self {
        Self {
            version: IPC_PROTOCOL_VERSION,
            id: uuid::Uuid::new_v4().to_string(),
            kind,
            payload,
        }
    }
}
