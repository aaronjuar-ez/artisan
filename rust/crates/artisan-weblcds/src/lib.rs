//! WebLCDs: serves a live roast-LCD web page and pushes updates to the
//! connected browsers over WebSocket.
//!
//! Port of `src/artisanlib/weblcds.py`. The page is served at the configured
//! index path, and clients receive JSON messages in the same format the Python
//! server sends, so the page and the Artisan clients stay compatible.

mod message;
mod page;
mod server;

pub use message::{Alert, LcdValues, update_web_lcds};
pub use page::render_page;
pub use server::{LcdStyle, WebLcdError, WebLcdServer};
