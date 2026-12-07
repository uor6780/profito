//! `LiveBroker`: real swaps through Jupiter, signed locally.
//!
//! Order of every swap: limits -> quote -> Jupiter builds the transaction -> signing guard (programs, SOL out,
//! priority fee, no token moves) -> **simulation** and a check that only OUR balances move as quoted -> sign ->
//! send -> confirm via RPC -> read the real balances. Nothing is signed before the guard and the simulation pass.
use crate::chain::{send_and_confirm, TxFail};
use crate::limits::*;
use crate::services::Services;
use async_trait::async_trait;
use profito_core::{Broker, BrokerError, BuyOrder, Fill, Mode, SellOrder, Urgency};
use profito_solana::{JupError, Priority, Rpc};
use profito_wallet::build::ata_address;
use profito_wallet::tx::{b58, pk};
use profito_wallet::Wallet;
use std::sync::Arc;
use std::time::Duration;

pub struct LiveBroker {
    svc: Arc<Services>,
}

struct Leg {
    mint: String,
    decimals: u8,
    /// Where the tokens are (sells) / will arrive (buys).
    account: String,
    before: u64,
}

fn blocked(msg: impl std::fmt::Display) -> BrokerError {
    BrokerError::Blocked(msg.to_string())
}
fn failed(msg: impl std::fmt::Display) -> BrokerError {
    BrokerError::Failed(msg.to_string())
}
fn net(e: impl std::fmt::Display) -> BrokerError {
    BrokerError::Failed(format!("Sin conexión con Solana: {e}"))
}

impl LiveBroker {
    pub fn new(svc: Arc<Services>) -> LiveBroker {
        LiveBroker { svc }
    }
    fn limits(&self) -> LiveLimits {
        LiveLimits::new(&self.svc.cfg.live)
    }
    fn wallet(&self) -> Result<Arc<Wallet>, BrokerError> {
        self.svc.wallet.require().map_err(|_| blocked("La wallet está bloqueada: desbloquéala para operar con dinero real"))
    }

    /// Mint program + decimals, and the wallet's token account and balance for it.
    async fn leg(&self, rpc: &Rpc, me: &Wallet, mint: &str) -> Result<Leg, BrokerError> {
        let (program, decimals) = rpc.mint_info(mint).await.map_err(net)?;
        let ata = b58(&ata_address(&me.pubkey(), &pk(mint).map_err(failed)?, &pk(&program).map_err(failed)?));
        let held = rpc.token_balance(&me.address(), mint).await.map_err(net)?;
        let (account, before) = match held {
            Some(t) => (t.address, t.amount_raw),
            None => (ata, 0),
        };
        Ok(Leg { mint: mint.to_string(), decimals, account, before })
    }

    /// The common path of buy and sell. `attempt` widens slippage on retries of a sale. Returns the signature.
    #[allow(clippy::too_many_arguments)]
    async fn swap(&self, rpc: &Rpc, me: &Wallet, side: Side, urgency: Urgency, attempt: u32, input: &Leg, output: &Leg, amount_raw: u64, check_impact: bool) -> Result<String, BrokerError> {
        let lim = self.limits();
        let slip = lim.slippage_bps(side, urgency, attempt);
        let quote = self.svc.jup.quote(&input.mint, &output.mint, amount_raw, slip).await.map_err(|e| match e {
            JupError::NoRoute(m) => failed(format!("Jupiter no encuentra ruta ({m})")),
            other => failed(other),
        })?;
        lim.check_quote(&quote, slip).map_err(blocked)?;
        if check_impact {
            lim.check_impact(quote.price_impact).map_err(blocked)?;
        }
        let built = self.svc.jup.swap(&quote, &me.address(), &Priority { level: self.svc.cfg.live.priority_level.clone(), max_lamports: self.svc.cfg.live.priority_fee_max_lamports }).await.map_err(failed)?;

        // 1. the guard, before any further work
        let pol = lim.policy();
        me.check_transaction(&built.tx, &pol).map_err(|e| blocked(format!("Bloqueada por seguridad: {e}")))?;

        // 2. simulate and compare the outcome with the quote (only our balances may move, as quoted)
        let sol_before = rpc.balance_lamports(&me.address()).await.map_err(net)?;
        let sim = rpc.simulate(&built.tx, &[me.address(), input.account.clone(), output.account.clone()]).await.map_err(net)?;
        if let Some(err) = &sim.err {
            return Err(failed(format!("La simulación falló, no se envía nada: {}", err.to_string().chars().take(140).collect::<String>())));
        }
        let before = Before { sol: sol_before, token_in: input.before, token_out: output.before };
        let after = After { sol: sim.lamports.first().copied().flatten(), token_in: sim.token_amounts.get(1).copied().flatten(), token_out: sim.token_amounts.get(2).copied().flatten() };
        lim.check_effects(&quote, &before, &after).map_err(|e| blocked(format!("Bloqueada por seguridad: {e}")))?;

        // 3. sign (the guard runs again inside) and send
        let signed = me.sign_transaction(&built.tx, &pol).map_err(|e| blocked(format!("Bloqueada por seguridad: {e}")))?;
        let timeout = Duration::from_secs(self.svc.cfg.live.confirm_timeout_secs);
        send_and_confirm(rpc, &signed.bytes, built.last_valid_block_height, timeout, self.svc.poll).await.map_err(|e: TxFail| failed(e))?;
        Ok(signed.signature)
    }

