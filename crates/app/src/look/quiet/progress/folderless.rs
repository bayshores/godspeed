//! Folderless Space Path middle-sheet interior and space-level Take-a-mock dialog.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Hsla, TestSupportExt as _, Window, div, px};

use super::PAGE;
use crate::kit::ask::quick_check::quick_check_card;
use crate::kit::choice::{ChoiceOption, segmented};
use crate::kit::corner_room;
use crate::kit::deadlines::model::{MINUTES_RANGE, QUESTIONS_RANGE};
use crate::kit::dialog::{self, Card};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::one_window::middle_sheet::{
	EarlierSectionSpec, MIDDLE_MAX_W, continue_action_key, earlier_section, one_window_composer,
};
use crate::kit::scroll_edges::{EndRoom, with_edge_fades_past};
use crate::kit::words::{Role, Words};
use crate::kit::writing_row::OnPress;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::progress::{NewMockDialogView, Now, PathMark, ProgressModel, Shown};

/// Middle-sheet interior for a folderless Space inside `three_column_shell`: Path progress bar +
/// `Continue` + `Ask <teacher> to change the path` (or `plan a path`), composer, and narrow-only
/// `Earlier` chats fallback.
pub(super) fn folderless_middle_contents(
	model: &ProgressModel,
	shown: &Shown,
	room: Room,
	wide: bool,
	on_toggle_earlier: OnPress,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let color_idx = model.space.color_index;
	let narrow = matches!(room.width, crate::look::compose::Width::Narrow);
	let head_block = folderless_head_block(model, shown, narrow, window, cx);
	let quick_card = quick_check_card(&model.ask_model, cx);
	let composer = one_window_composer(PAGE, &model.ask_model, false, true, window, cx);
	let spot = cx.look().tokens.spaces[color_idx % cx.look().tokens.spaces.len()].spot;
	let earlier = (!wide)
		.then(|| {
			earlier_section(
				EarlierSectionSpec {
					page: PAGE,
					rows: &shown.earlier,
					total_sessions: shown.total_sessions,
					expanded: model.earlier_expanded,
					expanded_at: model.earlier_expanded_at,
					show_space_square: false,
					spot,
					on_toggle: on_toggle_earlier,
					frame: &model.frame,
				},
				window,
				cx,
			)
		})
		.flatten();

	let corner_h = if wide { corner_room::height(cx) } else { px(0.) };
	let inner = v_flex()
		.w_full()
		.max_w(px(MIDDLE_MAX_W))
		.mx_auto()
		.px(if wide { px(28.) } else { px(18.) })
		.pt(if wide { px(28.) } else { px(16.) })
		.pb(if wide { px(36.) + corner_h } else { px(16.) })
		.gap(if wide { px(22.) } else { px(14.) })
		.child(head_block)
		.children(quick_card)
		.child(composer)
		.children(earlier);

	if wide {
		let sheet_bg = cx.look().tokens.surface.sheet;
		let room = EndRoom { top: px(0.), bottom: corner_h };
		let scroller = div()
			.id(reg("scroll:ow-progress-middle"))
			.flex_1()
			.min_h_0()
			.w_full()
			.overflow_y_scroll()
			.track_scroll(&model.scroll)
			.child(inner)
			.test_support();
		with_edge_fades_past(scroller, &model.scroll, sheet_bg, room).flex_1().min_h_0().into_any_element()
	} else {
		inner.into_any_element()
	}
}

