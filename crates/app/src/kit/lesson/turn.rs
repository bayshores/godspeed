//! Inputs for the lesson foot composer (`TurnParts`) and the settled typed-answer plate shared by
//! the in-stream check card after submission.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Pixels, SharedString, TestSupportExt as _, WeakEntity, px};
use gs_core::session::turn_cause::DONT_KNOW;
use gs_services::app::agent_models::Model;

use super::record::drawn;
use crate::derive::ideas::{ChatFact, IdeaFacts};
use crate::derive::lesson::Verdict;
use crate::frame::Frame;
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::pages::lesson::{Answer, LessonPage, Waits};
use crate::derive::lesson_box::BoxView;
use crate::writing::{TypedMath, WritingBox};

/// What the lesson foot composer is drawn from.
pub(crate) struct TurnParts<'a> {
	pub(crate) page: &'a Entity<LessonPage>,
	pub(crate) waits: &'a Waits,
	/// Error line from the last failed turn or refused input.
	pub(crate) failure: Option<&'a SharedString>,
	/// Active space color index for the bright key fill.
	pub(crate) space_color: Option<usize>,
	pub(crate) view: BoxView,
	pub(crate) writing: &'a Entity<WritingBox>,
	/// True when an in-stream `Block::Checkpoint` card already owns the `Continue` action.
	pub(crate) has_checkpoint: bool,
	/// When what waits last changed.
	pub(crate) changed: Option<Moment>,
	/// Available content width for responsive controls.
	pub(crate) width: Pixels,
	/// The active agent's models and this lesson's current model and effort picks.
	pub(crate) models: &'a [Model],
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
pub(super) fn typed_answer(answer: &Answer, verdict: Option<Verdict>, typed_right: Option<&TypedMath>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let given = match answer {
		Answer::Typed(source) => drawn(source, tokens.text.one),
		_ => Words::new(DONT_KNOW, Role::Talk, tokens.text.two).named("lesson", "typed-answer").into_any_element(),
	};
	let word = verdict.map(|verdict| {
		let color = match verdict {
			Verdict::Right => tokens.status.right,
			Verdict::Partial => tokens.status.soon,
			Verdict::Wrong => tokens.status.wrong,
			Verdict::DidntKnow | Verdict::Skipped => tokens.text.two,
		};
		Words::new(verdict.word(), Role::Key, color).named("lesson", "typed-verdict")
	});
	let right = verdict
		.filter(|verdict| !matches!(*verdict, Verdict::Right | Verdict::Skipped))
		.and(typed_right)
		.map(|right| h_flex().gap(px(8.)).child(PixelIcon::new(PixelGlyph::Check).color(tokens.status.right)).child(drawn(right, tokens.text.one)));
	v_flex()
		.id(reg("lesson:typed-answer"))
		.relative()
		.w_full()
		.p(px(14.))
		.gap(px(8.))
		.child(pixel::notched_backdrop(tokens.surface.well, None))
		.child(h_flex().gap(px(12.)).child(given).children(word))
		.children(right)
		.test_support()
		.into_any_element()
}
