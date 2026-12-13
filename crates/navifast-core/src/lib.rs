//! Core Navidrome client, audio playback, and application state for Navifast.
//!
//! Kept free of `rune` and `wgpu` so backend, audio, and controller tests
//! compile and link without the desktop renderer.

/// Wake callback matching `rune::Waker`.
pub type Waker = std::sync::Arc<dyn Fn() + Send + Sync>;

pub mod app;
pub mod autoscroll;
pub mod color;
pub mod credentials;
#[cfg(feature = "navidrome-demo")]
pub mod demo;
pub mod eq;
pub mod http;
pub mod i18n;
pub mod images;
pub mod limiter;
pub mod logging;
pub mod media;
#[cfg(target_os = "linux")]
#[path = "mpris.rs"]
pub mod media_controls;
#[cfg(not(target_os = "linux"))]
#[path = "media_native.rs"]
pub mod media_controls;
pub mod model;
pub mod navidrome;
pub mod opener;
pub mod paths;
pub mod player;
pub mod resample;
pub mod settings;
pub mod single_instance;
pub mod theme;
pub mod updates;
pub mod util;
pub mod vis;
pub mod window;
