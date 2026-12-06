use arknights_runtime::RuntimeError;
use serde::Serialize;
use serde_json::{Value, json};
use std::io;

#[derive(Debug, Serialize)]
pub struct ToolError {
    pub code: &'static str,
    pub message: String,
    pub hint: &'static str,
    #[serde(flatten)]
    details: serde_json::Map<String, Value>,
}
impl ToolError {
    pub(crate) fn new(code: &'static str, message: impl Into<String>, hint: &'static str) -> Self {
        Self {
            code,
            message: message.into(),
            hint,
            details: Default::default(),
        }
    }
    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::new(
            "InvalidArguments",
            message,
            "Check the tool's inputSchema in tools/list.",
        )
    }
    pub(crate) fn with(mut self, key: &str, value: Value) -> Self {
        self.details.insert(key.into(), value);
        self
    }
}
impl From<io::Error> for ToolError {
    fn from(e: io::Error) -> Self {
        Self::new(
            "Io",
            e.to_string(),
            "Check the path, permissions and resource directory.",
        )
    }
}
impl From<RuntimeError> for ToolError {
    fn from(e: RuntimeError) -> Self {
        use RuntimeError::*;
        let code = match &e {
            StaleState {
                current_rev,
                current_frame,
                ..
            } => {
                return Self::new(
                    "StaleState",
                    e.to_string(),
                    "Refresh the observation and retry with its state_rev.",
                )
                .with("current_rev", json!(current_rev))
                .with("current_frame", json!(current_frame));
            }
            Aborted => "Aborted",
            PreBarrierFailed { .. } => "PreBarrierFailed",
            ConfirmationFailed { .. } => "ConfirmationFailed",
            FrameOvershoot { .. } => "FrameOvershoot",
            Timeout { .. } => "Timeout",
            UnresolvedTarget(_) => "UnresolvedTarget",
            AmbiguousSlot(_) => "AmbiguousSlot",
            ProjectionFailed(_) => "ProjectionFailed",
            PlanInvalid(_) => "PlanInvalid",
            Input(_) => "Input",
            Observe(_) => "Observe",
            Io(_) => "Io",
        };
        Self::new(
            code,
            e.to_string(),
            match code {
                "Aborted" => "Attach a new session to resume control.",
                "AmbiguousSlot" | "UnresolvedTarget" => {
                    "Inspect observe_screen and the slot bindings."
                }
                _ => "Inspect the latest state and frame before retrying.",
            },
        )
    }
}
