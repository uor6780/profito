//! profito-agents: the buyer and the managers, as plug-in `Strategy` implementations, and the `Engine`
//! that runs them in parallel as separate tasks (paper mode: fills are simulated by profito-core).
//!
//! * Buyer (always exactly 1): reacts to callouts. The `Advisor` (Typesafe, or a deterministic rule) says
//!   yes/no; hard limits in `profito_core::risk` have the last word.
//! * Managers (1, then 2 once open volume passes a threshold): watch each coin and sell at take-profit,
//!   stop, trailing stop, timeout, or on the rug heuristic (`rules`).

pub mod advisor;
pub mod diversity;
pub mod engine;
pub mod rules;
pub mod strategy;

pub use advisor::{held_coin_event, Advisor, AiEvent, DynamicAdvisor, RuleAdvisor, TypesafeAdvisor, Verdict};
pub use diversity::{DiversifiedSource, Diversity};
pub use engine::{Engine, SellError};
pub use strategy::{Action, BuyerStrategy, ManagerStrategy, Order, Strategy};
