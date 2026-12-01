//! Client-side logic for the artisan.plus cloud service, ported from `src/plus/`.
//!
//! The Python package mixes network code, GUI state and pure logic. This crate keeps
//! the pure logic and the network client, and takes application state as explicit
//! inputs. It has no Qt or GUI dependency. Each module names its Python source.
//!
//! * [`config`]: service URLs and tuning constants (`config.py`).
//! * [`connection`]: login, token handling, JSON requests (`connection.py`).
//! * [`account`]: local account numbers (`account.py`).
//! * [`util`]: value conversion helpers for records (`util.py`).
//! * [`roast`]: profile to roast record mapping and sync record hashing (`roast.py`).
//! * [`sync`]: sync register, sync record cache and server update rules (`sync.py`).
//! * [`queue`]: persistent upload outbox and retry rules (`queue.py`).
//! * [`blend`]: custom blend model (`blend.py`).
//! * [`stock`]: stock data model, labels and blend rendering (`stock.py`).
//! * [`schedule`]: scheduled item data model (`schedule.py`).
//! * [`weight`]: weight item model and weighing thresholds (`weight.py`).

pub mod account;
pub mod blend;
pub mod config;
pub mod connection;
pub mod error;
pub mod queue;
pub mod roast;
pub mod schedule;
pub mod stock;
pub mod sync;
pub(crate) mod py;
pub(crate) mod storage;
pub mod util;
pub mod weight;
#[cfg(test)]
pub(crate) mod testutil;

pub use error::PlusError;
