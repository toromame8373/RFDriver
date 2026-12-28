use serde::{Deserialize, Serialize};
use std::fmt;

/// Stage at which an operation failed (DESIGN Q13/Q39).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Config,
    Auth,
    PluginLoad,
    Open,
    Tune,
    Lock,
    Stream,
    Arbiter,
    Internal,
}

/// Numeric error code; meanings are predefined (DESIGN Q39).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ErrorCode(pub u32);

impl ErrorCode {
    pub const CONFIG_INVALID: Self = Self(1001);
    pub const CONFIG_IO: Self = Self(1002);
    pub const AUTH_REQUIRED: Self = Self(2001);
    pub const AUTH_FAILED: Self = Self(2002);
    pub const PLUGIN_NOT_FOUND: Self = Self(3001);
    pub const PLUGIN_ABI_MISMATCH: Self = Self(3002);
    pub const PLUGIN_SYMBOL_MISSING: Self = Self(3003);
    pub const PLUGIN_DESCRIPTOR_INVALID: Self = Self(3004);
    pub const TUNER_NOT_FOUND: Self = Self(4001);
    pub const TUNER_BUSY: Self = Self(4002);
    pub const TUNER_OPEN_FAILED: Self = Self(4003);
    pub const TUNE_INVALID_FREQUENCY: Self = Self(5001);
    pub const TUNE_INVALID_BANDWIDTH: Self = Self(5002);
    pub const TUNE_FAILED: Self = Self(5003);
    pub const LOCK_TIMEOUT: Self = Self(6001);
    pub const STREAM_CLOSED: Self = Self(7001);
    pub const NO_TUNER_AVAILABLE: Self = Self(8001);
    pub const PROTOCOL_INVALID: Self = Self(9001);
    pub const INTERNAL: Self = Self(9999);
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RfError {
    pub stage: Stage,
    pub code: ErrorCode,
    pub message: String,
}

impl RfError {
    pub fn new(stage: Stage, code: ErrorCode, message: impl Into<String>) -> Self {
        Self { stage, code, message: message.into() }
    }
}

impl fmt::Display for RfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}/{}: {}", self.stage, self.code.0, self.message)
    }
}
impl std::error::Error for RfError {}

pub type RfResult<T> = Result<T, RfError>;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn error_serializes_stage_and_numeric_code() {
        let e = RfError::new(Stage::Lock, ErrorCode::LOCK_TIMEOUT, "no lock");
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["stage"], "lock");
        assert_eq!(v["code"], 6001);
    }
}
