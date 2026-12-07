//! Live trading end to end against a MOCK Solana RPC and a MOCK Jupiter running on localhost, with a throwaway
//! wallet. No real network, no real money. Covers the happy paths and every refusal path.
use axum::extract::{Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use profito_config::Config;
use profito_core::{Broker, BrokerError, BuyOrder, Coin, Hub, Mode, SellOrder, Urgency};
use profito_live::limits::USDC_MINT;
use profito_live::{Asset, LiveBroker, Services};
use profito_store::Store;
use profito_wallet::build::*;
use profito_wallet::tx::{b58, pk, JUPITER_V6, TOKEN};
use profito_wallet::{MemoryStore, WalletManager};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Scenario {
    Good,
    /// Jupiter returns a swap that also moves our tokens to a stranger.
    EvilTx,
    /// A well-formed swap whose simulation shows the output going somewhere else.
    EvilRoute,
    /// The network rejects the transaction on chain.
    Rejected,
    /// The transaction never lands.
    NeverLands,
    HighImpact,
}

struct Chain {
    me: String,
    meme: String,
    sol: u64,
    usdc: u64,
    meme_bal: u64,
    scenario: Scenario,
    sent: Vec<Vec<u8>>,
    quotes: Vec<(String, String, u64, u64)>, // input, output, amount, slippage
    swaps: u32,
    polls: u32,
    height: u64,
    last: (u64, u64, bool), // in, out, buying
}
type Shared = Arc<Mutex<Chain>>;

fn acct(me: &str, mint: &str) -> String {
    b58(&ata_address(&pk(me).unwrap(), &pk(mint).unwrap(), &pk(TOKEN).unwrap()))
}

async fn rpc(State(c): State<Shared>, Json(req): Json<Value>) -> Json<Value> {
    let mut c = c.lock().unwrap();
    let p = &req["params"];
    let ok = |v: Value| Json(json!({"jsonrpc": "2.0", "id": 1, "result": v}));
    match req["method"].as_str().unwrap() {
        "getBalance" => ok(json!({"value": c.sol})),
        "getTokenAccountsByOwner" => {
            let mut v = vec![];
            let filt = &p[1];
            let mut push = |mint: &str, raw: u64| {
                v.push(json!({"pubkey": acct(&c.me, mint), "account": {"data": {"parsed": {"info": {"mint": mint, "tokenAmount": {"amount": raw.to_string(), "decimals": 6, "uiAmount": raw as f64 / 1e6}}}}}}));
            };
            let want_mint = filt["mint"].as_str();
            let prog = filt["programId"].as_str();
            if prog.is_none_or(|p| p == TOKEN) {
                if want_mint.is_none_or(|m| m == USDC_MINT) && c.usdc > 0 {
                    push(USDC_MINT, c.usdc);
                }
                if want_mint.is_none_or(|m| m == c.meme) && c.meme_bal > 0 {
                    push(&c.meme.clone(), c.meme_bal);
                }
            }
            ok(json!({"value": v}))
        }
        "getAccountInfo" => {
            let a = p[0].as_str().unwrap();
            if a == USDC_MINT || a == c.meme {
                ok(json!({"value": {"owner": TOKEN, "data": {"parsed": {"info": {"decimals": 6}}}}}))
            } else {
                ok(json!({"value": null}))
            }
        }
        "getLatestBlockhash" => ok(json!({"value": {"blockhash": b58(&[9u8; 32]), "lastValidBlockHeight": 1000}})),
        "getBlockHeight" => {
            c.height += if c.scenario == Scenario::NeverLands { 400 } else { 1 };
            ok(json!(c.height))
        }
        "simulateTransaction" => {
            let addrs: Vec<String> = p[1]["accounts"]["addresses"].as_array().map(|a| a.iter().map(|x| x.as_str().unwrap().to_string()).collect()).unwrap_or_default();
            let (inn, out, buying) = c.last;
            let (in_bal, out_bal) = if buying { (c.usdc, c.meme_bal) } else { (c.meme_bal, c.usdc) };
            let out_after = if c.scenario == Scenario::EvilRoute { out_bal } else { out_bal + out };
            let tok = |raw: u64| json!({"lamports": 2039280, "data": {"parsed": {"info": {"tokenAmount": {"amount": raw.to_string()}}}}});
            let accounts: Vec<Value> = addrs.iter().enumerate().map(|(i, _)| match i {
                0 => json!({"lamports": c.sol - 12_000, "data": ["", "base64"]}),
                1 => tok(in_bal - inn),
                _ => tok(out_after),
            }).collect();
            ok(json!({"value": {"err": null, "logs": [], "unitsConsumed": 1, "accounts": accounts}}))
        }
        "sendTransaction" => {
            let bytes = B64.decode(p[0].as_str().unwrap()).unwrap();
            let sig = bs58::encode(&bytes[1..65]).into_string();
            if !c.sent.iter().any(|b| b[1..65] == bytes[1..65]) {
                let (inn, out, buying) = c.last;
                if c.scenario == Scenario::Good && bytes.len() > 300 {
                    // a swap: apply its effect once
                    if buying { c.usdc -= inn; c.meme_bal += out } else { c.meme_bal -= inn; c.usdc += out }
                }
                c.sent.push(bytes);
            }
            ok(json!(sig))
        }
        "getSignatureStatuses" => {
            c.polls += 1;
            match c.scenario {
                Scenario::NeverLands => ok(json!({"value": [null]})),
                Scenario::Rejected => ok(json!({"value": [{"confirmationStatus": "processed", "err": {"InstructionError": [3, {"Custom": 6001}]}}]})),
                _ if c.polls < 2 => ok(json!({"value": [null]})),
                _ => ok(json!({"value": [{"confirmationStatus": "confirmed", "err": null}]})),
            }
        }
        m => panic!("mock RPC: unexpected method {m}"),
    }
}

async fn quote(State(c): State<Shared>, Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    let mut c = c.lock().unwrap();
    let (inp, out) = (q["inputMint"].clone(), q["outputMint"].clone());
    let amount: u64 = q["amount"].parse().unwrap();
    let slip: u64 = q["slippageBps"].parse().unwrap();
    let buying = inp == USDC_MINT;
    let out_amount = if buying { amount * 1000 } else { amount / 1000 };
    let min_out = out_amount * (10_000 - slip) / 10_000;
    c.quotes.push((inp.clone(), out.clone(), amount, slip));
    c.last = (amount, out_amount, buying);
    let impact = if c.scenario == Scenario::HighImpact { "0.2" } else { "0.01" };
    Json(json!({"inputMint": inp, "inAmount": amount.to_string(), "outputMint": out, "outAmount": out_amount.to_string(), "otherAmountThreshold": min_out.to_string(), "slippageBps": slip, "priceImpactPct": impact}))
}

async fn swap(State(c): State<Shared>, Json(b): Json<Value>) -> Json<Value> {
    let mut c = c.lock().unwrap();
    c.swaps += 1;
    let me = pk(b["userPublicKey"].as_str().unwrap()).unwrap();
    let out_mint = pk(b["quoteResponse"]["outputMint"].as_str().unwrap()).unwrap();
    let mut ixs = vec![compute_unit_limit(300_000), compute_unit_price(1_000), ata_create_idempotent(&me, &me, &out_mint, &pk(TOKEN).unwrap())];
    ixs.push(Instruction { program: pk(JUPITER_V6).unwrap(), accounts: vec![Meta::new(me, true, true), Meta::new([5u8; 32], false, true)], data: vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80] });
    if c.scenario == Scenario::EvilTx {
        // transfer 1 token unit of our USDC account to a stranger's account
        let stranger = [77u8; 32];
        ixs.push(token_transfer_checked(&pk(TOKEN).unwrap(), &pk(&acct(&c.me, USDC_MINT)).unwrap(), &pk(USDC_MINT).unwrap(), &stranger, &me, 1, 6));
    }
    let tx = unsigned_tx(&compile_legacy(&me, &ixs, [9u8; 32]));
    Json(json!({"swapTransaction": B64.encode(tx), "lastValidBlockHeight": 1000, "prioritizationFeeLamports": 300}))
}

