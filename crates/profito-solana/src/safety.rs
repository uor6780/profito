//! Anti-rug checks that cost nothing but a few read-only RPC calls, made before every buy:
//!  * mint authority (can the creator print more?) and freeze authority (can the creator lock your tokens?) from the mint account,
//!  * dangerous Token-2022 extensions (permanent delegate, transfer hook, big transfer fee...),
//!  * holder concentration from `getTokenLargestAccounts`, not counting pools / vaults / bonding curves (accounts owned by a
//!    program instead of a person's wallet) nor the burn address.
//!
//! Liquidity and pool age come from DexScreener and are checked by the buyer rules (`min_liquidity_usd`, `min_age_secs`).
//! The decision itself is a pure function (`evaluate`), tested without any network.
use crate::rpc::{Rpc, RpcError};
use async_trait::async_trait;
use profito_config::{AntiRugCfg, Config};
use profito_core::TokenSafety;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SYSTEM_PROGRAM: &str = "11111111111111111111111111111111";
const INCINERATOR: &str = "1nc1nerator11111111111111111111111111111111";
const CACHE_TTL: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, PartialEq)]
pub struct MintFacts {
    pub token_program: String,
    pub mint_authority: Option<String>,
    pub freeze_authority: Option<String>,
    pub supply: u128,
    pub risky_extensions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Holders {
    /// Biggest single real wallet, as a fraction of the supply.
    pub top1: f64,
    /// The ten biggest real wallets together.
    pub top10: f64,
}

/// From the `value` of a jsonParsed `getAccountInfo` on the mint.
pub fn parse_mint(v: &Value) -> Result<MintFacts, String> {
    if v.is_null() {
        return Err("La moneda no existe en la cadena".into());
    }
    let info = &v["data"]["parsed"]["info"];
    if v["data"]["parsed"]["type"].as_str() != Some("mint") || !info.is_object() {
        return Err("No es una moneda válida".into());
    }
    let auth = |k: &str| info[k].as_str().map(String::from);
    let mut risky = vec![];
    for e in info["extensions"].as_array().into_iter().flatten() {
        let name = e["extension"].as_str().unwrap_or("");
        match name {
            "permanentDelegate" | "transferHook" | "nonTransferable" | "defaultAccountState" | "pausableConfig" => risky.push(name.to_string()),
            "transferFeeConfig" => {
                let bps = |k: &str| e["state"][k]["transferFeeBasisPoints"].as_u64().unwrap_or(0);
                if bps("newerTransferFee").max(bps("olderTransferFee")) > 300 {
                    risky.push("transferFeeConfig".into());
                }
            }
            _ => {}
        }
    }
    Ok(MintFacts {
        token_program: v["owner"].as_str().unwrap_or("").to_string(),
        mint_authority: auth("mintAuthority"),
        freeze_authority: auth("freezeAuthority"),
        supply: info["supply"].as_str().and_then(|s| s.parse().ok()).ok_or("sin dato de suministro")?,
        risky_extensions: risky,
    })
}

/// `largest`: (token account, raw amount) top accounts; `owner_of`: wallet that owns each token account;
/// `owner_program`: the program that owns that wallet account (`None` = system program or missing = a person).
pub fn holder_shares(largest: &[(String, u128)], owner_of: &HashMap<String, String>, program_owned: &dyn Fn(&str) -> bool, supply: u128) -> Holders {
    if supply == 0 {
        return Holders { top1: 1.0, top10: 1.0 };
    }
    let mut real: Vec<u128> = largest
        .iter()
        .filter(|(acc, _)| match owner_of.get(acc) {
            Some(o) => o != INCINERATOR && o != SYSTEM_PROGRAM && !program_owned(o),
            None => true, // unknown owner: count it (conservative)
        })
        .map(|(_, a)| *a)
        .collect();
    real.sort_unstable_by(|a, b| b.cmp(a));
    let share = |x: u128| x as f64 / supply as f64;
    Holders { top1: real.first().map(|x| share(*x)).unwrap_or(0.0), top10: share(real.iter().take(10).sum()) }
}

fn pct(x: f64) -> String {
    format!("{:.0}", x * 100.0)
}

/// The decision. `holders` may be `None` only when the checks that need it are off.
pub fn evaluate(f: &MintFacts, h: Option<&Holders>, c: &AntiRugCfg) -> Result<(), String> {
    if c.require_no_mint_authority && f.mint_authority.is_some() {
        return Err("El creador aún puede emitir más monedas (autoridad de emisión activa)".into());
    }
    if c.require_no_freeze_authority && f.freeze_authority.is_some() {
        return Err("El creador puede congelar tus monedas (autoridad de congelación activa)".into());
    }
    if c.block_risky_extensions && !f.risky_extensions.is_empty() {
        return Err(format!("Extensiones de riesgo en la moneda ({})", f.risky_extensions.join(", ")));
    }
    if let Some(h) = h {
        if h.top1 > c.max_top_holder_pct {
            return Err(format!("Un solo wallet tiene el {} % de las monedas", pct(h.top1)));
        }
        if h.top10 > c.max_top10_pct {
            return Err(format!("Los 10 mayores wallets tienen el {} %", pct(h.top10)));
        }
    }
    Ok(())
}

type RpcProvider = Arc<dyn Fn() -> Rpc + Send + Sync>;

/// The real checker, on top of read-only RPC calls (with backoff on the free public node).
type CacheEntry = (Instant, MintFacts, Option<Holders>);

pub struct RpcTokenSafety {
    rpc: RpcProvider,
    cache: Mutex<HashMap<String, CacheEntry>>,
}
impl RpcTokenSafety {
    pub fn new(rpc: RpcProvider) -> Self {
        Self { rpc, cache: Mutex::new(HashMap::new()) }
    }

