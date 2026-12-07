//! Newline-delimited MCP over stdio. The transport never owns a game input backend.
mod audit;
pub mod auth;
pub mod http;
pub mod hud;
mod proxy;
pub use proxy::run_proxy;
mod base64;
mod catalog;
mod coverage;
mod error;
mod factory;
mod profile;
mod protocol;
mod tools;
use arknights_observe::intel::IntelProvider;
use arknights_runtime::AbortSignal;
pub use error::ToolError;
pub use factory::*;
use hud::{HudEvent, HudHandle};
use std::{
    io,
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[derive(Default)]
pub struct ServerOptions {
    pub read_only: bool,
    pub dry_run: bool,
    pub data_dir: Option<PathBuf>,
    pub gamedata_dir: Option<PathBuf>,
    pub profile_path: Option<PathBuf>,
    pub audit_log: Option<PathBuf>,
    pub hud: bool,
}
struct LiveSession<S: SessionHandle + ?Sized> {
    attachment: Attachment<S>,
    read_only: bool,
    data_dir: Option<PathBuf>,
}

#[derive(Default)]
struct Interrupt {
    active: Option<AbortSignal>,
    pending: usize,
    hud: HudHandle,
    abort_reason: Option<String>,
}
impl Interrupt {
    fn request(&mut self) {
        self.pending += 1;
        if let Some(signal) = &self.active {
            signal.abort();
        }
    }
    fn attach(&mut self, signal: AbortSignal) {
        // An abort may have arrived while this attachment was still queued.
        if self.pending > 0 {
            signal.abort();
        }
        self.active = Some(signal);
    }
}

pub struct Server<F, S: SessionHandle + ?Sized = dyn SessionHandle> {
    factory: F,
    options: ServerOptions,
    live: Option<LiveSession<S>>,
    intel: Option<IntelProvider>,
    profile: profile::ProfileStore,
    interrupt: Arc<Mutex<Interrupt>>,
    audit: audit::Audit,
    hud: HudHandle,
    hud_guard: Option<hud::HudGuard>,
}
impl<S: SessionHandle + ?Sized, F: SessionFactory<S>> Server<F, S> {
    pub fn new(factory: F, options: ServerOptions) -> io::Result<Self> {
        let audit = audit::Audit::open(options.audit_log.as_deref())?;
        let profile = profile::ProfileStore::resolve(options.profile_path.as_deref());
        Ok(Self {
            factory,
            options,
            live: None,
            intel: None,
            profile,
            interrupt: Default::default(),
            audit,
            hud: HudHandle::disabled(),
            hud_guard: None,
        })
    }

    /// Install a telemetry receiver before serving. The UI thread, if any, belongs to the server.
    pub fn set_hud(&mut self, hud: HudHandle) {
        self.hud_guard = None;
        self.interrupt.lock().unwrap().hud = hud.clone();
        self.hud = hud;
    }

    fn configure_hud(&mut self, transport: &str) {
        if self.options.hud && !self.hud.enabled() {
            let (handle, guard) = hud::spawn_hud();
            self.set_hud(handle);
            self.hud_guard = guard;
        }
        if self.hud.enabled() {
            self.hud.emit(HudEvent::ServerConfigured {
                transport: transport.into(),
                read_only: self.read_only(),
                dry_run: self.options.dry_run,
            });
        }
    }
}
