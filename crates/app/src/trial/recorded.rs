//! The recorded lesson every way into a lesson opens until the teacher is real: its plan, the text
//! of its steps, its two questions, the teacher's replies to them and the printed page its text
//! reads. The same whatever the data folder holds.

/// The lesson's own title, whatever opened it.
pub(crate) const TITLE: &str = "Conditional probability";

/// The plan's steps.
pub(crate) const PLAN: [&str; 4] = ["What a positive test tells you", "Bayes' rule", "Base rates", "Practice"];

/// Step one: math in a line and on its own, source marks, code in four languages, and Chinese,
/// Japanese, Korean and an emoji.
pub(crate) const STEP_ONE: &str = include_str!("recorded/step-1.md");
pub(crate) const STEP_TWO: &str = include_str!("recorded/step-2.md");
/// The last step, written when "Continue" is pressed after the second question.
pub(crate) const STEP_FOUR: &str = include_str!("recorded/step-4.md");
/// The teacher's answer to a question asked in the box.
pub(crate) const ASK_REPLY: &str = include_str!("recorded/reply-ask.md");

/// The printed page step two shows, a piece of a slide, and where it comes from.
pub(crate) const PAGE: &[u8] = include_bytes!("recorded/page-12.png");
pub(crate) const PAGE_FILE: &str = "Week 6 slides.pdf";
pub(crate) const PAGE_NUMBER: &str = "page 12";

/// The first question: four choices, one right.
pub(crate) struct ChoiceQuestion {
	pub(crate) question: &'static str,
	pub(crate) choices: [&'static str; 4],
	pub(crate) right: usize,
}

pub(crate) const CHOICE: ChoiceQuestion = ChoiceQuestion {
	question: "A test is right 99% of the time, and 1% of people have the disease. You test positive. How likely is it that you have it?",
	choices: ["About 9%", "About 50%", "About 90%", "About 99%"],
	right: 1,
};

/// The second question, answered with math typed in the box.
pub(crate) struct TypedQuestion {
	pub(crate) question: &'static str,
	/// The answers it takes, as typed with spaces and dollar signs taken out.
	pub(crate) accepted: [&'static str; 4],
	/// The right answer, drawn under a wrong one.
	pub(crate) shown: &'static str,
}

pub(crate) const TYPED: TypedQuestion = TypedQuestion {
	question: "Write $P(D \\mid +)$ for this test as a fraction.",
	accepted: ["\\frac{1}{2}", "\\tfrac{1}{2}", "1/2", "0.5"],
	shown: "\\frac{1}{2}",
};

impl TypedQuestion {
	pub(crate) fn takes(&self, typed: &str) -> bool {
		let bare: String = typed.chars().filter(|c| !c.is_whitespace() && *c != '$').collect();
		self.accepted.contains(&bare.as_str())
	}
}

/// The teacher's reply to the first or the second question, right or not. The reply to the
/// first begins step three.
pub(crate) fn reply(second: bool, right: bool) -> &'static str {
	match (second, right) {
		(false, true) => include_str!("recorded/reply-1-right.md"),
		(false, false) => include_str!("recorded/reply-1-wrong.md"),
		(true, true) => include_str!("recorded/reply-2-right.md"),
		(true, false) => include_str!("recorded/reply-2-wrong.md"),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_typed_question_takes_a_half_written_any_of_four_ways() {
		for typed in ["\\frac{1}{2}", "$\\frac {1} {2}$", " 1/2 ", "0.5", "\\tfrac{1}{2}"] {
			assert!(TYPED.takes(typed), "{typed:?}");
		}
		for typed in ["\\frac{1}{3}", "50%", ""] {
			assert!(!TYPED.takes(typed), "{typed:?}");
		}
	}

	#[test]
	fn the_choices_sit_side_by_side_and_the_right_one_is_about_half() {
		assert!(CHOICE.choices.iter().all(|choice| choice.chars().count() <= 24));
		assert_eq!(CHOICE.choices[CHOICE.right], "About 50%");
	}
}
