//! "Retirar": send SOL or USDC from the wallet to an address the user typed. Two steps, so the user always sees
//! the exact amount and destination before anything is signed: `prepare_withdraw` (checks, returns a one-time
//! token) and `confirm_withdraw` (builds, guards, signs, sends, confirms).
use crate::chain::send_and_confirm;
use crate::limits::{raw_to_usd, usd_to_raw, USDC_MINT};
use crate::services::Services;
use profito_store::Movement;
use profito_wallet::build::{ata_address, build_sol_send, build_token_send, TokenSend};
use profito_wallet::tx::{b58, is_on_curve, pk, ATA, COMPUTE_BUDGET, JUPITER_V6, SYSTEM, TOKEN, TOKEN_2022, WSOL};
use profito_wallet::{Pubkey, SignPolicy};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

const NETWORK_FEE_LAMPORTS: u64 = 5_000;
/// Smallest balance a system account may keep (0 data bytes) without being closed.
const RENT_EXEMPT_MIN_LAMPORTS: u64 = 890_880;
const ATA_RENT_LAMPORTS: u64 = 2_039_280;
const PREPARED_TTL: Duration = Duration::from_secs(180);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Asset {
    Sol,
    Usdc,
}

#[derive(Debug, Clone)]
pub struct Prepared {
    asset: Asset,
    to: Pubkey,
    amount_raw: u64,
    created: Instant,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub token: String,
    pub asset: Asset,
    pub to: String,
    pub amount: f64,
    /// Network fee (SOL) and, when the recipient has no USDC account yet, the one-time rent paid by you (SOL).
    pub fee_sol: f64,
    pub new_account_sol: f64,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Done {
    pub signature: String,
    pub asset: Asset,
    pub amount: f64,
}

fn never_send_to() -> Vec<Pubkey> {
    [SYSTEM, TOKEN, TOKEN_2022, ATA, COMPUTE_BUDGET, JUPITER_V6, WSOL, USDC_MINT].iter().filter_map(|s| pk(s).ok()).collect()
}

fn token_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    // Not a secret: it only ties the confirm call to the preview the user saw.
    let n = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("wd-{n:x}")
}

