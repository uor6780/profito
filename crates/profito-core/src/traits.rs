use crate::{Callout, Quote, Result};
use async_trait::async_trait;

/// Where prices come from. M1 ships DexScreener (free, no key) and a simulator;
/// Helius / Birdeye / on-chain pools plug in here later.
#[async_trait]
pub trait MarketData: Send + Sync {
    fn name(&self) -> &str;
    /// Current quotes for the given mints (missing mints are simply absent from the result).
    async fn quotes(&self, mints: &[String]) -> Result<Vec<Quote>>;
    /// A universe of currently tradable coins (used by simulated callouts).
    async fn discover(&self, limit: usize) -> Result<Vec<Quote>>;
}

/// Where "a big trader just bought X" comes from.
#[async_trait]
pub trait CalloutSource: Send {
    fn name(&self) -> &str;
    /// Waits until the next callout. `None` = the source is finished (a replay file ended).
    async fn next(&mut self) -> Option<Callout>;
}

/// Free on-chain checks of a coin before buying it (mint/freeze authority, holder concentration).
#[async_trait]
pub trait TokenSafety: Send + Sync {
    /// `Ok(())` = fine to buy; `Err(reason)` = do not buy (one line, shown in the feed).
    async fn check(&self, cfg: &profito_config::Config, mint: &str) -> std::result::Result<(), String>;
}
