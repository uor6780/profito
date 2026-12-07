//! Profito desktop: a Tauri 2 shell around the daemon, which runs **in this process** (same crates as the
//! `profito` binary). The window just shows the daemon's UI at http://127.0.0.1:<port>; there is no Tauri IPC
//! exposed to the page (updates and "open at login" travel through the daemon's own loopback API: `AppBridge`).
//!
//! * runs in the background: closing the window hides it; the tray icon has Open / Pause-Resume / Quit (in the app language)
//! * single instance (a second launch just shows the window)
//! * optional start at login (Advanced settings), started hidden with `--background`
//! * auto-update: Tauri updater against GitHub Releases `latest.json` (endpoint in tauri.conf.json)
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use profito_api::{AppBridge, AppCmd, UpdateInfo};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt as _};
use tauri_plugin_updater::UpdaterExt;

const MAIN: &str = "main";

/// Shared between the tray, the window and the daemon task.
struct Shell {
    /// Base URL of the daemon once it is listening.
    url: Mutex<Option<String>>,
    quitting: AtomicBool,
    stop: Arc<tokio::sync::Notify>,
    /// Signalled when the daemon has saved its state and returned.
    stopped: Arc<tokio::sync::Notify>,
    paused: AtomicBool,
    pending_update: Mutex<Option<tauri_plugin_updater::Update>>,
    bridge: Arc<AppBridge>,
    /// `ui/` folder (holds `i18n/<code>.json`) and the language the tray is shown in.
    ui: Mutex<Option<PathBuf>>,
    lang: Mutex<String>,
}

impl Shell {
    /// A tray text in the app language: the same `ui/i18n/<code>.json` files the page uses; English if missing.
    fn tr(&self, key: &str) -> String {
        let lang = self.lang.lock().map(|l| l.clone()).unwrap_or_default();
        let ui = self.ui.lock().ok().and_then(|u| u.clone());
        (|| -> Option<String> {
            if lang == "en" || !lang.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                return None;
            }
            let text = std::fs::read_to_string(ui?.join("i18n").join(format!("{lang}.json"))).ok()?;
            serde_json::from_str::<serde_json::Value>(&text).ok()?[key].as_str().map(String::from)
        })()
        .unwrap_or_else(|| key.to_string())
    }
    fn pause_label(&self, paused: bool) -> String {
        self.tr(if paused { "Resume agents" } else { "Pause agents" })
    }
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// First run: the bundled `profito.toml` / `callers.toml` are copied next to the user's data so they can be edited.
fn seed_config(app: &AppHandle) -> PathBuf {
    let dir = app.path().app_config_dir().unwrap_or_else(|_| PathBuf::from("."));
    let _ = std::fs::create_dir_all(&dir);
    let res = app.path().resource_dir().ok();
    for f in ["profito.toml", "callers.toml"] {
        let target = dir.join(f);
        if target.exists() {
            continue;
        }
        if let Some(src) = res.as_ref().map(|r| r.join(f)).filter(|p| p.is_file()).or_else(|| dev_file(f)) {
            let _ = std::fs::copy(src, &target);
        }
    }
    dir.join("profito.toml")
}

/// `cargo run` from a checkout: the files live two folders up.
fn dev_file(name: &str) -> Option<PathBuf> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(name);
    p.is_file().then_some(p)
}

fn find_ui(app: &AppHandle) -> Option<PathBuf> {
    let bundled = app.path().resource_dir().ok().map(|r| r.join("ui"));
    let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui");
    [bundled, Some(dev)].into_iter().flatten().find(|p| p.join("index.html").is_file())
}

fn create_window(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let background = std::env::args().any(|a| a == "--background");
    let shell = if cfg!(target_os = "macos") { "mac" } else { "other" };
    let b = WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()))
        .title("Profito")
        .inner_size(1280.0, 820.0)
        .min_inner_size(900.0, 600.0)
        .center()
        .visible(!background)
        .initialization_script(format!("document.documentElement.dataset.shell = '{shell}';"));
    // Window chrome as in design/v4.0-app: a 36 px bar of our own, with the real macOS traffic lights over it.
    #[cfg(target_os = "macos")]
    let b = b.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true).traffic_light_position(tauri::LogicalPosition::new(16.0, 18.0));
    b.build()
}

