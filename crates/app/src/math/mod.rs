//! LaTeX drawn the way KaTeX draws it. RaTeX lays a formula out in em, and gpui paints its glyphs
//! from the KaTeX fonts, its rules as quads and KaTeX's drawn shapes as paths.

#[cfg(test)]
mod corpus_test;
mod fonts;
mod formula;
mod layout;
mod paint;

pub(crate) use fonts::register;
pub(crate) use formula::{Formula, MATH_SCALE};
pub(crate) use layout::{Laid, Placement, lay_out};
