//! The Ask box and the Continue key Home and a space's page share, and what going on with a
//! lesson does.

use std::rc::Rc;

use gpui_kit::base::Selectable as _;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, Window, px};

use crate::derive::one_window::ContinueTarget;
use crate::frame::Frame;
use crate::kit::ask::writing::writing_row;
use crate::kit::ideas_card::ideas_card;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::words::{Role, Words};
use crate::kit::ctl;
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::ask::AskModel;

/// Maximum readable inner column width inside the elevated middle sheet (matches chat `MEASURE`).
pub(crate) const MIDDLE_MAX_W: f32 = 668.;

/// Renders the shared unified `AskPage` composer for One Window:
/// optional `Ideas` plate on bottom-left; Model picker + single
/// `Send` key on bottom-right.
pub(crate) fn one_window_composer(
	page: &'static str,
	ask_model: &AskModel,
	show_ideas: bool,
	framed: f32,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let ask_idea = ask_model.ask.clone();
	let askable = ask_model.health.askable;
	let on_idea = Rc::new(move |line: SharedString, _: &mut Window, cx: &mut App| {
		if askable {
			ask_idea.update(cx, |p, cx| p.send_line(line, cx));
		}
	});
	let ideas = show_ideas.then(|| ideas_card(page, ask_model.all_ideas.clone(), on_idea, window, cx));
	let row = writing_row(ask_model, ideas, framed, window, cx);
	match crate::look::quiet::setup_foot(ask_model, window, cx) {
		Some(setup) => v_flex().w_full().gap(px(10.)).child(setup).child(row).into_any_element(),
		None => row,
	}
}

/// The `Continue` / `Study` key of Home's resume strip. It is the lit tile while it is the page's
/// one bright key, and a plain tile once `quiet` is true, so `Send` or an open `Quick check` stays
/// the one bright key.
pub(crate) fn continue_action_key((page, thing, label): (&'static str, &'static str, &'static str), quiet: bool, compact: bool, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let size_key = |key: Key| if compact { key.small().px(px(12.)) } else { key.h(px(48.)).px(px(28.)) };
	let role = match (compact, quiet) {
		(true, true) => Role::Key,
		(true, false) => Role::MainKey,
		(false, _) => Role::Section,
	};
	let words = Words::new(label, role, tokens.text.one).named(page, thing);
	let words = if compact || quiet { words } else { words.medium() };
	size_key(Key::new(ctl(page, thing), KeyKind::Tile))
		.selected(!quiet)
		.aria_label(label)
		.child(words)
}

/// Goes on with what a space's lesson tile names.
pub(crate) fn run_continue_target(frame: &Entity<Frame>, target: &ContinueTarget, cx: &mut App) {
	match target {
		ContinueTarget::Lesson { chat_id } => {
			let id = chat_id.clone();
			frame.update(cx, |f, cx| f.go(Place::SavedLesson(id), cx));
		}
		ContinueTarget::Deadline { space_id, deadline_id, homework } => {
			let (sp, dl, hw) = (space_id.clone(), deadline_id.clone(), *homework);
			frame.update(cx, |f, cx| f.start_deadline_lesson(sp, dl, hw, cx));
		}
		ContinueTarget::Topic { space_id, topic_id } => {
			let (sp, tid) = (space_id.clone(), topic_id.clone());
			frame.update(cx, |f, cx| f.start_topics_lesson(Some(sp), vec![tid], cx));
		}
		ContinueTarget::PathTopic { space_id, topic_id } => {
			let (sp, tid) = (space_id.clone(), topic_id.clone());
			frame.update(cx, |f, cx| f.start_path_lesson(sp, tid, cx));
		}
	}
}
