//! profito-live: real-money trading (milestone M2).
//!
//! * `limits`   the hard limits as pure functions (slippage, price impact, SOL reserve, simulated effects)
//! * `broker`   `LiveBroker`: Jupiter quote + swap, guard, simulate, sign locally, send, confirm via RPC
//! * `money`    "Retirar": prepare / confirm a SOL or USDC transfer
//! * `sync`     cash = wallet USDC; deposits noticed
//! * `services` shared config, database, wallet, RPC
//!
//! Live mode is OFF by default; it is switched on only from the app, after an explicit confirmation.

pub mod broker;
pub mod chain;
pub mod limits;
pub mod money;
pub mod services;
pub mod sync;

pub use broker::LiveBroker;
pub use money::{Asset, Done, Preview};
pub use services::{Balances, Services};
