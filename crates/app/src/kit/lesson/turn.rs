//! Inputs for the lesson foot composer (`TurnParts`) and the settled typed-answer plate shared by
//! the in-stream check card after submission.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Pixels, TestSupportExt as _, WeakEntity, Window, div, px};
use gs_core::session::turn_cause::DONT_KNOW;

use super::record::drawn;
use crate::derive::ideas::{ChatFact, IdeaFacts};
use crate::derive::lesson::{ANSWER_WAS, Verdict};
use crate::frame::Frame;
use crate::kit::pixel;
use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::pages::lesson::{Answer, Failed, LessonPage, Waits};
use crate::derive::lesson_box::BoxView;
use crate::records::agent_models::AgentModels;
use crate::writing::{TypedMath, WritingBox};

/// What the lesson foot composer is drawn from.
pub(crate) struct TurnParts<'a> {
	pub(crate) page: &'a Entity<LessonPage>,
	pub(crate) waits: &'a Waits,
	/// The last failed turn or refused input: its line, and what its Try again does.
	pub(crate) failure: Option<&'a Failed>,
	/// Active space color index for the bright key fill.
	pub(crate) space_color: Option<usize>,
	pub(crate) view: BoxView,
	pub(crate) writing: &'a Entity<WritingBox>,
	/// The lesson rests at its last topic's stop: the foot says so.
	pub(crate) at_end: bool,
	/// When what waits last changed.
	pub(crate) changed: Option<Moment>,
	/// Available content width for responsive controls.
	pub(crate) width: Pixels,
	/// The active agent's models and this lesson's current model and effort picks.
	pub(crate) agent_models: &'a AgentModels,
	pub(crate) current_model: Option<&'a str>,
	pub(crate) current_effort: Option<&'a str>,
	/// What Ideas aims at beside the chat, and the chat itself.
	pub(crate) ideas: (&'a Rc<IdeaFacts>, &'a ChatFact),
	pub(crate) frame: &'a WeakEntity<Frame>,
	/// A chat in no space: its foot asks for a space in place of the writing row.
	pub(crate) unsorted: bool,
}

/// A typed answer as it was sent, drawn on a notched well, with the verdict beside it once given
/// and, for a wrong one, the right answer drawn under it.
pub(super) fn typed_answer(answer: &Answer, verdict: Option<Verdict>, typed_right: Option<&TypedMath>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (one, two) = (cx.look().tokens.text.one, cx.look().tokens.text.two);
	// A formula scrolls sideways in its own box. Words give way and wrap beside what shares their line, and
	// words with math in them take all the room, which their math is fitted to.
	let mut answer_of = |typed: &TypedMath, name: &str| {
		let shown = drawn(typed, name, (Role::Talk, one, false), Vec::new(), window, cx);
		if typed.laid.is_some() {
			return shown;
		}
		let room = div().min_w_0().child(shown);
		let room = if typed.markdown.is_some() { room.flex_1() } else { room.flex_shrink_1() };
		room.into_any_element()
	};
	let given = match answer {
		Answer::Typed(typed) => answer_of(typed, "typed-answer"),
		_ => Words::new(DONT_KNOW, Role::Talk, two).named("lesson", "typed-answer").into_any_element(),
	};
	let right = verdict.filter(|verdict| !matches!(*verdict, Verdict::Right | Verdict::Skipped)).and(typed_right).map(|right| {
		let label = Words::new(ANSWER_WAS, Role::Talk, two).named("lesson", "typed-answer-was");
		h_flex().w_full().when(right.laid.is_none(), |row| row.items_start()).gap(px(8.)).child(label).child(answer_of(right, "typed-right"))
	});
	let tokens = &cx.look().tokens;
	let word = verdict.map(|verdict| {
		let color = match verdict {
			Verdict::Right => tokens.status.right,
			Verdict::Partial => tokens.status.soon,
			Verdict::Wrong => tokens.error_ink(),
			Verdict::DidntKnow | Verdict::Skipped => tokens.text.two,
		};
		Words::new(verdict.word(), Role::Key, color).named("lesson", "typed-verdict")
	});
	v_flex()
		.id(reg("lesson:typed-answer"))
		.relative()
		.w_full()
		.p(px(14.))
		.gap(px(14.))
		.child(pixel::notched_backdrop(tokens.surface.well, None))
		.child(h_flex().w_full().gap(px(12.)).child(given).children(word))
		.children(right)
		.test_support()
		.into_any_element()
}
