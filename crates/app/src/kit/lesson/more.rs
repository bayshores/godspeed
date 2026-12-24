//! Lesson More menu, Lesson stats pop-up card, and Skip/Discard/Move/Delete dialogs, all built on
//! Quiet's shared `kit::{menu, popup, dialog, choice}` components.

use std::rc::Rc;

use gpui_kit::base::Selectable;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, Pixels, SharedString, Window, div, px};

use super::foot::MOVE_TO_A_SPACE;
use crate::derive::lesson_dock::{lesson_size_label, pages_label, plan_cost_label};
use crate::kit::dialog::{self, AskFirst};
use crate::kit::keys;
use crate::kit::menu::{self, MenuEnd, MenuItem};
use crate::kit::move_lesson::{MoveActions, MoveLesson, move_lesson_dialog};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::popup;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::look::tokens::BAR_MORE_W;
use crate::pages::lesson::LessonPage;
use crate::pages::lesson_panels::LessonDialogKind;
use crate::records::lesson_panels::LessonStatsData;
use crate::records::spaces::Space;

/// Popup id for the Lesson More menu.
pub(crate) const LESSON_MORE_POPUP: &str = "lesson-more";
/// Popup id for the Lesson stats pop-up card anchored beside More.
pub(crate) const LESSON_STATS_POPUP: &str = "lesson-stats";

/// Invisible trigger with no width, so the Lesson stats pop-up card anchors next to More without
/// adding a duplicate keyboard Tab stop. It is as tall as More, so the card opens under that key.
#[derive(IntoElement)]
struct StatsAnchor {
	open: bool,
	height: Pixels,
}

impl Selectable for StatsAnchor {
	fn selected(mut self, selected: bool) -> Self {
		self.open = selected;
		self
	}

	fn is_selected(&self) -> bool {
		self.open
	}
}

impl popup::Trigger for StatsAnchor {}

impl RenderOnce for StatsAnchor {
	fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
		div().w(px(0.)).h(self.height)
	}
}

/// The compact vertical actions menu trigger sitting beside the lesson title in the lit Space tab,
/// plus the Lesson stats pop-up card that hangs beside it.
pub(crate) fn lesson_more(lesson: &Entity<LessonPage>, ink: gpui_kit::Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	let stats = lesson.read(cx).panels.stats.clone();
	let items = lesson_more_items(lesson, cx);
	let tokens = &cx.look().tokens;
	let height = tokens.size.bar_tile_h();
	let trigger = keys::Key::new(crate::kit::ctl("head", "more"), keys::KeyKind::Bar)
		.flex_none()
		.w(px(BAR_MORE_W))
		.h(height)
		.justify_center()
		.corner(tokens.radius.key)
		.tip("Lesson actions")
		.child(PixelIcon::new(PixelGlyph::More).rotate(90).color(ink));
	let more_menu = menu::hanging(LESSON_MORE_POPUP, trigger, Anchor::TopRight, items, window, cx);
	let stats_card = popup::hanging_card(LESSON_STATS_POPUP, StatsAnchor { open: false, height }, Anchor::TopRight, STATS_SIZE, move |_, _, cx| stats_body(&stats, cx), window, cx);
	h_flex()
		.flex_none()
		.items_center()
		.on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
		.child(more_menu)
		.child(stats_card)
		.into_any_element()
}

/// The compact actions menu trigger (`ctl:head:more`) inside the wide middle chat sheet header,
/// plus the floating Lesson stats pop-up card that anchors beside it.
pub(crate) fn lesson_sheet_more(lesson: &Entity<LessonPage>, window: &mut Window, cx: &mut App) -> AnyElement {
	let stats = lesson.read(cx).panels.stats.clone();
	let items = lesson_more_items(lesson, cx);
	let tokens = &cx.look().tokens;
	let height = tokens.size.key;
	let trigger = keys::Key::new(crate::kit::ctl("head", "more"), keys::KeyKind::Tile)
		.flex_none()
		.size(tokens.size.key)
		.justify_center()
		.tip("Lesson actions")
		.child(PixelIcon::new(PixelGlyph::More).rotate(90).color(tokens.text.two));
	let more_menu = menu::menu(LESSON_MORE_POPUP, trigger, Anchor::TopRight, items, window, cx);
	let stats_card = popup::card(LESSON_STATS_POPUP, StatsAnchor { open: false, height }, Anchor::TopRight, move |_, _, cx| stats_body(&stats, cx), window, cx);
	h_flex()
		.flex_none()
		.items_center()
		.on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
		.child(more_menu)
		.child(stats_card)
		.into_any_element()
}

