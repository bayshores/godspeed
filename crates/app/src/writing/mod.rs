//! Writing an answer: the lesson's one box, with the math in what is typed drawn as it is typed,
//! draft file attachments (pictures and PDFs), and writing-row helpers.

pub(crate) mod attachments;
pub(crate) mod calc_engine;
pub(crate) mod calc_parse;
mod math_band;
pub(crate) mod row;
mod writing_box;

use gpui_kit::SharedString;

pub(crate) use math_band::MathBand;
pub(crate) use writing_box::{BoxEvent, WritingBox};
use crate::math::{Laid, Placement, lay_out};

/// Math as the learner types it, laid out as the math band draws it: the dollar signs left out and
/// the ends trimmed. An empty source lays out nothing.
fn lay_out_typed(typed: &str) -> Option<Result<Laid, String>> {
	let source: String = typed.chars().filter(|c| *c != '$').collect();
	let source = source.trim();
	(!source.is_empty()).then(|| lay_out(source, Placement::Display))
}

/// A typed answer, laid out once when it is made, so no frame lays it out again. Two are the same
/// when their sources are.
#[derive(Clone, Debug)]
pub(crate) struct TypedMath {
	pub(crate) source: SharedString,
	/// None for a source that cannot be drawn, which then shows as it was typed.
	pub(crate) laid: Option<Laid>,
}

impl TypedMath {
	pub(crate) fn new(source: SharedString) -> TypedMath {
		let laid = lay_out_typed(&source).and_then(Result::ok);
		TypedMath { source, laid }
	}
}

impl PartialEq for TypedMath {
	fn eq(&self, other: &Self) -> bool {
		self.source == other.source
	}
}

impl Eq for TypedMath {}
