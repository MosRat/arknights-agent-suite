use crate::{AbortSignal, ExecutionTiming, RuntimeError};
use arknights_frame_ops::{Action, ClientSize, Timing};
use arknights_observe::clock::Observation;
use std::{io, time::Duration};

pub trait ClockBackend {
    /// The newest observation, or None until a capture is available. IDs never rewind.
    fn latest_sample(&self) -> io::Result<Option<Observation>>;
    /// Return the oldest retained observation beyond the watermark, or TimedOut.
    fn wait_sample_after(&self, watermark: u64, timeout: Duration) -> io::Result<Observation>;
    fn set_cost_recovery_required(&self, required: f64) -> io::Result<()>;
    fn reset_timer(&self) -> io::Result<()>;
}

pub trait InputBackend {
    fn execute_action(
        &mut self,
        action: Action,
        timing: Timing,
        abort: &AbortSignal,
    ) -> Result<ExecutionTiming, RuntimeError>;
    fn client_size(&self) -> Result<ClientSize, RuntimeError>;
}

#[cfg(windows)]
impl<C: arknights_observe::clock::FrameClock> ClockBackend for C {
    fn latest_sample(&self) -> io::Result<Option<Observation>> {
        arknights_observe::clock::FrameClock::latest_sample(self)
    }
    fn wait_sample_after(&self, watermark: u64, timeout: Duration) -> io::Result<Observation> {
        arknights_observe::clock::FrameClock::wait_sample_after(self, watermark, timeout)
    }
    fn set_cost_recovery_required(&self, required: f64) -> io::Result<()> {
        arknights_observe::clock::FrameClock::set_cost_recovery_required(self, required)
    }
    fn reset_timer(&self) -> io::Result<()> {
        arknights_observe::clock::FrameClock::reset_timer(self)
    }
}

#[cfg(windows)]
pub struct WindowsInput {
    pub pid: u32,
    pub bindings: arknights_frame_win32::Bindings,
}

#[cfg(windows)]
impl InputBackend for WindowsInput {
    fn execute_action(
        &mut self,
        action: Action,
        timing: Timing,
        abort: &AbortSignal,
    ) -> Result<ExecutionTiming, RuntimeError> {
        arknights_frame_win32::execute_timed_with_abort(
            self.pid,
            action,
            timing,
            self.bindings,
            abort,
        )
        .map_err(|e| {
            if abort.is_aborted() {
                RuntimeError::Aborted
            } else {
                RuntimeError::Input(e)
            }
        })
    }
    fn client_size(&self) -> Result<ClientSize, RuntimeError> {
        arknights_frame_win32::foreground_client_size(self.pid).map_err(RuntimeError::Input)
    }
}
