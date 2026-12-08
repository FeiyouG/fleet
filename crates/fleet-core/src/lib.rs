//! fleet-core: collectors, joiner, status rules and commands behind the `fleet` TUI.
//! No terminal code lives here; every type in [`model`] is `Serialize`, so any frontend
//! (the ratatui TUI, `fleet status --json`, a future `fleet serve`) renders the same data.

pub mod address;
pub mod agents;
pub mod cmd;
pub mod config;
pub mod credentials;
pub mod filter;
pub mod hosts;
pub mod join;
pub mod lists;
pub mod machines;
pub mod model;
pub mod procs;
pub mod registry;
pub mod reviews;
pub mod server;
pub mod slug;
pub mod snapshot;
pub mod status;
pub mod taskview;
pub mod tmux;
pub mod views;
pub mod worktrees;

pub use config::Config;
pub use model::Fleet;
pub use snapshot::Engine;
