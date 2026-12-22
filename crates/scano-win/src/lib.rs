//! Native Windows capture and zero-flicker Win32 selection overlay.
//!
//! Capture and DPI/monitor logic adapted from `just4pepsi/RustPin` (MIT).
//! All Win32 `unsafe` code is isolated inside this crate so `scano-app` and
//! `scano-platform` remain `#![forbid(unsafe_code)]`.

pub mod color;
pub mod geometry;

#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
pub mod overlay_host;
#[cfg(windows)]
pub mod selector;