    async fn holders(&self, rpc: &Rpc, mint: &str, supply: u128) -> Result<Holders, RpcError> {
        let largest = rpc.largest_token_accounts(mint).await?;
        if largest.is_empty() {
            return Ok(Holders { top1: 0.0, top10: 0.0 });
        }
        let accs: Vec<String> = largest.iter().map(|(a, _)| a.clone()).collect();
        let parsed = rpc.multiple_accounts(&accs, true).await?;
        let mut owner_of: HashMap<String, String> = HashMap::new();
        for (a, v) in accs.iter().zip(parsed.iter()) {
            if let Some(o) = v["data"]["parsed"]["info"]["owner"].as_str() {
                owner_of.insert(a.clone(), o.to_string());
            }
        }
        let mut owners: Vec<String> = owner_of.values().cloned().collect();
        owners.sort();
        owners.dedup();
        let infos = rpc.multiple_accounts(&owners, false).await?;
        let program_owned: HashMap<String, bool> = owners.iter().zip(infos.iter()).map(|(o, v)| (o.clone(), v["owner"].as_str().is_some_and(|p| p != SYSTEM_PROGRAM))).collect();
        Ok(holder_shares(&largest, &owner_of, &|o| program_owned.get(o).copied().unwrap_or(false), supply))
    }

    async fn facts(&self, cfg: &AntiRugCfg, mint: &str) -> Result<(MintFacts, Option<Holders>), String> {
        let cached = self.cache.lock().unwrap_or_else(|e| e.into_inner()).get(mint).filter(|(t, _, _)| t.elapsed() < CACHE_TTL).cloned();
        let need_holders = cfg.max_top_holder_pct < 1.0 || cfg.max_top10_pct < 1.0;
        if let Some((_, f, h)) = &cached {
            if h.is_some() || !need_holders || evaluate(f, None, cfg).is_err() {
                return Ok((f.clone(), h.clone()));
            }
        }
        let rpc = (self.rpc)();
        let v = rpc.account_parsed(mint).await.map_err(|e| format!("rpc: {e}"))?;
        let facts = parse_mint(&v)?;
        // Cheap rejections first: no need to look at holders for a coin that already fails.
        let mut holders = None;
        if evaluate(&facts, None, cfg).is_ok() && need_holders {
            holders = Some(self.holders(&rpc, mint, facts.supply).await.map_err(|e| format!("rpc: {e}"))?);
        }
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).insert(mint.to_string(), (Instant::now(), facts.clone(), holders.clone()));
        Ok((facts, holders))
    }
}

