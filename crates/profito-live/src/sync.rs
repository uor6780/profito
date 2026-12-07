//! Keeps the hub's cash equal to the wallet's USDC, and notices deposits made from outside.
use crate::limits::{raw_to_usd, USDC_MINT};
use crate::services::Services;
use profito_core::{now_ms, Hub};
use profito_store::Movement;
use std::sync::Arc;
use std::time::Duration;

/// Money that moved by itself (deposit / outflow outside the bot) larger than this is recorded.
const MOVEMENT_THRESHOLD_USD: f64 = 1.0;

pub fn spawn_sync(svc: Arc<Services>, hub: Arc<Hub>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            if let Err(e) = sync_once(&svc, &hub).await {
                tracing::debug!("balance sync: {e}");
            }
            tokio::time::sleep(Duration::from_secs(15)).await;
        }
    })
}

/// Reads the wallet's USDC on chain and adopts it as the hub's cash.
pub async fn sync_once(svc: &Services, hub: &Hub) -> Result<(), String> {
    if svc.wallet.active().is_none() {
        return Ok(());
    }
    let _g = svc.tx_lock.lock().await; // never mid-trade
    let addr = svc.wallet.require().map_err(|e| e.to_string())?.address();
    let rpc = svc.rpc();
    let usdc = rpc.token_balance(&addr, USDC_MINT).await.map_err(|e| e.to_string())?.map(|t| t.amount_raw).unwrap_or(0);
    let now = raw_to_usd(usdc);
    let fresh = hub.is_fresh();
    let prev = hub.snapshot().status.cash;
    hub.sync_cash(now);
    let delta = now - prev;
    if !fresh && delta.abs() >= MOVEMENT_THRESHOLD_USD {
        let (title, sub) = if delta > 0.0 { ("Depósito", "USDC recibidos en tu wallet") } else { ("Salida", "USDC que salieron de tu wallet") };
        let _ = svc.store.add_movement("live", &Movement { id: 0, ts: now_ms(), kind: if delta > 0.0 { "dep" } else { "wd" }.into(), title: title.into(), sub: sub.into(), amount: delta, fee: 0.0, status: "ok".into(), sig: None });
        hub.adjust_baseline(delta);
    }
    Ok(())
}
