//! Navifast's internals, exposed so diagnostics and tests can reach them.

pub mod app;
#[doc(hidden)]
pub mod entrypoint;
pub mod ui;
pub mod util;

#[cfg(feature = "navidrome-demo")]
pub use navifast_core::demo;
pub use navifast_core::{
    autoscroll, color, credentials, eq, http, i18n, images, limiter, logging, media,
    media_controls, model, navidrome, opener, paths, player, resample, settings, single_instance,
    theme, updates, vis, window,
};
