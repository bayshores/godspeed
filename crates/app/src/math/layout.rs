//! A formula's LaTeX to its layout, before anything is drawn. Pure, so it runs wherever the text
//! is parsed, off the main thread.

use std::sync::Arc;

use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_types::display_item::{DisplayItem, DisplayList};
use ratex_types::math_style::MathStyle;

/// Where a formula sits, which decides how big its sums, integrals and fractions are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Placement {
	/// In a line of text, written `$...$`.
	Inline,
	/// On a line of its own, written `$$...$$`.
	Display,
}

/// A laid-out formula. Sizes are in em of the formula's font size; `y` grows downward from the top
/// of the formula's box, and the baseline lies `ascent` below the top.
#[derive(Clone, Debug)]
pub(crate) struct Laid(Arc<DisplayList>);

impl Laid {
	pub(crate) fn width(&self) -> f32 {
		self.0.width as f32
	}

	/// The height above the baseline.
	pub(crate) fn ascent(&self) -> f32 {
		self.0.height as f32
	}

	/// The depth below the baseline.
	pub(crate) fn descent(&self) -> f32 {
		self.0.depth as f32
	}

	pub(crate) fn items(&self) -> &[DisplayItem] {
		&self.0.items
	}
}

/// Lays `latex` out, or says why it cannot: the parser's message names what it stopped at.
pub(crate) fn lay_out(latex: &str, placement: Placement) -> Result<Laid, String> {
	let nodes = ratex_parser::parse(latex).map_err(|err| err.to_string())?;
	let style = match placement {
		Placement::Inline => MathStyle::Text,
		Placement::Display => MathStyle::Display,
	};
	let laid = layout(&nodes, &LayoutOptions { style, ..LayoutOptions::default() });
	// The teacher's text is not trusted: a short formula can ask for millions of drawing items.
	validate_layout(&laid)?;
	Ok(Laid(Arc::new(to_display_list(&laid))))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_fraction_has_its_numerator_above_the_baseline_and_its_denominator_below() {
		let laid = lay_out(r"\frac{a}{b}", Placement::Inline).unwrap();
		assert!(laid.ascent() > 0.5, "ascent {}", laid.ascent());
		assert!(laid.descent() > 0.2, "descent {}", laid.descent());
		assert!(!laid.items().is_empty());
	}

	#[test]
	fn a_sum_on_its_own_line_is_taller_than_the_same_sum_in_a_line_of_text() {
		let sum = r"\sum_{i=1}^{n} i";
		let display = lay_out(sum, Placement::Display).unwrap();
		let inline = lay_out(sum, Placement::Inline).unwrap();
		assert!(display.ascent() + display.descent() > inline.ascent() + inline.descent());
	}

	#[test]
	fn an_unknown_command_fails_with_its_name() {
		let why = lay_out(r"x + \notacommand{y}", Placement::Inline).unwrap_err();
		assert!(why.contains("notacommand"), "{why}");
	}
}
