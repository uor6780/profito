//! Profito for Android (and any Tauri mobile target): the same web UI as the desktop app, in its "remote" layout.
//!
//! Nothing runs inside this app except the page: it pairs with your computer (or your VPS) by the pairing link / QR and then
//! sends signed requests to it. There is no daemon, no wallet and no key here, and no Profito server in between.
//! "Local agents on the phone" is deliberately not part of this build: Android stops background apps and a bot that sleeps
//! cannot watch your coins (see docs/REMOTO.md).
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default().run(tauri::generate_context!()).expect("error while running Profito");
}
