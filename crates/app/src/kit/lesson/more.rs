//! Lesson More menu, Lesson stats pop-up card, and Skip/Discard/Move/Delete dialogs, all built on
//! Quiet's shared `kit::{menu, popup, dialog, choice}` components.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, SharedString, Window, div, px};

use crate::derive::lesson_dock::{lesson_size_label, pages_label, plan_cost_label};
use crate::kit::choice::{ChoiceOption, SelectSpec, select};
use crate::kit::dialog::{self, AskFirst, CANCEL, Card};
use crate::kit::keys;
use crate::kit::menu::{self, MenuItem, MenuLead};
use crate::kit::popup;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::lesson::{LessonPage, Waits};
use crate::pages::lesson_panels::LessonDialogKind;
use crate::records::lesson_panels::LessonStatsData;
use crate::records::spaces::Space;

/// Popup id for the Lesson More menu.
pub(crate) const LESSON_MORE_POPUP: &str = "lesson-more";
/// Popup id for the Lesson stats pop-up card anchored beside More.
pub(crate) const LESSON_STATS_POPUP: &str = "lesson-stats";

/// Zero-size invisible trigger so the Lesson stats pop-up card anchors next to More without adding
/// a duplicate keyboard Tab stop.
#[derive(IntoElement)]
struct StatsAnchor {
	open: bool,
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

impl RenderOnce for StatsAnchor {
	fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
		div().w(px(0.)).h(px(1.))
	}
}

/// Renders the More button (anchored `kit::menu::menu`) and its companion Lesson stats pop-up card.
pub(crate) fn lesson_more(lesson: &Entity<LessonPage>, window: &mut Window, cx: &mut App) -> AnyElement {
	let stats = lesson.read(cx).panels.stats.clone();
	let items = lesson_more_items(lesson, cx);
	let bar = cx.look().tokens.bar;
	let open = popup::is_shown(LESSON_MORE_POPUP, cx);
	let mut trigger = keys::Key::new(crate::kit::ctl("head", "more"), keys::KeyKind::Bar)
		.h(px(44.))
		.px(px(10.))
		.corner(px(0.))
		.selected(open)
		.child(Words::new("More", Role::Ui, if open { bar.fill } else { bar.ink }).named("head", "more"));
	if open {
		trigger = trigger.fill(bar.ink);
	}
	let more_menu = menu::menu(LESSON_MORE_POPUP, trigger, Anchor::TopRight, items, window, cx);
	let stats_card = popup::card(LESSON_STATS_POPUP, StatsAnchor { open: false }, Anchor::TopRight, move |_, _, cx| stats_body(&stats, cx), window, cx);
	h_flex().flex_none().items_center().child(more_menu).child(stats_card).into_any_element()
}