#[async_trait]
impl TokenSafety for RpcTokenSafety {
    async fn check(&self, cfg: &Config, mint: &str) -> Result<(), String> {
        let c = &cfg.antirug;
        if !c.enabled {
            return Ok(());
        }
        match self.facts(c, mint).await {
            Ok((f, h)) => evaluate(&f, h.as_ref(), c),
            Err(e) if e.starts_with("rpc: ") => {
                tracing::warn!("anti-rug check for a coin failed: {e}");
                if c.fail_open { Ok(()) } else { Err("No pude comprobar el contrato de la moneda (red): no compro por seguridad".into()) }
            }
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn mint_json(mint_auth: Value, freeze: Value, ext: Value) -> Value {
        json!({"owner": "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA", "data": {"parsed": {"type": "mint", "info": {"mintAuthority": mint_auth, "freezeAuthority": freeze, "supply": "1000000000", "decimals": 6, "extensions": ext}}}})
    }

    #[test]
    fn authorities_decide() {
        let c = AntiRugCfg::default();
        let clean = parse_mint(&mint_json(Value::Null, Value::Null, json!([]))).unwrap();
        assert!(evaluate(&clean, None, &c).is_ok());
        let minty = parse_mint(&mint_json(json!("Creator1"), Value::Null, json!([]))).unwrap();
        assert!(evaluate(&minty, None, &c).unwrap_err().contains("emitir"));
        let freezy = parse_mint(&mint_json(Value::Null, json!("Creator1"), json!([]))).unwrap();
        assert!(evaluate(&freezy, None, &c).unwrap_err().contains("congelar"));
        // the user can relax a rule
        let lax = AntiRugCfg { require_no_freeze_authority: false, ..c.clone() };
        assert!(evaluate(&freezy, None, &lax).is_ok());
        assert!(parse_mint(&Value::Null).is_err());
        assert!(parse_mint(&json!({"data": {"parsed": {"type": "account", "info": {}}}})).is_err());
    }

    #[test]
    fn token_2022_traps_are_found() {
        let c = AntiRugCfg::default();
        let f = parse_mint(&mint_json(Value::Null, Value::Null, json!([{"extension": "permanentDelegate", "state": {"delegate": "X"}}, {"extension": "metadataPointer", "state": {}}]))).unwrap();
        assert_eq!(f.risky_extensions, vec!["permanentDelegate"]);
        assert!(evaluate(&f, None, &c).is_err());
        let small_fee = parse_mint(&mint_json(Value::Null, Value::Null, json!([{"extension": "transferFeeConfig", "state": {"newerTransferFee": {"transferFeeBasisPoints": 100}, "olderTransferFee": {"transferFeeBasisPoints": 100}}}]))).unwrap();
        assert!(small_fee.risky_extensions.is_empty());
        let big_fee = parse_mint(&mint_json(Value::Null, Value::Null, json!([{"extension": "transferFeeConfig", "state": {"newerTransferFee": {"transferFeeBasisPoints": 2500}, "olderTransferFee": {"transferFeeBasisPoints": 0}}}]))).unwrap();
        assert_eq!(big_fee.risky_extensions, vec!["transferFeeConfig"]);
    }

    #[test]
    fn pools_do_not_count_as_whales_but_people_do() {
        // supply 1000: pool holds 800 (owned by a program), a whale 300? (not possible: use 150), others small
        let largest: Vec<(String, u128)> = vec![("tPool".into(), 700), ("tWhale".into(), 150), ("tA".into(), 40), ("tBurn".into(), 60), ("tB".into(), 30)];
        let owner_of: HashMap<String, String> = [("tPool", "PoolAuthority"), ("tWhale", "Whale"), ("tA", "A"), ("tBurn", INCINERATOR), ("tB", "B")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let h = holder_shares(&largest, &owner_of, &|o| o == "PoolAuthority", 1000);
        assert!((h.top1 - 0.15).abs() < 1e-9 && (h.top10 - 0.22).abs() < 1e-9, "{h:?}");
        let c = AntiRugCfg::default();
        let f = MintFacts { token_program: String::new(), mint_authority: None, freeze_authority: None, supply: 1000, risky_extensions: vec![] };
        assert!(evaluate(&f, Some(&h), &c).is_ok());
        let whale = Holders { top1: 0.4, top10: 0.5 };
        assert!(evaluate(&f, Some(&whale), &c).unwrap_err().contains("40 %"));
        let cartel = Holders { top1: 0.1, top10: 0.8 };
        assert!(evaluate(&f, Some(&cartel), &c).unwrap_err().contains("10 mayores"));
        // without the pool exclusion the same coin would look 70 % concentrated
        let naive = holder_shares(&largest, &owner_of, &|_| false, 1000);
        assert!(naive.top1 > 0.6);
        assert_eq!(holder_shares(&largest, &owner_of, &|_| false, 0).top1, 1.0);
    }

    // ───── the whole check against a mock node ─────
    use axum::routing::post;
    use axum::{Json, Router};

    async fn node(Json(req): Json<Value>) -> Json<Value> {
        let m = req["method"].as_str().unwrap_or("");
        let result = match m {
            "getAccountInfo" => json!({"value": mint_json(Value::Null, Value::Null, json!([]))}),
            "getTokenLargestAccounts" => json!({"value": [{"address": "tPool", "amount": "700000000"}, {"address": "tA", "amount": "100000000"}, {"address": "tB", "amount": "50000000"}]}),
            "getMultipleAccounts" => {
                let addrs: Vec<String> = req["params"][0].as_array().unwrap().iter().map(|a| a.as_str().unwrap().to_string()).collect();
                let parsed = req["params"][1]["encoding"] == "jsonParsed";
                json!({"value": addrs.iter().map(|a| match (parsed, a.as_str()) {
                    (true, "tPool") => json!({"data": {"parsed": {"info": {"owner": "PoolPda"}}}}),
                    (true, "tA") => json!({"data": {"parsed": {"info": {"owner": "WalletA"}}}}),
                    (true, "tB") => json!({"data": {"parsed": {"info": {"owner": "WalletB"}}}}),
                    (false, "PoolPda") => json!({"owner": "SomeAmmProgram111111111111111111111111111111"}),
                    (false, _) => json!({"owner": SYSTEM_PROGRAM}),
                    _ => Value::Null,
                }).collect::<Vec<_>>()})
            }
            _ => Value::Null,
        };
        Json(json!({"jsonrpc": "2.0", "id": 1, "result": result}))
    }

    #[tokio::test]
    async fn the_full_check_ignores_the_pool_and_blocks_a_dominant_wallet() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, Router::new().route("/", post(node))).await.unwrap() });
        let u = url.clone();
        let s = RpcTokenSafety::new(Arc::new(move || Rpc::new(&u).unwrap()));
        let cfg = Config::default();
        // pool holds 70 %, two wallets 10 % and 5 %: fine
        assert_eq!(s.check(&cfg, "MINT").await, Ok(()));
        // tighten the rule: a wallet with 10 % is now too much (the cache keeps the facts, the rule is re-evaluated)
        let mut strict = Config::default();
        strict.antirug.max_top_holder_pct = 0.08;
        assert!(s.check(&strict, "MINT").await.unwrap_err().contains("10 %"));
        // disabled = always fine
        let mut off = Config::default();
        off.antirug.enabled = false;
        assert_eq!(s.check(&off, "WHATEVER").await, Ok(()));
        // node unreachable: fail closed by default, open if the user says so
        let dead = RpcTokenSafety::new(Arc::new(|| Rpc::new("http://127.0.0.1:1").unwrap().with_retry_base(Duration::from_millis(5))));
        assert!(dead.check(&cfg, "MINT2").await.unwrap_err().contains("no compro"));
        let mut open = Config::default();
        open.antirug.fail_open = true;
        assert_eq!(dead.check(&open, "MINT3").await, Ok(()));
    }
}