fn folderless_head_block(model: &ProgressModel, shown: &Shown, narrow: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let color_idx = model.space.color_index;
	let hero_quiet = model.ask_model.can_send || model.ask_model.quick_check_open;
	if let Now::Path(path) = &shown.now {
		let cont_frame = model.frame.clone();
		let cont_space = model.space.id.clone();
		let cont_topic = path.id.to_string();
		let cont_btn = continue_action_key((PAGE, "continue", "Continue"), Some(color_idx), hero_quiet, false, window, cx).on_click(move |_, _, cx| {
			cont_frame.update(cx, |f, cx| f.start_path_lesson(cont_space.clone(), cont_topic.clone(), cx));
		});
		let tokens = &cx.look().tokens;
		let space_fill = tokens.spaces[color_idx % tokens.spaces.len()].fill;
		let spot = tokens.spaces[color_idx % tokens.spaces.len()].spot;
		let title = Words::new(path.name.clone(), Role::Mark { narrow }, tokens.text.one).named(PAGE, "path-title").wraps();
		let bar = h_flex()
			.w_full()
			.items_center()
			.gap(px(14.))
			.child(Words::new(path.count.clone(), Role::Count, spot).named(PAGE, "path-count"))
			.child(
				h_flex()
					.flex_1()
					.h(px(6.))
					.gap(px(4.))
					.children(path.marks.iter().map(|mark| {
						let bg = match mark {
							PathMark::Done => tokens.text.one,
							PathMark::Here => space_fill,
							PathMark::Ahead => tokens.surface.border,
						};
						div().flex_1().h_full().rounded(px(2.)).bg(bg)
					})),
			);
		let italic_words = shown.note.as_ref().map(|n| n.text.clone()).unwrap_or_else(|| path.covers.clone());
		let italic_line = (!italic_words.is_empty()).then(|| Words::new(italic_words, Role::Note, tokens.text.two).italic().named(PAGE, "path-note").wraps());
		let change_frame = model.frame.clone();
		let change_space = model.space.id.clone();
		let change_btn = Key::new(ctl(PAGE, "change-path"), KeyKind::OnRaised)
			.h(px(48.))
			.px(px(18.))
			.child(Words::new(format!("Ask {} to change the path", model.teacher), Role::Key, tokens.text.one).named(PAGE, "change-path"))
			.on_click(move |_, _, cx| change_frame.update(cx, |f, cx| f.ask_teacher("Change the path".into(), Some(change_space.clone()), cx)));
		let quick_btn = folderless_quick_check_btn(model, shown, spot, cx);
		return v_flex()
			.w_full()
			.gap(px(14.))
			.child(title)
			.child(bar)
			.children(italic_line)
			.child(h_flex().w_full().flex_wrap().items_center().gap(px(10.)).child(cont_btn).child(change_btn).children(quick_btn))
			.into_any_element();
	}
	let tokens = &cx.look().tokens;
	let spot = tokens.spaces[color_idx % tokens.spaces.len()].spot;
	let title = Words::new(model.space.name.clone(), Role::Mark { narrow }, tokens.text.one).named(PAGE, "space-title").wraps();
	let subtitle = Words::new(shown.headline.clone(), Role::Note, tokens.text.two).italic().named(PAGE, "space-note").wraps();
	let plan_frame = model.frame.clone();
	let plan_space = model.space.id.clone();
	let plan_btn = Key::new(ctl(PAGE, "plan-path"), KeyKind::OnRaised)
		.h(px(48.))
		.px(px(18.))
		.child(Words::new(format!("Ask {} to plan a path", model.teacher), Role::Key, tokens.text.one).named(PAGE, "plan-path"))
		.on_click(move |_, _, cx| plan_frame.update(cx, |f, cx| f.ask_teacher("Plan a path for this space".into(), Some(plan_space.clone()), cx)));
	let quick_btn = folderless_quick_check_btn(model, shown, spot, cx);
	v_flex()
		.w_full()
		.gap(px(14.))
		.child(title)
		.child(subtitle)
		.child(h_flex().w_full().flex_wrap().items_center().gap(px(10.)).child(plan_btn).children(quick_btn))
		.into_any_element()
}

fn folderless_quick_check_btn(model: &ProgressModel, shown: &Shown, spot: Hsla, cx: &App) -> Option<Key> {
	(shown.due_reviews > 0 && !model.ask_model.quick_check_open).then(|| {
		let tokens = &cx.look().tokens;
		let qc_frame = model.frame.clone();
		let qc_space = model.space.id.clone();
		Key::new(ctl(PAGE, "quick-check"), KeyKind::OnRaised)
			.h(px(48.))
			.px(px(16.))
			.gap(px(8.))
			.child(Words::new("Quick check", Role::Key, tokens.text.one).named(PAGE, "qc-label"))
			.child(Words::new(format!("{} due", shown.due_reviews), Role::Count, spot).named(PAGE, "qc-due"))
			.on_click(move |_, _, cx| qc_frame.update(cx, |f, cx| f.open_quick_check(qc_space.clone(), cx)))
	})
}