fn lesson_more_items(lesson: &Entity<LessonPage>, cx: &App) -> Vec<MenuItem> {
	let (waiting_question, has_open_problem) = {
		let state = lesson.read(cx);
		let waiting_question = matches!(&state.waits, Waits::Asking(asking) if asking.sent.is_none());
		(waiting_question, state.homework.open_problem.is_some())
	};
	let mut items = Vec::new();
	if waiting_question {
		let page = lesson.clone();
		items.push(MenuItem {
			id: "lesson-skip".into(),
			lead: MenuLead::Icon(IconName::ArrowRight),
			label: "Skip question".into(),
			hint: None,
			tip: None,
			danger: false,
			on_pick: Rc::new(move |window, cx| page.update(cx, |p, cx| p.open_dialog(LessonDialogKind::SkipQuestion, window, cx))),
		});
	} else if has_open_problem {
		let page = lesson.clone();
		items.push(MenuItem {
			id: "lesson-discard".into(),
			lead: MenuLead::Icon(IconName::Close),
			label: "Discard problem".into(),
			hint: None,
			tip: None,
			danger: true,
			on_pick: Rc::new(move |window, cx| page.update(cx, |p, cx| p.open_dialog(LessonDialogKind::DiscardProblem, window, cx))),
		});
	}
	items.push(MenuItem {
		id: "lesson-rename".into(),
		lead: MenuLead::Icon(IconName::File),
		label: "Rename".into(),
		hint: Some("F2".into()),
		tip: None,
		danger: false,
		on_pick: Rc::new({
			let page = lesson.clone();
			move |window, cx| page.update(cx, |p, cx| p.start_rename(window, cx))
		}),
	});
	items.push(MenuItem {
		id: "lesson-export".into(),
		lead: MenuLead::Icon(IconName::ExternalLink),
		label: "Export as Markdown".into(),
		hint: None,
		tip: None,
		danger: false,
		on_pick: Rc::new({
			let page = lesson.clone();
			move |_, cx| page.update(cx, |p, cx| p.export_markdown(cx))
		}),
	});
	items.push(MenuItem {
		id: "lesson-move".into(),
		lead: MenuLead::Icon(IconName::FolderOpen),
		label: "Move to another space".into(),
		hint: None,
		tip: None,
		danger: false,
		on_pick: Rc::new({
			let page = lesson.clone();
			move |window, cx| {
				let current = page.read(cx).space.clone();
				page.update(cx, |p, cx| p.open_dialog(LessonDialogKind::MoveSpace { picked: current }, window, cx));
			}
		}),
	});
	items.push(MenuItem {
		id: "lesson-stats".into(),
		lead: MenuLead::Icon(IconName::Info),
		label: "Lesson stats".into(),
		hint: None,
		tip: None,
		danger: false,
		on_pick: Rc::new(|window, cx| {
			let _ = popup::open(LESSON_STATS_POPUP, window, cx);
		}),
	});
	items.push(MenuItem {
		id: "lesson-delete".into(),
		lead: MenuLead::Icon(IconName::Close),
		label: "Delete".into(),
		hint: None,
		tip: None,
		danger: true,
		on_pick: Rc::new({
			let page = lesson.clone();
			move |window, cx| page.update(cx, |p, cx| p.open_dialog(LessonDialogKind::DeleteLesson, window, cx))
		}),
	});
	items
}

fn stats_body(stats: &LessonStatsData, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let size = lesson_size_label(stats.context_tokens, stats.summarize_at);
	let paid = plan_cost_label(&stats.providers);
	let coverage = if stats.extracting {
		Some("Updating graph notes...".to_owned())
	} else if stats.total_messages > 0 {
		Some(format!("{} of {} messages covered", stats.covered_count, stats.total_messages))
	} else {
		None
	};
	let threshold = stats.summarize_at.filter(|&n| n > 0.0).map(|limit| format!("Past {}, the earlier part is summarized.", pages_label(limit)));
	v_flex()
		.w_full()
		.gap(px(8.))
		.child(Words::new("Lesson stats", Role::Title, tokens.bar.ink).named("stats", "title"))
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
		.gap(px(12.))
		.child(Words::new(label, Role::Ui, tokens.bar.ink).named("stats", &format!("{thing}-label")))
		.child(Words::new(value, Role::Ui, tokens.bar.muted).named("stats", thing))
		.into_any_element()
}

