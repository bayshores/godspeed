//! Writing an answer: the lesson's one box, with the math in what is typed drawn as it is typed,
//! draft file attachments (pictures and PDFs), and writing-row helpers.

pub(crate) mod attachments;
pub(crate) mod calc_engine;
mod calc_joins;
mod calc_latex;
pub(crate) mod calc_parse;
mod calc_piece;
mod calc_reach;
mod calc_tokens;
mod math_band;
mod plain_words;
pub(crate) mod row;
mod typed_tex;
mod writing_box;

use gpui_kit::SharedString;

pub(crate) use math_band::MathBand;
pub(crate) use writing_box::{BoxEvent, WritingBox, put_words};
use crate::math::{Laid, Placement, lay_out};

/// Math as the learner types it, laid out as the math band draws it: every sign drawn, and each
/// line on a row of its own. An empty source and plain words lay out nothing.
fn lay_out_typed(typed: &str) -> Option<Result<Laid, String>> {
	if plain_words::reads_as_words(typed) {
		return None;
	}
	let source = typed_tex::as_tex(typed);
	if source.is_empty() {
		return None;
	}
	// A command or a group that runs over a line break cannot be cut into rows.
	let rows = typed_tex::as_rows(&source).and_then(|rows| lay_out(&rows, Placement::Display).ok());
	Some(rows.map_or_else(|| lay_out(&source, Placement::Display), Ok))
}

/// A typed answer, laid out once when it is made, so no frame lays it out again. Two are the same
/// when their sources are.
#[derive(Clone, Debug)]
pub(crate) struct TypedMath {
	pub(crate) source: SharedString,
	/// None for plain words and for a source that cannot be drawn.
	pub(crate) laid: Option<Laid>,
	/// With nothing laid out, the words as Markdown when they have math to draw in them. With
	/// neither, the source shows as it was typed.
	pub(crate) markdown: Option<SharedString>,
}

impl TypedMath {
	/// The learner's own answer.
	pub(crate) fn new(source: SharedString) -> TypedMath {
		let laid = lay_out_typed(&source).and_then(Result::ok);
		let markdown = if laid.is_some() { None } else { plain_words::words_with_math(&source).map(SharedString::from) };
		TypedMath { source, laid, markdown }
	}

	/// The right answer to a typed question, as the teacher wrote it.
	pub(crate) fn right(source: SharedString) -> TypedMath {
		// The teacher's TeX may wrap one formula over lines, and TeX reads a line break as a space.
		let unwrapped = source.contains('\\').then(|| source.replace('\n', " "));
		let laid = lay_out_typed(unwrapped.as_deref().unwrap_or(&source)).and_then(Result::ok);
		let markdown = laid.is_none().then(|| source.clone());
		TypedMath { source, laid, markdown }
	}

	/// The learner's own code, which shows as it was typed.
	pub(crate) fn code(source: SharedString) -> TypedMath {
		TypedMath { source, laid: None, markdown: None }
	}

	/// The source when it is shown as it was typed.
	pub(crate) fn words(&self) -> Option<SharedString> {
		(self.laid.is_none() && self.markdown.is_none()).then(|| self.source.clone())
	}
}

impl PartialEq for TypedMath {
	fn eq(&self, other: &Self) -> bool {
		self.source == other.source
	}
}

impl Eq for TypedMath {}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_typed_formula_is_laid_out_and_words_show_as_typed() {
		for formula in [r"\frac{1}{3}", "x = 3", "P(A|B)", "2x+1", "O(n)", "x", "$x^2$"] {
			let typed = TypedMath::new(formula.into());
			assert!(typed.laid.is_some() && typed.markdown.is_none(), "{formula}");
		}
		for words in ["n log n", "sorted", "because the list is sorted", "$5", r"\frac{"] {
			let typed = TypedMath::new(words.into());
			assert!(typed.laid.is_none() && typed.markdown.is_none(), "{words}");
		}
	}

	#[test]
	fn math_inside_words_is_drawn_as_markdown() {
		let typed = TypedMath::new("it is $x^2$ because it doubles".into());
		assert!(typed.laid.is_none());
		assert_eq!(typed.markdown.as_deref(), Some("it is $x^2$ because it doubles"));
		let right = TypedMath::right("**sorted** by key".into());
		assert_eq!(right.markdown.as_deref(), Some("**sorted** by key"));
	}

	#[test]
	fn a_sentence_without_spaces_is_never_laid_out_as_one_formula() {
		let sentence = "因为它是排好的，所以更快。";
		assert_eq!(TypedMath::new(sentence.into()).words().as_deref(), Some(sentence));
		assert_eq!(TypedMath::right(sentence.into()).markdown.as_deref(), Some(sentence));
	}

	fn laid(typed: &str) -> Laid {
		lay_out_typed(typed).expect("a formula").expect("it lays out")
	}

	#[test]
	fn every_typed_sign_is_drawn() {
		let items = |typed: &str| laid(typed).items().len();
		assert_eq!(items("50%"), items("50") + 1);
		assert_eq!(items(r"50\%"), items("50%"));
		assert_eq!(items("~5"), items("5") + 1);
		assert_eq!(items("{1, 2}"), items("1, 2") + 2);
	}

	#[test]
	fn a_whole_typed_power_is_raised() {
		for (typed, tex) in [("x^10", "x^{10}"), ("10^-3", "10^{-3}"), ("2^(n+1)", "2^{(n+1)}")] {
			let (typed, tex) = (laid(typed), laid(tex));
			assert_eq!((typed.width(), typed.ascent()), (tex.width(), tex.ascent()));
		}
	}

	#[test]
	fn typed_lines_stand_on_rows_of_their_own() {
		let height = |laid: &Laid| laid.ascent() + laid.descent();
		let (one, two) = (laid("x = 3"), laid("x = 3\ny = 4"));
		assert!(height(&two) > 1.5 * height(&one), "{} beside {}", height(&two), height(&one));
		assert!(two.width() < 1.5 * one.width(), "{} beside {}", two.width(), one.width());
		assert_eq!(laid("\\frac{1}{\n2}").width(), laid(r"\frac{1}{2}").width(), "a formula that runs over a line break is still drawn");
	}

	#[test]
	fn the_teachers_tex_reads_a_line_break_as_a_space() {
		let right = |source: &'static str| TypedMath::right(source.into()).laid.expect("it lays out");
		let (wrapped, whole) = (right("\\frac{1}{2}\n+ x"), right(r"\frac{1}{2} + x"));
		assert_eq!((wrapped.width(), wrapped.ascent(), wrapped.descent()), (whole.width(), whole.ascent(), whole.descent()));
	}

	#[test]
	fn code_shows_as_code_and_never_as_math() {
		let right = TypedMath::right("`malloc`".into());
		assert!(right.laid.is_none());
		assert_eq!(right.markdown.as_deref(), Some("`malloc`"));
		assert_eq!(TypedMath::code("a, b = b, a".into()).words().as_deref(), Some("a, b = b, a"));
	}
}