pub(crate) fn lesson_more_items(lesson: &Entity<LessonPage>, cx: &App) -> Vec<MenuItem> {
	let (waiting_question, has_open_problem, unsorted, can_end_plan, stays) = {
		let state = lesson.read(cx);
		let can_end = !state.unsorted() && state.plan_running && !state.plan_steps.is_empty() && !state.has_problem_list();
		(state.waiting_question(), state.homework.open_problem.is_some(), state.unsorted(), can_end, state.homework.stays_with_deadline)
	};
	let mut items = Vec::new();
	items.push(MenuItem {
		id: "lesson-rename".into(),
		square: None,
		label: "Rename".into(),
		end: keys::hint("rename-session").map(MenuEnd::Key),
		danger: false,
		on_pick: Rc::new({
			let page = lesson.clone();
			move |window, cx| page.update(cx, |p, cx| p.start_rename(window, cx))
		}),
	});
	items.push(MenuItem {
		id: "lesson-export".into(),
		square: None,
		label: "Export as Markdown".into(),
		end: None,
		danger: false,
		on_pick: Rc::new({
			let page = lesson.clone();
			move |_, cx| page.update(cx, |p, cx| p.export_markdown(cx))
		}),
	});
	if !stays {
		let page = lesson.clone();
		items.push(MenuItem {
			id: "lesson-move".into(),
			square: None,
			label: if unsorted { MOVE_TO_A_SPACE } else { "Move to another space" }.into(),
			end: None,
			danger: false,
			on_pick: Rc::new(move |window, cx| {
				let current = page.read(cx).space.clone();
				page.update(cx, |p, cx| p.open_dialog(LessonDialogKind::MoveSpace { picked: current }, window, cx));
			}),
		});
	}
	items.push(MenuItem {
		id: "lesson-stats".into(),
		square: None,
		label: "Lesson stats".into(),
		end: None,
		danger: false,
		on_pick: Rc::new(|window, cx| {
			let _ = popup::open(LESSON_STATS_POPUP, window, cx);
		}),
	});
	if can_end_plan {
		let page = lesson.clone();
		items.push(MenuItem {
			id: "lesson-end-plan".into(),
			square: None,
			label: "End plan".into(),
			end: None,
			danger: false,
			on_pick: Rc::new(move |window, cx| page.update(cx, |p, cx| p.open_dialog(LessonDialogKind::EndPlan, window, cx))),
		});
	}
	// The two rows that throw work away sit together at the foot, where a stray pick is least likely.
	// A read-only chat keeps its problem.
	if !unsorted && !waiting_question && has_open_problem {
		let page = lesson.clone();
		items.push(MenuItem {
			id: "lesson-discard".into(),
			square: None,
			label: "Discard problem".into(),
			end: None,
			danger: true,
			on_pick: Rc::new(move |window, cx| page.update(cx, |p, cx| p.ask_discard_problem(window, cx))),
		});
	}
	items.push(MenuItem {
		id: "lesson-delete".into(),
		square: None,
		label: "Delete".into(),
		end: None,
		danger: true,
		on_pick: Rc::new({
			let page = lesson.clone();
			move |window, cx| page.update(cx, |p, cx| p.open_dialog(LessonDialogKind::DeleteLesson, window, cx))
		}),
	});
	items
}

/// Lesson stats' card: `w-[340px] px-4 py-3.5`.
const STATS_SIZE: popup::Size = popup::Size { width: px(340.), across: px(16.), down: px(14.) };

fn stats_body(stats: &LessonStatsData, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let size = lesson_size_label(stats.context_tokens, stats.summarize_at);
	let paid = plan_cost_label(&stats.providers);
	let coverage = if stats.extracting {
		Some("Updating graph notes…".to_owned())
	} else if stats.total_messages > 0 {
		Some(format!("{} of {} messages", stats.covered_count, stats.total_messages))
	} else {
		None
	};
	let threshold = stats.summarize_at.filter(|&n| n > 0.0).map(|limit| format!("Past {}, the earlier part is summarized.", pages_label(limit)));
	v_flex()
		.w_full()
		.gap(px(4.))
		.child(Words::new("Lesson stats", Role::Display, tokens.bar.ink).named("stats", "title"))
		.children(size.map(|val| stat_row("Lesson size", val, "size", cx)))
		.child(stat_row("Replies", stats.replies.to_string(), "replies", cx))
		.child(stat_row("Paid by", paid, "cost", cx))
		.children(coverage.map(|val| stat_row("Graph coverage", val, "coverage", cx)))
		.children(threshold.map(|line| Words::new(line, Role::Ui, tokens.bar.muted).named("stats", "threshold").wraps()))
		.into_any_element()
}