async fn daemon_call(shell: &Shell, path: &str) -> Option<reqwest::Response> {
    let url = shell.url.lock().ok()?.clone()?;
    reqwest::Client::new().post(format!("{url}{path}")).timeout(Duration::from_secs(5)).send().await.ok()
}

async fn daemon_paused(shell: &Shell) -> Option<bool> {
    let url = shell.url.lock().ok()?.clone()?;
    let v: serde_json::Value = reqwest::Client::new().get(format!("{url}/api/state")).timeout(Duration::from_secs(5)).send().await.ok()?.json().await.ok()?;
    v["status"]["paused"].as_bool()
}

async fn daemon_lang(shell: &Shell) -> Option<String> {
    let url = shell.url.lock().ok()?.clone()?;
    let v: serde_json::Value = reqwest::Client::new().get(format!("{url}/api/lang")).timeout(Duration::from_secs(5)).send().await.ok()?.json().await.ok()?;
    v["language"].as_str().map(String::from)
}

async fn check_update(app: AppHandle, shell: Arc<Shell>) {
    let Ok(updater) = app.updater() else { return };
    match updater.check().await {
        Ok(Some(u)) => {
            tracing::info!("update available: {}", u.version);
            shell.bridge.set_update(Some(UpdateInfo { version: u.version.clone(), notes: u.body.clone().unwrap_or_default() }));
            *shell.pending_update.lock().unwrap_or_else(|e| e.into_inner()) = Some(u);
        }
        Ok(None) => {}
        Err(e) => tracing::debug!("update check failed: {e}"),
    }
}

async fn install_update(app: AppHandle, shell: Arc<Shell>) {
    let Some(u) = shell.pending_update.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    match u.download_and_install(|_, _| {}, || {}).await {
        Ok(()) => {
            tracing::info!("update installed, restarting");
            // Let the daemon save its state first.
            shell.stop.notify_one();
            let _ = tokio::time::timeout(Duration::from_secs(3), shell.stopped.notified()).await;
            app.restart();
        }
        Err(e) => tracing::warn!("update failed: {e}"),
    }
}

fn quit(app: &AppHandle, shell: &Arc<Shell>) {
    shell.quitting.store(true, Ordering::SeqCst);
    shell.stop.notify_one();
    let (app, shell) = (app.clone(), shell.clone());
    tauri::async_runtime::spawn(async move {
        // The daemon saves trades, equity and settings before it returns.
        let _ = tokio::time::timeout(Duration::from_secs(4), shell.stopped.notified()).await;
        app.exit(0);
    });
}