pub(super) fn draw_new_mock_dialog(model: &ProgressModel, view: &NewMockDialogView, window: &mut Window, cx: &mut App) -> AnyElement {
	let (questions, limited, minutes, busy) = (view.questions, view.limited, view.minutes, view.busy);
	let page = &model.page;
	let (p_qm, p_qp, p_lim, p_mm, p_mp) = (page.clone(), page.clone(), page.clone(), page.clone(), page.clone());
	let (p_close, p_cancel, p_start) = (page.clone(), page.clone(), page.clone());
	let time_pick = segmented(
		"mock-time",
		PAGE,
		vec![
			ChoiceOption { id: "mock-untimed".into(), label: "No limit".into() },
			ChoiceOption { id: "mock-timed".into(), label: "Timed".into() },
		],
		usize::from(limited),
		Rc::new(move |idx, _, cx| p_lim.update(cx, |p, cx| p.set_mock_limited(idx == 1, cx))),
		window,
		cx,
	);
	let bar = cx.look().tokens.bar;
	let q_row = h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(Words::new("Questions", Role::Body, bar.ink).named(PAGE, "mock-q-lbl"))
		.child(
			h_flex()
				.items_center()
				.gap(px(8.))
				.child(dialog::quiet_key(PAGE, "mock-q-dec", "−", cx).disabled(busy || questions <= QUESTIONS_RANGE.min).on_click(move |_, _, cx| p_qm.update(cx, |p, cx| p.step_mock_questions(-1, cx))))
				.child(Words::new(questions.to_string(), Role::Count, bar.ink).named(PAGE, "mock-q-val"))
				.child(dialog::quiet_key(PAGE, "mock-q-inc", "+", cx).disabled(busy || questions >= QUESTIONS_RANGE.max).on_click(move |_, _, cx| p_qp.update(cx, |p, cx| p.step_mock_questions(1, cx)))),
		);
	let time_row = h_flex().w_full().items_center().justify_between().gap(px(12.)).child(Words::new("Time limit", Role::Body, bar.ink).named(PAGE, "mock-time-lbl")).child(time_pick);
	let min_row = limited.then(|| {
		h_flex()
			.w_full()
			.items_center()
			.justify_between()
			.gap(px(12.))
			.child(Words::new("Minutes", Role::Body, bar.ink).named(PAGE, "mock-m-lbl"))
			.child(
				h_flex()
					.items_center()
					.gap(px(8.))
					.child(dialog::quiet_key(PAGE, "mock-m-dec", "−", cx).disabled(busy || minutes <= MINUTES_RANGE.min).on_click(move |_, _, cx| p_mm.update(cx, |p, cx| p.step_mock_minutes(-1, cx))))
					.child(Words::new(format!("{minutes} min"), Role::Count, bar.ink).named(PAGE, "mock-m-val"))
					.child(dialog::quiet_key(PAGE, "mock-m-inc", "+", cx).disabled(busy || minutes >= MINUTES_RANGE.max).on_click(move |_, _, cx| p_mp.update(cx, |p, cx| p.step_mock_minutes(1, cx)))),
			)
	});
	let err_el = view.error.clone().map(|msg| Words::new(msg, Role::Ui, bar.wrong).named(PAGE, "mock-err").wraps());
	let foot = h_flex()
		.w_full()
		.items_center()
		.justify_end()
		.gap(px(8.))
		.child(dialog::plain_key(PAGE, "mock-cancel", "Cancel", cx).disabled(busy).on_click(move |_, window, cx| p_cancel.update(cx, |p, cx| p.close_mock_dialog(window, cx))))
		.child(keys::space_main(PAGE, "mock-start", if busy { "Writing…" } else { "Write the mock" }, model.space.color_index, cx).disabled(busy).on_click(move |_, window, cx| p_start.update(cx, |p, cx| p.confirm_mock_dialog(window, cx))));
	let content = v_flex()
		.w_full()
		.gap(px(14.))
		.child(Words::new("Write a practice mock from your weakest topics in this space.", Role::Ui, bar.muted).named(PAGE, "mock-desc").wraps())
		.child(q_row)
		.child(time_row)
		.children(min_row)
		.children(err_el)
		.child(foot)
		.into_any_element();
	let card = Card { name: "new-mock", title: "Take a mock".into(), width: dialog::width(px(440.), window, cx), body: content };
	dialog::draw(&view.open, card, move |window, cx| p_close.update(cx, |p, cx| p.close_mock_dialog(window, cx)), window, cx)
}