    /// Waits (briefly) for the RPC to show the new balance of `mint`; returns the raw amount.
    async fn settled(&self, rpc: &Rpc, owner: &str, mint: &str, was: u64) -> Option<u64> {
        let mut last = None;
        for _ in 0..8 {
            if let Ok(t) = rpc.token_balance(owner, mint).await {
                let now = t.map(|t| t.amount_raw).unwrap_or(0);
                last = Some(now);
                if now != was {
                    return Some(now);
                }
            }
            tokio::time::sleep(self.svc.poll.min(Duration::from_millis(800))).await;
        }
        last
    }
}

#[async_trait]
impl Broker for LiveBroker {
    fn mode(&self) -> Mode {
        Mode::Live
    }

    async fn buy(&self, o: &BuyOrder) -> Result<Fill, BrokerError> {
        let _g = self.svc.tx_lock.lock().await;
        let me = self.wallet()?;
        let rpc = self.svc.rpc();
        let lim = self.limits();
        let usd = lim.buy_usd(o.usd);
        let amount = usd_to_raw(usd);
        if amount == 0 {
            return Err(blocked("Importe demasiado pequeño"));
        }
        let sol = rpc.balance_lamports(&me.address()).await.map_err(net)?;
        lim.check_sol_to_buy(sol).map_err(blocked)?;
        let usdc = self.leg(&rpc, &me, USDC_MINT).await?;
        if usdc.before < amount {
            return Err(blocked(format!("USDC insuficiente en la wallet: hay {:.2} y la compra es de {:.2}", raw_to_usd(usdc.before), usd)));
        }
        let coin = self.leg(&rpc, &me, &o.coin.mint).await?;
        let sig = self.swap(&rpc, &me, Side::Buy, Urgency::Normal, 0, &usdc, &coin, amount, true).await?;
        let addr = me.address();
        let coin_after = self.settled(&rpc, &addr, &coin.mint, coin.before).await.unwrap_or(coin.before);
        let usdc_after = self.settled(&rpc, &addr, USDC_MINT, usdc.before).await.unwrap_or(usdc.before);
        let spent = if usdc_after < usdc.before { raw_to_usd(usdc.before - usdc_after) } else { usd };
        let got = coin_after.saturating_sub(coin.before);
        if got == 0 {
            // It confirmed but the balance has not shown up yet: book it from the balances we do know, never silently.
            tracing::warn!("buy {} confirmed but the token balance did not change yet", o.coin.symbol);
        }
        Ok(Fill { qty: raw_to_ui(got, coin.decimals), usd: spent, fee_usd: 0.0, tx: Some(sig), cash_after: Some(raw_to_usd(usdc_after)) })
    }

    async fn sell(&self, o: &SellOrder) -> Result<Fill, BrokerError> {
        let _g = self.svc.tx_lock.lock().await;
        let me = self.wallet()?;
        let rpc = self.svc.rpc();
        let lim = self.limits();
        let addr = me.address();
        let sol = rpc.balance_lamports(&addr).await.map_err(net)?;
        lim.check_sol_to_sell(sol).map_err(blocked)?;
        let mut last_err = failed("No se pudo vender");
        for attempt in 0..=self.svc.cfg.live.sell_retries {
            let coin = self.leg(&rpc, &me, &o.coin.mint).await?;
            if coin.before == 0 {
                // Nothing of this coin is in the wallet any more: close the books honestly at zero.
                let usdc = rpc.token_balance(&addr, USDC_MINT).await.map_err(net)?.map(|t| t.amount_raw).unwrap_or(0);
                return Ok(Fill { qty: 0.0, usd: 0.0, fee_usd: 0.0, tx: None, cash_after: Some(raw_to_usd(usdc)) });
            }
            let usdc = self.leg(&rpc, &me, USDC_MINT).await?;
            match self.swap(&rpc, &me, Side::Sell, o.urgency, attempt, &coin, &usdc, coin.before, false).await {
                Ok(sig) => {
                    let usdc_after = self.settled(&rpc, &addr, USDC_MINT, usdc.before).await.unwrap_or(usdc.before);
                    let got = usdc_after.saturating_sub(usdc.before);
                    return Ok(Fill { qty: raw_to_ui(coin.before, coin.decimals), usd: raw_to_usd(got), fee_usd: 0.0, tx: Some(sig), cash_after: Some(raw_to_usd(usdc_after)) });
                }
                Err(e @ BrokerError::Blocked(_)) => return Err(e),
                Err(e) => {
                    tracing::warn!("sell attempt {} for {} failed: {e}", attempt + 1, o.coin.symbol);
                    last_err = e;
                    tokio::time::sleep(self.svc.poll.min(Duration::from_millis(1500))).await;
                }
            }
        }
        Err(last_err)
    }
}