fn main() {
    let logs = profito_server::init_logging();
    let stop = Arc::new(tokio::sync::Notify::new());
    let stopped = Arc::new(tokio::sync::Notify::new());
    let bridge = AppBridge::desktop(env!("CARGO_PKG_VERSION"));
    let shell = Arc::new(Shell { url: Mutex::new(None), quitting: AtomicBool::new(false), stop: stop.clone(), stopped: stopped.clone(), paused: AtomicBool::new(false), pending_update: Mutex::new(None), bridge: bridge.clone(), ui: Mutex::new(None), lang: Mutex::new("en".into()) });
    let shell_setup = shell.clone();
    let shell_run = shell.clone();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--background"])))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| {
            let handle = app.handle().clone();
            let shell = shell_setup;
            let win = create_window(&handle)?;

            // ── tray: Open · Pause/Resume · Quit (English until the daemon says otherwise) ──
            *shell.ui.lock().unwrap_or_else(|e| e.into_inner()) = find_ui(&handle);
            let open_i = MenuItem::with_id(app, "open", "Open Profito", true, None::<&str>)?;
            let pause_i = MenuItem::with_id(app, "pause", "Pause agents", true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open_i, &pause_i, &PredefinedMenuItem::separator(app)?, &quit_i])?;
            let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?;
            let sh = shell.clone();
            let pause_for_menu = pause_i.clone();
            TrayIconBuilder::with_id("tray")
                .icon_templated(icon)
                .tooltip("Profito")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, ev| match ev.id().as_ref() {
                    "open" => show_main(app),
                    "pause" => {
                        let (sh, item) = (sh.clone(), pause_for_menu.clone());
                        tauri::async_runtime::spawn(async move {
                            let now_paused = sh.paused.load(Ordering::Relaxed);
                            let path = if now_paused { "/api/resume" } else { "/api/pause" };
                            if daemon_call(&sh, path).await.is_some() {
                                sh.paused.store(!now_paused, Ordering::Relaxed);
                                let _ = item.set_text(sh.pause_label(!now_paused));
                            }
                        });
                    }
                    "quit" => quit(app, &sh),
                    _ => {}
                })
                .on_tray_icon_event(|tray, ev| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                        show_main(tray.app_handle());
                    }
                })
                .build(app)?;

            // keep the menu text right when the page (or a keyboard shortcut) pauses the agents
            // (and in the language picked in the app: the page and the tray read the same file)
            {
                let (sh, pause, open, quit) = (shell.clone(), pause_i.clone(), open_i.clone(), quit_i.clone());
                tauri::async_runtime::spawn(async move {
                    loop {
                        tokio::time::sleep(Duration::from_secs(3)).await;
                        if let Some(lang) = daemon_lang(&sh).await {
                            let changed = { let mut l = sh.lang.lock().unwrap_or_else(|e| e.into_inner()); let c = *l != lang; *l = lang; c };
                            if changed {
                                let _ = open.set_text(sh.tr("Open Profito"));
                                let _ = quit.set_text(sh.tr("Quit"));
                                let _ = pause.set_text(sh.pause_label(sh.paused.load(Ordering::Relaxed)));
                            }
                        }
                        if let Some(p) = daemon_paused(&sh).await {
                            if sh.paused.swap(p, Ordering::Relaxed) != p {
                                let _ = pause.set_text(sh.pause_label(p));
                            }
                        }
                    }
                });
            }

            // ── bridge: the page asks the daemon, the daemon asks us ──
            if let Ok(on) = handle.autolaunch().is_enabled() {
                bridge.set_autostart_state(on);
            }
            {
                let (h, sh) = (handle.clone(), shell.clone());
                bridge.on_command(move |c| match c {
                    AppCmd::SetAutostart(on) => {
                        let al = h.autolaunch();
                        let r = if on { al.enable() } else { al.disable() };
                        if let Err(e) = r {
                            tracing::warn!("open at login: {e}");
                        }
                    }
                    AppCmd::InstallUpdate => {
                        tauri::async_runtime::spawn(install_update(h.clone(), sh.clone()));
                    }
                });
            }
            {
                let (h, sh) = (handle.clone(), shell.clone());
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(20)).await;
                    loop {
                        check_update(h.clone(), sh.clone()).await;
                        tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
                    }
                });
            }

            // ── the daemon, in this process ──
            let config = seed_config(&handle);
            let mut args = profito_server::Args::new(config);
            args.headless = true; // this shell opens the window itself
            args.ui_dir = find_ui(&handle);
            args.shutdown = Some(stop.clone());
            args.bridge = bridge.clone();
            let (sh, h2, w2) = (shell.clone(), handle.clone(), win.clone());
            *args.on_ready.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(move |url| {
                *sh.url.lock().unwrap_or_else(|e| e.into_inner()) = Some(url.clone());
                let _ = h2.run_on_main_thread(move || {
                    if let Ok(u) = url.parse() {
                        let _ = w2.navigate(u);
                    }
                });
            }));
            let (win_err, stopped2, h3) = (win.clone(), stopped.clone(), handle.clone());
            tauri::async_runtime::spawn(async move {
                if let Err(e) = profito_server::run(args, logs).await {
                    tracing::error!("daemon stopped: {e:#}");
                    let msg = format!("Could not start Profito: {e}").replace('\\', "\\\\").replace('\'', "\\'").replace('\n', " ");
                    let _ = win_err.eval(format!("document.getElementById('m')&&(document.getElementById('m').textContent='{msg}')"));
                }
                stopped2.notify_waiters();
                stopped2.notify_one();
                let _ = h3; // the app keeps running so the error stays visible; Quit closes it
            });
            Ok(())
        })
        .on_window_event(move |window, ev| {
            // Closing the window keeps Profito running in the tray.
            if let WindowEvent::CloseRequested { api, .. } = ev {
                if !shell.quitting.load(Ordering::SeqCst) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building Profito");

    app.run(move |handle, ev| match ev {
        RunEvent::ExitRequested { api, code, .. } => {
            if code.is_none() && !shell_run.quitting.load(Ordering::SeqCst) {
                api.prevent_exit();
            }
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => show_main(handle),
        _ => {
            let _ = handle;
        }
    });
}
