//! Confirmed battle transactions on a monotonic observation stream.
pub mod backend;
pub mod barrier;
mod navigation;
pub mod replayer;
pub use navigation::*;
mod restart;
pub mod roster;
pub use restart::RestartConfig;
pub mod session;
pub mod stepper;

pub use arknights_frame_ops::{AbortSignal, ExecutionTiming};
use arknights_plan::{Diagnostic, GridPos};
pub use backend::*;
pub use replayer::*;
pub use roster::*;
pub use session::*;
use std::{fmt, io};
pub use stepper::*;

#[derive(Debug)]
pub enum RuntimeError {
    StaleState {
        expected_rev: u64,
        current_rev: u64,
        current_frame: u64,
    },
    Aborted,
    PreBarrierFailed {
        expected: String,
        actual: String,
        frame: u64,
    },
    ConfirmationFailed {
        reason: String,
        frame: u64,
    },
    FrameOvershoot {
        target: u64,
        actual: u64,
    },
    Timeout {
        operation: &'static str,
        watermark: u64,
    },
    UnresolvedTarget(String),
    AmbiguousSlot(String),
    ProjectionFailed(GridPos),
    PlanInvalid(Vec<Diagnostic>),
    Input(io::Error),
    Observe(io::Error),
    Io(io::Error),
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StaleState {
                expected_rev,
                current_rev,
                current_frame,
            } => write!(
                f,
                "expected revision {expected_rev}, found {current_rev} at frame {current_frame}"
            ),
            Self::Aborted => f.write_str("session aborted"),
            Self::PreBarrierFailed {
                expected,
                actual,
                frame,
            } => write!(f, "expected {expected}, observed {actual} at frame {frame}"),
            Self::ConfirmationFailed { reason, frame } => {
                write!(f, "confirmation failed at frame {frame}: {reason}")
            }
            Self::FrameOvershoot { target, actual } => {
                write!(f, "overshot frame {target} at {actual}")
            }
            Self::Timeout {
                operation,
                watermark,
            } => write!(f, "{operation} timed out after sample {watermark}"),
            Self::UnresolvedTarget(target) => write!(f, "unresolved target {target}"),
            Self::AmbiguousSlot(target) => write!(f, "ambiguous deployment slot for {target}"),
            Self::ProjectionFailed(pos) => write!(f, "cannot project tile {pos:?} into client"),
            Self::PlanInvalid(diagnostics) => write!(f, "invalid plan: {diagnostics:?}"),
            Self::Input(e) => write!(f, "input: {e}"),
            Self::Observe(e) => write!(f, "observation: {e}"),
            Self::Io(e) => write!(f, "I/O: {e}"),
        }
    }
}
impl std::error::Error for RuntimeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Input(e) | Self::Observe(e) | Self::Io(e) => Some(e),
            _ => None,
        }
    }
}
