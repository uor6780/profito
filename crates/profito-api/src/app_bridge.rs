//! The only link between the web UI and the desktop shell (Tauri). The page never gets Tauri's own IPC:
//! the shell tells the daemon "an update is ready" and the UI asks the daemon (same loopback API as everything
//! else) to install it or to change the "open at login" setting. In a plain browser / headless run it is inert.
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

type CmdHandler = Box<dyn Fn(AppCmd) + Send + Sync>;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct UpdateInfo {
    pub version: String,
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AppCmd {
    InstallUpdate,
    SetAutostart(bool),
}

pub struct AppBridge {
    pub desktop: bool,
    pub version: String,
    update: Mutex<Option<UpdateInfo>>,
    autostart: AtomicBool,
    on_cmd: Mutex<Option<CmdHandler>>,
}

impl AppBridge {
    /// Browser / headless: no shell behind it.
    pub fn none() -> Arc<AppBridge> {
        Arc::new(AppBridge { desktop: false, version: env!("CARGO_PKG_VERSION").into(), update: Mutex::new(None), autostart: AtomicBool::new(false), on_cmd: Mutex::new(None) })
    }
    /// The desktop shell, with its own version.
    pub fn desktop(version: &str) -> Arc<AppBridge> {
        Arc::new(AppBridge { desktop: true, version: version.into(), update: Mutex::new(None), autostart: AtomicBool::new(false), on_cmd: Mutex::new(None) })
    }
    pub fn on_command(&self, f: impl Fn(AppCmd) + Send + Sync + 'static) {
        *self.on_cmd.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
    }
    pub fn set_update(&self, u: Option<UpdateInfo>) {
        *self.update.lock().unwrap_or_else(|e| e.into_inner()) = u;
    }
    pub fn update(&self) -> Option<UpdateInfo> {
        self.update.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn set_autostart_state(&self, on: bool) {
        self.autostart.store(on, Ordering::Relaxed);
    }
    pub fn autostart(&self) -> bool {
        self.autostart.load(Ordering::Relaxed)
    }
    /// `false` when nobody listens (browser run): the UI shows the setting as unavailable.
    pub fn send(&self, c: AppCmd) -> bool {
        if let AppCmd::SetAutostart(on) = c {
            self.set_autostart_state(on);
        }
        match self.on_cmd.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            Some(f) => {
                f(c);
                true
            }
            None => false,
        }
    }
}
