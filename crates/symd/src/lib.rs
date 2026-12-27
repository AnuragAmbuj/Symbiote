//! `symd` as a library: the workspace model, the pty layer, the terminal grid and
//! the Unix-socket server.
//!
//! The binary is a thin argument parser around [`server::run`]. Keeping the daemon
//! a library is what lets the state model be tested without a live process, and
//! lets an integration test drive a real socket the way the UI and the CLI do.

pub mod agent_history;
pub mod bus;
pub mod image_scan;
pub mod keyring;
pub mod keys;
pub mod model;
pub mod osc7501;
pub mod persist;
pub mod plugins;
pub mod pty;
pub mod server;
pub mod term;
pub mod themes;
