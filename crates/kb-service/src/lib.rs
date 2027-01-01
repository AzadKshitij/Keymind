//! The Keymind engine, hosted by the tray process.
//!
//! The tray process of the `keymind` program holds the model and the personal word list and answers requests over a local socket, so
//! suggestions keep working with no window open. Windows and other programs hold a [`Link`] to it.
//!
//! * [`proto`]: the messages
//! * [`engine`]: the loop that answers them
//! * [`server`]: the socket side (used by the tray process)
//! * [`link`]: the client side (used by windows)
//! * [`paths`]: where the files live
//! * [`autostart`]: start at login

pub mod autostart;
pub mod config;
pub mod engine;
pub mod host;
pub mod link;
pub mod paths;
pub mod proto;
pub mod server;
pub mod open;
pub mod theme;

pub use config::{Config, Model};
pub use host::{Host, HostOptions};
pub use link::{Link, RemoteOptions, Wake};
pub use proto::{Choice, Fixed, Job, Reply, Which};
