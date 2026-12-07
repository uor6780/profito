//! profito-solana: market data and callout sources.
//!
//! M1 market data: **DexScreener public API** (free, no key, ~300 req/min) behind the `MarketData` trait,
//! plus a `SimulatedMarket` that works offline. Helius / Birdeye / on-chain pool reads plug in later
//! by implementing the same trait.
//!
//! M1 callouts: `ReplayCalloutSource` (simulated or replayed from a file) and a `WalletTrackerSource` stub
//! M3 callouts: `WalletTracker` follows real wallets on-chain; `RpcTokenSafety` runs the free anti-rug checks.

pub mod callouts;
pub mod dexscreener;
pub mod jupiter;
pub mod rpc;
pub mod rng;
pub mod safety;
pub mod simulated;
pub mod swaps;
pub mod tracker;

pub use callouts::ReplayCalloutSource;
pub use safety::RpcTokenSafety;
pub use tracker::{Endpoints, WalletTracker};
pub use dexscreener::DexScreener;
pub use jupiter::{JupError, Jupiter, JupQuote, Priority, SwapBuilt};
pub use rpc::{Rpc, RpcError, SigStatus, SimResult, TokenAccount};
pub use simulated::SimulatedMarket;

/// Logo used when a token has no image (never initials).
pub const GENERIC_LOGO: &str = "vendor/logos/coin.svg";
