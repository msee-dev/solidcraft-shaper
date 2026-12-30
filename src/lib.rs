//! SolidCraft plugins for the Shaper Origin: SVG cut files, and a cutter check. See README.md.

pub mod check;
pub mod geom;
pub mod path;
pub mod place;
pub mod sketch;
pub mod svg;

#[cfg(target_arch = "wasm32")]
mod host;