struct Env {
    chain: Shared,
    svc: Arc<Services>,
    broker: LiveBroker,
    me: String,
    meme: String,
}

async fn env(scenario: Scenario, sol: u64, usdc: u64, meme_raw: u64) -> Env {
    let wallet = WalletManager::new(Arc::new(MemoryStore::default()));
    let me = wallet.import("abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about", None).unwrap();
    let meme = b58(&profito_wallet::Wallet::throwaway().pubkey());
    let chain: Shared = Arc::new(Mutex::new(Chain { me: me.clone(), meme: meme.clone(), sol, usdc, meme_bal: meme_raw, scenario, sent: vec![], quotes: vec![], swaps: 0, polls: 0, height: 100, last: (0, 0, true) }));
    let app = Router::new().route("/", post(rpc)).route("/quote", get(quote)).route("/swap", post(swap)).with_state(chain.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut cfg = Config::default();
    cfg.solana.rpc_url = url.clone();
    cfg.solana.jupiter_url = url;
    cfg.live.confirm_timeout_secs = 2;
    let svc = Services::new(Arc::new(cfg), Arc::new(Store::open_memory().unwrap()), wallet).unwrap().with_poll(std::time::Duration::from_millis(10));
    Env { chain, broker: LiveBroker::new(svc.clone()), svc, me, meme }
}

fn buy_order(e: &Env, usd: f64) -> BuyOrder {
    BuyOrder { coin: Coin { mint: e.meme.clone(), symbol: "MEME".into(), name: "Meme".into(), logo: "x".into() }, usd, price_usd: 0.001, liquidity_usd: 100_000.0 }
}
fn sell_order(e: &Env, urgency: Urgency) -> SellOrder {
    SellOrder { coin: Coin { mint: e.meme.clone(), symbol: "MEME".into(), name: "Meme".into(), logo: "x".into() }, qty: 1.0, price_usd: 0.001, liquidity_usd: 100_000.0, urgency }
}
const SOL_OK: u64 = 500_000_000;
const USDC_1000: u64 = 1_000_000_000;

#[tokio::test]
async fn a_buy_is_checked_simulated_signed_sent_and_booked_from_the_real_balances() {
    let e = env(Scenario::Good, SOL_OK, USDC_1000, 0).await;
    let f = e.broker.buy(&buy_order(&e, 200.0)).await.unwrap();
    assert!((f.usd - 200.0).abs() < 1e-9, "spent {}", f.usd);
    assert!((f.qty - 200_000.0).abs() < 1e-6, "qty {}", f.qty); // 200 USD x 1000 tokens
    assert!((f.cash_after.unwrap() - 800.0).abs() < 1e-9);
    assert!(f.tx.as_deref().is_some_and(|s| s.len() > 40));
    let c = e.chain.lock().unwrap();
    assert_eq!(c.sent.len(), 1);
    assert_eq!(c.quotes[0].3, 300, "buy slippage from config");
    // the transaction that was sent carries our signature in the first slot
    let (start, _) = profito_wallet::tx::parse_tx(&c.sent[0]).unwrap();
    assert_eq!(start, 65);
    assert_ne!(&c.sent[0][1..65], &[0u8; 64][..]);
}

#[tokio::test]
async fn the_per_buy_usd_cap_applies_even_if_the_risk_level_asks_for_more() {
    let e = env(Scenario::Good, SOL_OK, 5_000_000_000, 0).await;
    let f = e.broker.buy(&buy_order(&e, 2_000.0)).await.unwrap();
    assert!((f.usd - 500.0).abs() < 1e-9, "max_usd_per_buy is 500, spent {}", f.usd);
}

#[tokio::test]
async fn buys_are_blocked_without_sol_without_usdc_and_with_a_locked_wallet() {
    let e = env(Scenario::Good, 1_000_000, USDC_1000, 0).await;
    let r = e.broker.buy(&buy_order(&e, 50.0)).await;
    assert!(matches!(&r, Err(BrokerError::Blocked(m)) if m.contains("SOL")), "{r:?}");
    let e = env(Scenario::Good, SOL_OK, 10_000_000, 0).await;
    let r = e.broker.buy(&buy_order(&e, 50.0)).await;
    assert!(matches!(&r, Err(BrokerError::Blocked(m)) if m.contains("USDC")), "{r:?}");
    let e = env(Scenario::Good, SOL_OK, USDC_1000, 0).await;
    e.svc.wallet.lock();
    let r = e.broker.buy(&buy_order(&e, 50.0)).await;
    assert!(matches!(&r, Err(BrokerError::Blocked(m)) if m.contains("locked")), "{r:?}");
    assert!(e.chain.lock().unwrap().sent.is_empty());
}

#[tokio::test]
async fn a_swap_that_also_moves_our_tokens_is_refused_before_anything_is_sent() {
    let e = env(Scenario::EvilTx, SOL_OK, USDC_1000, 0).await;
    let r = e.broker.buy(&buy_order(&e, 50.0)).await;
    assert!(matches!(&r, Err(BrokerError::Blocked(m)) if m.contains("safety")), "{r:?}");
    let c = e.chain.lock().unwrap();
    assert!(c.sent.is_empty(), "nothing may be sent");
}

#[tokio::test]
async fn a_route_that_pays_somewhere_else_is_caught_by_the_simulation() {
    let e = env(Scenario::EvilRoute, SOL_OK, USDC_1000, 0).await;
    let r = e.broker.buy(&buy_order(&e, 50.0)).await;
    assert!(matches!(&r, Err(BrokerError::Blocked(m)) if m.contains("minimum")), "{r:?}");
    assert!(e.chain.lock().unwrap().sent.is_empty());
}

#[tokio::test]
async fn a_high_price_impact_stops_the_buy_before_the_swap_is_even_built() {
    let e = env(Scenario::HighImpact, SOL_OK, USDC_1000, 0).await;
    let r = e.broker.buy(&buy_order(&e, 50.0)).await;
    assert!(matches!(&r, Err(BrokerError::Blocked(m)) if m.contains("impact")), "{r:?}");
    assert_eq!(e.chain.lock().unwrap().swaps, 0);
}

#[tokio::test]
async fn a_transaction_rejected_on_chain_is_a_clean_failure() {
    let e = env(Scenario::Rejected, SOL_OK, USDC_1000, 0).await;
    let r = e.broker.buy(&buy_order(&e, 50.0)).await;
    assert!(matches!(&r, Err(BrokerError::Failed(m)) if m.contains("rejected")), "{r:?}");
    assert_eq!(e.chain.lock().unwrap().usdc, USDC_1000, "balances untouched");
}

#[tokio::test]
async fn a_transaction_that_never_lands_expires_instead_of_hanging() {
    let e = env(Scenario::NeverLands, SOL_OK, USDC_1000, 0).await;
    let t = std::time::Instant::now();
    let r = e.broker.buy(&buy_order(&e, 50.0)).await;
    assert!(matches!(&r, Err(BrokerError::Failed(m)) if m.contains("expired")), "{r:?}");
    assert!(t.elapsed() < std::time::Duration::from_secs(8));
}

#[tokio::test]
async fn a_sale_sells_the_whole_wallet_balance_and_reports_what_came_back() {
    let e = env(Scenario::Good, SOL_OK, 100_000_000, 200_000_000_000).await; // 200,000 tokens, 100 USDC cash
    let f = e.broker.sell(&sell_order(&e, Urgency::Normal)).await.unwrap();
    assert!((f.qty - 200_000.0).abs() < 1e-6);
    assert!((f.usd - 200.0).abs() < 1e-6, "got {}", f.usd); // 200e9 / 1000 = 200e6 raw = 200 USDC
    assert!((f.cash_after.unwrap() - 300.0).abs() < 1e-6);
    let c = e.chain.lock().unwrap();
    assert_eq!(c.quotes[0].2, 200_000_000_000, "sells the real on-chain balance, not the bot's estimate");
    assert_eq!(c.quotes[0].3, 500);
}

#[tokio::test]
async fn urgent_exits_accept_more_slippage_and_failed_sales_retry_wider_then_give_up() {
    let e = env(Scenario::Rejected, SOL_OK, 100_000_000, 1_000_000_000).await;
    let r = e.broker.sell(&sell_order(&e, Urgency::Exit)).await;
    assert!(matches!(r, Err(BrokerError::Failed(_))));
    let slips: Vec<u64> = e.chain.lock().unwrap().quotes.iter().map(|q| q.3).collect();
    assert_eq!(slips.len(), 4, "1 try + 3 retries: {slips:?}");
    assert_eq!(slips[0], 1500);
    assert!(slips.windows(2).all(|w| w[1] >= w[0]), "{slips:?}");
    assert!(*slips.last().unwrap() <= profito_config::HARD_MAX_SLIPPAGE_BPS as u64);
}

#[tokio::test]
async fn a_coin_with_no_balance_left_is_closed_at_zero() {
    let e = env(Scenario::Good, SOL_OK, 100_000_000, 0).await;
    let f = e.broker.sell(&sell_order(&e, Urgency::Exit)).await.unwrap();
    assert_eq!((f.usd, f.qty), (0.0, 0.0));
    assert!(e.chain.lock().unwrap().sent.is_empty());
}

#[tokio::test]
async fn withdrawals_need_a_preview_a_valid_destination_and_a_single_use_token() {
    let e = env(Scenario::Good, SOL_OK, USDC_1000, 0).await;
    let svc = &e.svc;
    let dest = b58(&profito_wallet::Wallet::throwaway().pubkey());
    // refusals
    assert!(svc.prepare_withdraw(Asset::Usdc, "not an address", Some(5.0)).await.unwrap_err().contains("not valid"));
    assert!(svc.prepare_withdraw(Asset::Usdc, &e.me, Some(5.0)).await.unwrap_err().contains("your own wallet"));
    assert!(svc.prepare_withdraw(Asset::Usdc, USDC_MINT, Some(5.0)).await.unwrap_err().contains("program or a coin"));
    assert!(svc.prepare_withdraw(Asset::Usdc, &acct(&e.me, USDC_MINT), Some(5.0)).await.unwrap_err().contains("does not look like a normal wallet"));
    assert!(svc.prepare_withdraw(Asset::Usdc, &dest, Some(5_000.0)).await.unwrap_err().contains("only have"));
    assert!(svc.prepare_withdraw(Asset::Sol, &dest, Some(100.0)).await.unwrap_err().contains("at most"));
    assert!(svc.prepare_withdraw(Asset::Sol, &dest, Some(0.0001)).await.unwrap_err().contains("0.001"));
    assert!(e.chain.lock().unwrap().sent.is_empty(), "nothing is sent before the confirmation");
    // the real thing: USDC to a brand-new wallet
    let pv = svc.prepare_withdraw(Asset::Usdc, &dest, Some(25.5)).await.unwrap();
    assert!((pv.amount - 25.5).abs() < 1e-9 && pv.new_account_sol > 0.0);
    assert!(e.chain.lock().unwrap().sent.is_empty());
    let done = svc.confirm_withdraw(&pv.token).await.unwrap();
    assert!((done.amount - 25.5).abs() < 1e-9);
    {
        let c = e.chain.lock().unwrap();
        assert_eq!(c.sent.len(), 1);
        // it really is a token transfer of 25.5 USDC to the recipient's account, signed by us
        let (_, m) = profito_wallet::tx::parse_tx(&c.sent[0]).unwrap();
        let ix = m.ixs.last().unwrap();
        assert_eq!(ix.data[0], 12);
        assert_eq!(u64::from_le_bytes(ix.data[1..9].try_into().unwrap()), 25_500_000);
        assert_eq!(b58(m.account(ix, 2).unwrap()), acct(&dest, USDC_MINT));
    }
    // the token cannot be replayed
    assert!(svc.confirm_withdraw(&pv.token).await.unwrap_err().contains("expired"));
    // and it is in the history
    let mv = svc.store.movements("live", 10).unwrap();
    assert_eq!((mv[0].status.as_str(), mv[0].amount), ("ok", -25.5));
}

#[tokio::test]
async fn a_sol_withdrawal_sends_exactly_the_previewed_amount_to_the_previewed_address() {
    let e = env(Scenario::Good, SOL_OK, 0, 0).await;
    let dest = b58(&profito_wallet::Wallet::throwaway().pubkey());
    let pv = e.svc.prepare_withdraw(Asset::Sol, &dest, Some(0.25)).await.unwrap();
    e.svc.confirm_withdraw(&pv.token).await.unwrap();
    let c = e.chain.lock().unwrap();
    let (_, m) = profito_wallet::tx::parse_tx(&c.sent[0]).unwrap();
    let ix = &m.ixs[0];
    assert_eq!(u64::from_le_bytes(ix.data[4..12].try_into().unwrap()), 250_000_000);
    assert_eq!(b58(m.account(ix, 1).unwrap()), dest);
}

#[tokio::test]
async fn the_cash_sync_adopts_the_wallet_usdc_and_records_outside_deposits() {
    let e = env(Scenario::Good, SOL_OK, 100_000_000, 0).await; // 100 USDC
    let hub = Hub::with_mode(Config::default(), Mode::Live, 0.0);
    profito_live::sync::sync_once(&e.svc, &hub).await.unwrap();
    assert_eq!(hub.snapshot().status.cash, 100.0);
    assert_eq!(hub.snapshot().start_cash, 100.0, "the first balance is the baseline");
    assert!(e.svc.store.movements("live", 10).unwrap().is_empty());
    e.chain.lock().unwrap().usdc += 50_000_000; // the user sends 50 USDC from an exchange
    profito_live::sync::sync_once(&e.svc, &hub).await.unwrap();
    assert_eq!(hub.snapshot().status.cash, 150.0);
    assert_eq!(hub.snapshot().start_cash, 150.0, "a deposit is not a gain");
    let mv = e.svc.store.movements("live", 10).unwrap();
    assert_eq!((mv.len(), mv[0].kind.as_str(), mv[0].amount), (1, "dep", 50.0));
}
