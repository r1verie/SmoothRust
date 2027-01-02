//! Everything the shell asks of Windows, one module per feature.
//!
//! Slow or blocking calls run on worker threads and report back through a `Post` closure.
//! Nothing here knows about the interface.
pub mod agents;
pub mod apps;
pub mod audio;
pub mod banners;
pub mod clipboard;
pub mod files;
pub mod gpu;
pub mod image;
pub mod keys;
pub mod everything;
pub mod layout;
pub mod media;
pub mod net;
pub mod notify;
pub mod power;
pub mod ran;
pub mod privacy;
pub mod refresh;
pub mod shell;
pub mod spare;
pub mod sqlite;
pub mod stats;
pub mod task;
pub mod taskbar;
pub mod touchpad;
pub mod tray;
pub mod util;
pub mod wallpaper;
pub mod web;
pub mod wins;

use std::sync::Arc;

/// How a worker thread reports back.
pub type Post<T> = Arc<dyn Fn(T) + Send + Sync>;

pub use windows::core::{Error, Result};