/// Draws whichever lesson dialog (`SkipQuestion`, `DiscardProblem`, `MoveSpace`, `DeleteLesson`)
/// is currently open or leaving, dropping it once its leave finishes.
pub(crate) fn lesson_dialog(lesson: &Entity<LessonPage>, spaces: &[Space], teacher: &str, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let gone = lesson.read(cx).panels.dialog.as_ref().is_some_and(|modal| modal.open.gone(window, cx));
	if gone {
		lesson.update(cx, |page, _| page.panels.dialog = None);
		return None;
	}
	let (title, current_space, busy_turn) = {
		let state = lesson.read(cx);
		(state.title.clone(), state.space.clone(), state.busy())
	};
	let modal = lesson.update(cx, |page, _| page.panels.dialog.take())?;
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
		LessonDialogKind::DiscardProblem => {
			let mut body = "The problem is dropped. No solution is revealed.".to_owned();
			if busy_turn {
				body.push_str(&format!(" {teacher}'s reply stops too."));
			}
			let ask = AskFirst { name: "lesson-discard", title: "Discard this problem?".into(), body: body.into(), action: "Discard problem".into(), danger: true, busy, error };
			dialog::ask_first(&modal.open, ask, cancel, confirm, window, cx)
		}
		LessonDialogKind::DeleteLesson => {
			let body: SharedString = format!("Delete \"{title}\"? This cannot be undone.").into();
			let ask = AskFirst { name: "lesson-delete", title: "Delete lesson?".into(), body, action: "Delete".into(), danger: true, busy, error };
			dialog::ask_first(&modal.open, ask, cancel, confirm, window, cx)
		}
		LessonDialogKind::MoveSpace { picked } => {
			let mut options: Vec<(Option<SharedString>, ChoiceOption)> = spaces
				.iter()
				.map(|space| (Some(space.id.clone()), ChoiceOption { id: format!("move-{}", space.id).into(), label: space.name.clone() }))
				.collect();
			options.push((None, ChoiceOption { id: "move-none".into(), label: "No space".into() }));
			let picked_idx = options.iter().position(|(id, _)| id == picked);
			let target_ids: Vec<Option<SharedString>> = options.iter().map(|(id, _)| id.clone()).collect();
			let choice_opts: Vec<ChoiceOption> = options.into_iter().map(|(_, opt)| opt).collect();
			let unchanged = *picked == current_space;
			let pick_page = lesson.clone();
			let picker = select(
				SelectSpec { id: "lesson-move-space".into(), page: "lesson-move", thing: "space".into(), placeholder: "Choose a space".into(), options: choice_opts, picked: picked_idx },
				Rc::new(move |idx, _, cx| {
					if let Some(target) = target_ids.get(idx).cloned() {
						pick_page.update(cx, |p, cx| p.set_move_target(target, cx));
					}
				}),
				window,
				cx,
			);
			let tokens = &cx.look().tokens;
			let card_width = dialog::width(tokens.dialog.width, window, cx);
			let cancel_rc = Rc::new(cancel);
			let on_cancel = cancel_rc.clone();
			let mut cancel_key = dialog::quiet_key("lesson-move", "cancel", CANCEL, cx);
			if busy {
				cancel_key = cancel_key.opacity(0.5);
			} else {
				cancel_key = cancel_key.on_click(move |_, window, cx| on_cancel(window, cx));
			}
			let mut move_key = dialog::main_key("lesson-move", "confirm", "Move", cx);
			if busy || unchanged {
				move_key = move_key.opacity(0.5);
			} else {
				move_key = move_key.on_click(move |_, window, cx| confirm(window, cx));
			}
			let note = "Its facts leave the current space's graph and are rebuilt in the new space's graph.";
			let err_el = error.map(|err| Words::new(err, Role::Ui, tokens.bar.wrong).named("lesson-move", "error").wraps());
			let body = v_flex()
				.w_full()
				.gap(px(12.))
				.child(Words::new(title, Role::Body, tokens.bar.ink).named("lesson-move", "lesson-title").cut())
				.child(picker)
				.child(Words::new(note, Role::Ui, tokens.bar.muted).named("lesson-move", "note").wraps())
				.children(err_el)
				.child(h_flex().w_full().justify_end().gap(px(8.)).pt(px(8.)).child(cancel_key).child(move_key))
				.into_any_element();
			let card = Card { name: "lesson-move", title: "Move lesson to another space".into(), width: card_width, body };
			dialog::draw(&modal.open, card, move |window, cx| cancel_rc(window, cx), window, cx)
		}
	};
	lesson.update(cx, |page, _| {
		if page.panels.dialog.is_none() {
			page.panels.dialog = Some(modal);
		}
	});
	Some(rendered)
}