impl Services {
    /// Validates the request against the real balances and stores it for `confirm_withdraw`.
    pub async fn prepare_withdraw(&self, asset: Asset, to: &str, amount: Option<f64>) -> Result<Preview, String> {
        let me = self.wallet.require().map_err(|_| "Desbloquea la wallet primero".to_string())?;
        let dest = pk(to).map_err(|_| "Esa dirección no es válida. Debe ser una dirección de Solana.".to_string())?;
        if dest == me.pubkey() {
            return Err("Esa es la dirección de tu propia wallet.".into());
        }
        if never_send_to().contains(&dest) {
            return Err("Esa dirección es de un programa o de una moneda, no de una wallet: el dinero se perdería.".into());
        }
        if !is_on_curve(&dest) {
            return Err("Esa dirección no parece una wallet normal (puede ser una cuenta de tokens o de un programa). Usa la dirección de la wallet de destino.".into());
        }
        let rpc = self.rpc();
        let owner = rpc.account_owner(to.trim()).await.map_err(|e| e.to_string())?;
        if let Some(o) = &owner {
            if o != SYSTEM {
                return Err("Esa dirección es una cuenta de un programa, no una wallet: el dinero podría perderse.".into());
            }
        }
        let bal = self.balances(true).await?;
        let mut warning = None;
        let (amount_raw, ui, new_account_sol) = match asset {
            Asset::Sol => {
                let max = bal.sol_lamports.saturating_sub(NETWORK_FEE_LAMPORTS);
                let raw = match amount {
                    None => max,
                    Some(v) if v > 0.0 => (v * 1e9).round() as u64,
                    _ => return Err("Indica un importe mayor que cero.".into()),
                };
                if raw == 0 || raw > max {
                    return Err(format!("Solo puedes enviar hasta {:.5} SOL (el resto paga la comisión de red).", max as f64 / 1e9));
                }
                let left = bal.sol_lamports - raw - NETWORK_FEE_LAMPORTS;
                if left != 0 && left < RENT_EXEMPT_MIN_LAMPORTS {
                    return Err("Quedaría menos del mínimo que Solana exige en una cuenta. Envía todo el SOL o deja al menos 0,001 SOL.".into());
                }
                if owner.is_none() && raw < RENT_EXEMPT_MIN_LAMPORTS {
                    return Err("La dirección de destino es nueva: Solana exige enviarle al menos 0,001 SOL.".into());
                }
                if left < 10_000_000 {
                    warning = Some("Te quedará muy poco SOL: los agentes lo necesitan para pagar comisiones de red.".to_string());
                }
                (raw, raw as f64 / 1e9, 0.0)
            }
            Asset::Usdc => {
                let raw = match amount {
                    None => bal.usdc_raw,
                    Some(v) if v > 0.0 => usd_to_raw(v),
                    _ => return Err("Indica un importe mayor que cero.".into()),
                };
                if raw == 0 || raw > bal.usdc_raw {
                    return Err(format!("Solo tienes {:.2} USDC en la wallet.", bal.usdc));
                }
                let dest_ata = b58(&ata_address(&dest, &pk(USDC_MINT).map_err(|e| e.to_string())?, &pk(TOKEN).map_err(|e| e.to_string())?));
                let missing = !rpc.account_exists(&dest_ata).await.map_err(|e| e.to_string())?;
                let need = NETWORK_FEE_LAMPORTS + if missing { ATA_RENT_LAMPORTS } else { 0 } + 100_000;
                if bal.sol_lamports < need {
                    return Err(format!("Falta SOL para la comisión de red: hacen falta ≈ {:.4} SOL y hay {:.4}.", need as f64 / 1e9, bal.sol));
                }
                (raw, raw_to_usd(raw), if missing { ATA_RENT_LAMPORTS as f64 / 1e9 } else { 0.0 })
            }
        };
        let token = token_id();
        let mut map = self.prepared.lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, p| p.created.elapsed() < PREPARED_TTL);
        map.insert(token.clone(), Prepared { asset, to: dest, amount_raw, created: Instant::now() });
        Ok(Preview { token, asset, to: to.trim().to_string(), amount: ui, fee_sol: NETWORK_FEE_LAMPORTS as f64 / 1e9, new_account_sol, warning })
    }

    /// Signs and sends what `prepare_withdraw` showed. A token can be used once.
    pub async fn confirm_withdraw(&self, token: &str) -> Result<Done, String> {
        self.confirm_withdraw_then(token, |_| {}).await
    }

    /// Same, and runs `after` on success while the chain lock is still held (the caller updates its books there,
    /// so the periodic balance sync cannot mistake our own withdrawal for an outside movement).
    pub async fn confirm_withdraw_then(&self, token: &str, after: impl FnOnce(&Done)) -> Result<Done, String> {
        let prep = {
            let mut map = self.prepared.lock().unwrap_or_else(|e| e.into_inner());
            map.remove(token).filter(|p| p.created.elapsed() < PREPARED_TTL)
        }
        .ok_or_else(|| "Esta confirmación caducó. Vuelve a empezar.".to_string())?;
        let me = self.wallet.require().map_err(|_| "Desbloquea la wallet primero".to_string())?;
        let _g = self.tx_lock.lock().await;
        let rpc = self.rpc();
        let (blockhash, last_valid) = rpc.latest_blockhash().await.map_err(|e| e.to_string())?;
        let (tx, pol, ui) = match prep.asset {
            Asset::Sol => (build_sol_send(&me.pubkey(), &prep.to, prep.amount_raw, blockhash), SignPolicy::withdraw(prep.amount_raw, Some(prep.to), vec![]), prep.amount_raw as f64 / 1e9),
            Asset::Usdc => {
                let (mint, tp) = (pk(USDC_MINT).map_err(|e| e.to_string())?, pk(TOKEN).map_err(|e| e.to_string())?);
                let (tx, dst) = build_token_send(&TokenSend { owner: &me.pubkey(), to_wallet: &prep.to, mint: &mint, token_program: &tp, amount_raw: prep.amount_raw, decimals: 6, blockhash, priority_micro_lamports: 0 }).map_err(|e| e.to_string())?;
                (tx, SignPolicy::withdraw(ATA_RENT_LAMPORTS + 500_000, None, vec![dst]), raw_to_usd(prep.amount_raw))
            }
        };
        let signed = me.sign_transaction(&tx, &pol).map_err(|e| format!("Bloqueado por seguridad: {e}"))?;
        let (title, sub, amt) = match prep.asset {
            Asset::Sol => ("Retirada".to_string(), format!("{ui:.4} SOL a {}", short(&prep.to)), 0.0),
            Asset::Usdc => ("Retirada".to_string(), format!("USDC a {}", short(&prep.to)), -ui),
        };
        let mid = self.store.add_movement("live", &Movement { id: 0, ts: profito_core::now_ms(), kind: "wd".into(), title, sub, amount: amt, fee: NETWORK_FEE_LAMPORTS as f64 / 1e9, status: "pending".into(), sig: Some(signed.signature.clone()) }).ok();
        let r = send_and_confirm(&rpc, &signed.bytes, last_valid, Duration::from_secs(self.cfg.live.confirm_timeout_secs), self.poll).await;
        self.forget_cache();
        match r {
            Ok(sig) => {
                if let Some(id) = mid {
                    let _ = self.store.set_movement_status(id, "ok", Some(&sig));
                }
                let done = Done { signature: sig, asset: prep.asset, amount: ui };
                after(&done);
                Ok(done)
            }
            Err(e) => {
                if let Some(id) = mid {
                    let _ = self.store.set_movement_status(id, "fail", None);
                }
                Err(e.to_string())
            }
        }
    }
}

fn short(p: &Pubkey) -> String {
    let s = b58(p);
    format!("{}…{}", &s[..4], &s[s.len() - 4..])
}
