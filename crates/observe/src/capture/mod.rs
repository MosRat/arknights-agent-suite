use crate::analysis::scanner::PixelFormat;
use std::sync::Arc;
#[cfg(windows)]
pub mod wgc;
#[cfg(windows)]
mod window_find;

/// Packed bottom-up rows, shared by the analyzer and screenshot consumers.
#[derive(Clone)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<[u8]>,
    pub format: PixelFormat,
}
#[derive(Clone, Copy, Debug)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub client_left: i32,
    pub client_top: i32,
    pub width: u32,
    pub height: u32,
}
pub trait CaptureBackend: Send {
    fn connect(&mut self) -> Result<(), String>;
    fn capture_frame(&mut self) -> Result<CapturedFrame, String>;
    fn disconnect(&mut self);
    fn dimensions(&self) -> (u32, u32);
    /// Physical client coordinates, when the backend can locate the pointer.
    fn cursor_position(&self) -> Option<(i32, i32)> {
        None
    }
    fn window_info(&self) -> Option<WindowInfo>;
}
