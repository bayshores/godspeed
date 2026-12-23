//! LaTeX drawn the way KaTeX draws it. RaTeX lays a formula out in em, and gpui paints its glyphs
//! from the KaTeX fonts, its rules as quads and KaTeX's drawn shapes as paths.

#[cfg(test)]
mod corpus_test;
mod fonts;
mod formula;
mod layout;
mod paint;

#[cfg(all(test, target_os = "macos"))]
pub(crate) use fonts::files as font_files;
pub(crate) use fonts::register;
pub(crate) use formula::{Formula, MATH_SCALE, on_its_own_line, sideways};
pub(crate) use layout::{Laid, Placement, lay_out};
