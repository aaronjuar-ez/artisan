//! Shared UI building blocks for Artisan's egui front ends: the Are.na-style
//! theme from `rust/DESIGN.md`, number/time formatting, and chart layout math.
//!
//! Screens live in their own crates and depend on this one, so they look the
//! same and can be developed independently of the `artisan-gui` app.

pub mod chart;
pub mod format;
pub mod theme;
