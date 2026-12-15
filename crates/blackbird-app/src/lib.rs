//! Blackbird's desktop UI (GPUI + mkit). The binary is a thin `main.rs` over this library,
//! so views and models can be tested.

pub mod actions;
pub mod add_dialog;
pub mod assets;
pub mod connect_dialog;
pub mod crash;
pub mod desktop_entry;
pub mod detail;
pub mod geoip;
pub mod instance;
pub mod limits_dialog;
pub mod notify;
pub mod prompt;
pub mod remove_dialog;
pub mod settings;
pub mod shell;
pub mod state;
pub mod table;
pub mod theme;
pub mod tray;
pub mod tray_popover;
pub mod ui;

pub(crate) mod activity_ledger;

pub mod rss_feed;
