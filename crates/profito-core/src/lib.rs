//! profito-core: shared types, the paper broker, risk rules and the `Hub` (state + event stream).
//! Nothing here touches the network or real money.

pub mod broker;
pub mod hub;
pub mod risk;
pub mod traits;
pub mod types;
pub mod usage;

pub use broker::{Broker, BrokerError, BuyOrder, Fill, Mode, PaperBroker, PaperExec, SellOrder, Urgency};
pub use hub::{Hub, PersistedState, Restored, Snapshot, Status};
pub use traits::{CalloutSource, MarketData, TokenSafety};
pub use usage::{Usage, UsageReport, UsageSink};
pub use types::*;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("market data: {0}")]
    Market(String),
    #[error("{0}")]
    Other(String),
}
pub type Result<T> = std::result::Result<T, Error>;