fn stat_row(label: &'static str, value: String, thing: &'static str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	h_flex()
		.w_full()
		.justify_between()
		.gap(px(8.))
		.py(px(7.))
		// The label is never cut; a long value wraps under itself instead, set to the right.
		.child(div().flex_none().child(Words::new(label, Role::Ui, tokens.bar.ink).named("stats", &format!("{thing}-label"))))
		.child(div().flex_1().min_w_0().text_right().child(Words::new(value, Role::Count, tokens.bar.muted).named("stats", thing).wraps()))
		.into_any_element()
}

/// Draws whichever lesson dialog (`SkipQuestion`, `DiscardProblem`, `EndPlan`, `MoveSpace`,
/// `DeleteLesson`) is currently open or leaving, dropping it once its leave finishes. `spaces` is
/// every space, closed ones too, for the move dialog.
pub(crate) fn lesson_dialog(lesson: &Entity<LessonPage>, spaces: &[Space], teacher: &str, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let gone = lesson.read(cx).panels.dialog.as_ref().is_some_and(|modal| modal.open.gone(window, cx));
	if gone {
		lesson.update(cx, |page, _| page.panels.dialog = None);
		return None;
	}
	let (title, current_space, busy_turn, gives_facts) = {
		let state = lesson.read(cx);
		(state.title.clone(), state.space.clone(), state.busy(), state.homework.gives_facts)
	};
	let mut modal = lesson.update(cx, |page, _| page.panels.dialog.take())?;
	// The question goes with the problem it asks about, when a reply ends that problem under it.
	if let LessonDialogKind::DiscardProblem { problem } = &modal.kind
		&& !modal.open.closing()
		&& !lesson.read(cx).is_open_problem(problem)
	{
		modal.open.close(window, cx);
	}
	let (busy, error) = (modal.busy, modal.error.clone());
	let cancel_page = lesson.clone();
	let confirm_page = lesson.clone();
	let cancel = move |window: &mut Window, cx: &mut App| cancel_page.update(cx, |p, cx| p.close_dialog(window, cx));
	let confirm = move |window: &mut Window, cx: &mut App| confirm_page.update(cx, |p, cx| p.confirm_dialog(window, cx));

	let rendered = match &modal.kind {
		LessonDialogKind::SkipQuestion => {
			let mut body = format!("{teacher} moves on without it.");
			if busy_turn {
				body.push_str(&format!(" {teacher}'s reply stops too."));
			}
			let ask = AskFirst { name: "lesson-skip", title: "Skip this question?".into(), body: body.into(), action: "Skip question".into(), danger: false, busy, error };
			dialog::ask_first(&modal.open, ask, cancel, confirm, window, cx)
		}
		LessonDialogKind::DiscardProblem { .. } => {
			let mut body = "The problem is dropped. No solution is revealed.".to_owned();
			if busy_turn {
				body.push_str(&format!(" {teacher}'s reply stops too."));
			}
			let ask = AskFirst { name: "lesson-discard", title: "Discard this problem?".into(), body: body.into(), action: "Discard problem".into(), danger: true, busy, error };
			dialog::ask_first(&modal.open, ask, cancel, confirm, window, cx)
		}
		LessonDialogKind::EndPlan => {
			let ask = AskFirst {
				name: "lesson-end-plan",
				title: "End this study plan?".into(),
				body: "This switches to free chat. You can resume the plan anytime.".into(),
				action: "End plan".into(),
				danger: false,
				busy,
				error,
			};
			dialog::ask_first(&modal.open, ask, cancel, confirm, window, cx)
		}
		LessonDialogKind::DeleteLesson => {
			let body: SharedString = format!("Delete \"{title}\"? Any facts it added stay in the Graph. This cannot be undone.").into();
			let ask = AskFirst { name: "lesson-delete", title: "Delete lesson?".into(), body, action: "Delete".into(), danger: true, busy, error };
			dialog::ask_first(&modal.open, ask, cancel, confirm, window, cx)
		}
		LessonDialogKind::MoveSpace { picked } => {
			let pick_page = lesson.clone();
			let view = MoveLesson { open: &modal.open, title, gives_facts, spaces, from: current_space, target: picked.clone(), busy, error };
			let acts = MoveActions {
				pick: Rc::new(move |target, _, cx| pick_page.update(cx, |p, cx| p.set_move_target(target, cx))),
				cancel: Rc::new(cancel),
				confirm: Rc::new(confirm),
			};
			move_lesson_dialog(view, acts, window, cx)
		}
	};
	lesson.update(cx, |page, _| {
		if page.panels.dialog.is_none() {
			page.panels.dialog = Some(modal);
		}
	});
	Some(rendered)
}
