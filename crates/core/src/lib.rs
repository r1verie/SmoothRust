//! Everything the shell decides without asking Windows. All of it is unit-tested.
pub mod agents;
pub mod bar_clock;
pub mod bubble;
pub mod calc;
pub mod codes;
pub mod config;
pub mod date;
pub mod edit;
pub mod feeds;
pub mod gesture;
pub mod i18n;
pub mod ics;
pub mod layout;
pub mod looks;
pub mod quickadd;
pub mod refresh;
pub mod release;
pub mod run;
pub mod removal;
pub mod search;
pub mod start;
pub mod stash;
pub mod store;
pub mod tasks;
pub mod toast;
pub mod tray_menu;

pub use smooth_shapes::{color, geom, rect, Rect};

/// The one place the product name lives.
pub const APP: &str = "SmoothRust";
/// Its name for Windows: the folder of its settings, the task that starts it. Nobody sees it, and it stays what it was, as
/// settings, tasks and the shell that is set up on a computer go by it.
pub const KEPT: &str = "Smooth Desktop";
/// What it was called in the beginning.
pub const WAS: &str = "Smooth";
