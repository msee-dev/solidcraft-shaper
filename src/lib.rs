//! SolidCraft exporter plugin: SVG cut files for the Shaper Origin. See README.md.

pub mod geom;
pub mod path;
pub mod place;
pub mod sketch;
pub mod svg;

#[cfg(target_arch = "wasm32")]
mod plugin;
