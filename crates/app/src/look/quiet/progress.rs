//! One Window Space landing (`Place::Space { id, page: SpacePage::Progress }`):
//! - With folder/files: 3-column workspace (`296 px` collapsible left `Files`
//!   column toggled by `Files ⌘B`, elevated middle sheet with `2 px` space accent line at bottom on
//!   dark, teacher headline, space-colored `Continue` + optional `Quick check N due`, unified `AskPage`
//!   composer, `Earlier` 3 sessions + `All N sessions`, and `336 px` right column with teacher
//!   question card, featured deadline card, later deadlines + `+ Add a deadline`, and `Made`).
//! - Without folder/files: centered Path view (`4 of 7`, segmented
//!   bar, teacher italic line, space-colored `Continue` + `Ask <teacher> to change the path` +
//!   `+ Add a deadline`), composer, and `Earlier` sessions — no empty left or right column.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::study::cheat_sheet::space_sheet_key;

use crate::derive::one_window::MadeKind;
use crate::kit::choice::{ChoiceOption, segmented};
use crate::kit::deadlines::model::{MINUTES_RANGE, QUESTIONS_RANGE};
use crate::kit::dialog::{self, Card};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::one_window::files_column::{FilesColumnSpec, files_column};
use crate::kit::one_window::inline_file::{InlineFileSpec, inline_file_contents};
use crate::kit::one_window::inline_sheet::{InlineSheetSpec, inline_sheet_contents};
use crate::kit::one_window::middle_sheet::{
	EarlierSectionSpec, MiddleSheetSpec, earlier_section, middle_sheet_default_contents, middle_sheet_frame, one_window_composer,
};
use crate::kit::one_window::right_column::{MadeFooterAction, RightColumnSpec, right_column};
use crate::kit::one_window::{TWO_COL_AT, ThreeColSpec, fits_three_columns, folderless_inner_width, middle_inner_width, three_column_shell};
use crate::kit::placeholder::{block, part};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::look::moves::SwapMoves;
use crate::pages::progress::{MiddleInline, NewMockDialogView, Now, PathMark, ProgressModel, Shown};

pub(super) const PAGE: &str = "progress";

const NO_FOLDER_MAX_W: f32 = 720.;

pub(crate) fn progress(model: &ProgressModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	if !matches!(model.shown, crate::records::Read::Ready(_)) {
		let body = part(
			(PAGE, "page"),
			&model.shown,
			|cx| {
				v_flex()
					.w_full()
					.p(px(24.))
					.gap(px(20.))
					.child(block(px(460.), px(40.), cx))
					.child(block(px(640.), px(140.), cx))
			},
			|_, _, _| None,
			("Couldn't load this space's progress.", &model.frame),
			window,
			cx,
		);
		return div()
			.id(reg(&format!("{PAGE}:{}", room.width.name())))
			.w_full()
			.relative()
			.children(body)
			.test_support()
			.into_any_element();
	}

	let body = model.shown.ready().map(|shown| {
		if model.has_folder_or_files {
			space_three_columns(model, shown, room, window, cx)
		} else {
			space_no_folder(model, shown, room, window, cx)
		}
	});
	model.page.update(cx, |p, cx| p.prune_mock_dialog(window, cx));
	let mock_dialog = model.mock_dialog.as_ref().filter(|d| !d.open.gone(window, cx)).map(|d| draw_new_mock_dialog(model, d, window, cx));

	div().size_full().relative().children(body).children(mock_dialog).into_any_element()
}

fn space_files_column(model: &ProgressModel, shown: &Shown, scrollable: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let add_frame = model.frame.clone();
	let add_space_id = model.space.id.clone();
	let on_add_files = Rc::new(move |_: &mut Window, cx: &mut App| {
		add_frame.update(cx, |f, cx| f.add_files_to_space(add_space_id.clone(), cx));
	});

	let page_clear = model.page.clone();
	let on_clear_filter = Rc::new(move |window: &mut Window, cx: &mut App| {
		page_clear.update(cx, |p, cx| p.clear_files_filter(window, cx));
	});

	let page_group = model.page.clone();
	let on_toggle_group = Rc::new(move |key: SharedString, _: &mut Window, cx: &mut App| {
		page_group.update(cx, |p, cx| p.toggle_file_group(key, cx));
	});

	let open_frame = model.frame.clone();
	let open_space_id = model.space.id.clone();
	let on_open_file = Rc::new(move |file_id: SharedString, _: &mut Window, cx: &mut App| {
		open_frame.update(cx, |f, cx| f.open_inline_file(open_space_id.clone(), file_id, cx));
	});

	let selected_file_id = match &model.inline_shown {
		MiddleInline::File { file_id, .. } => Some(file_id.as_ref()),
		_ => None,
	};

	files_column(
		FilesColumnSpec {
			space_color: model.space.color_index,
			view: &shown.left_files,
			selected_file_id,
			collapsed: &model.files_collapsed,
			filter_open: model.files_filter_open,
			filter_query: &model.files_filter_query,
			filter_input: &model.files_filter_input,
			scroll: &model.files_scroll,
			scrollable,
			on_add_files,
			on_clear_filter,
			on_toggle_group,
			on_open_file,
		},
		window,
		cx,
	)
}

fn space_three_columns(model: &ProgressModel, shown: &Shown, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let three_col = fits_three_columns(room.size.width);
	let two_col = room.size.width >= px(TWO_COL_AT);
	let left = space_files_column(model, shown, three_col, window, cx);
	let middle = space_middle_sheet(model, shown, room, two_col, window, cx);

	let add_frame = model.frame.clone();
	let add_space = model.space.id.clone();
	let add_btn = keys::plain_plus(PAGE, "add-deadline", "Add a deadline", cx)
		.on_click(move |_, window, cx| add_frame.update(cx, |frame, cx| frame.open_add_deadline(add_space.clone(), None, window, cx)))
		.into_any_element();

	let selected_sheet_id = match &model.inline_shown {
		MiddleInline::CheatSheet { deadline_id, .. } => Some(deadline_id.as_ref()),
		_ => None,
	};
	let made_actions = space_made_actions(model, shown, selected_sheet_id);

	let right = right_column(
		RightColumnSpec {
			page: PAGE,
			space_color: Some(model.space.color_index),
			gap: model.right_gap.as_ref(),
			featured_deadline: shown.featured_deadline.as_ref(),
			later_deadlines: &shown.later_deadlines,
			add_deadline_btn: Some(add_btn),
			made: &shown.made,
			selected_sheet_id,
			made_actions,
			frame: &model.frame,
			scroll: &model.side_scroll,
			scrollable: two_col,
			horizontal_featured: !two_col,
		},
		window,
		cx,
	);

	three_column_shell(
		ThreeColSpec {
			id: PAGE,
			room,
			max_w: None,
			left_open: model.files_col_open,
			left: Some(left),
			middle,
			right: Some(right),
		},
		window,
		cx,
	)
}

fn space_middle_sheet(model: &ProgressModel, shown: &Shown, room: Room, wide: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let inner_w = middle_inner_width(room, model.files_col_open);
	let page_toggle = model.page.clone();
	let on_toggle_earlier = Rc::new(move |_: &mut Window, cx: &mut App| {
		page_toggle.update(cx, |p, cx| {
			p.earlier.toggle(cx);
			cx.notify();
		});
	});
	let qc_frame = model.frame.clone();
	let qc_space = model.space.id.clone();
	let on_quick_check = Some(Rc::new(move |_: &mut Window, cx: &mut App| {
		qc_frame.update(cx, |f, cx| f.open_quick_check(qc_space.clone(), cx));
	}) as Rc<dyn Fn(&mut Window, &mut App)>);

	let swap_moves = SwapMoves { from: (px(0.), px(0.)), ..cx.look().moves.page };
	let drawn = model.page.update(cx, |p, cx| p.draw_inline_swap(swap_moves, window, cx));
	let middle_contents = match (&drawn.content, model.cheat_sheet_model.as_deref()) {
		(MiddleInline::File { file_id, name }, _) => inline_file_contents(
			InlineFileSpec {
				file_id,
				name,
				files_page: &model.files_page,
				ask_model: &model.ask_model,
				frame: &model.frame,
				scroll: &model.inline_scroll,
				fill_height: wide,
				inner_w,
			},
			window,
			cx,
		),
		(MiddleInline::CheatSheet { title, .. }, Some(sheet_model)) => inline_sheet_contents(
			InlineSheetSpec {
				title,
				space_color: model.space.color_index,
				model: sheet_model,
				ask_model: &model.ask_model,
				frame: &model.frame,
				scroll: &model.inline_scroll,
				fill_height: wide,
				inner_w,
			},
			window,
			cx,
		),
		_ => middle_sheet_default_contents(
			MiddleSheetSpec {
				page: PAGE,
				space_color: Some(model.space.color_index),
				headline: shown.headline.clone(),
				continue_hero: shown.continue_hero.as_ref(),
				due_reviews: shown.due_reviews,
				on_quick_check,
				ask_model: &model.ask_model,
				show_space_picker: false,
				earlier: &shown.earlier,
				total_sessions: shown.total_sessions,
				earlier_expanded: model.earlier_expanded,
				earlier_expanded_at: model.earlier_expanded_at,
				show_row_space_square: false,
				on_toggle_earlier,
				frame: &model.frame,
				scroll: &model.scroll,
				fill_height: wide,
			},
			window,
			cx,
		),
	};
	middle_sheet_frame(PAGE, Some(model.space.color_index), wide, middle_contents, drawn.opacity, cx)
}

fn no_folder_head(model: &ProgressModel, shown: &Shown, room: Room, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let color_idx = model.space.color_index;
	let space_fill = tokens.spaces[color_idx % tokens.spaces.len()].fill;
	let spot = tokens.spaces[color_idx % tokens.spaces.len()].spot;
	let narrow = matches!(room.width, crate::look::compose::Width::Narrow);

	let add_frame = model.frame.clone();
	let add_space = model.space.id.clone();
	let add_deadline = keys::plain_plus(PAGE, "add-deadline", "Add a deadline", cx)
		.h(px(48.))
		.on_click(move |_, window, cx| add_frame.update(cx, |frame, cx| frame.open_add_deadline(add_space.clone(), None, window, cx)));

	let quick_check = (shown.due_reviews > 0).then(|| {
		let qc_frame = model.frame.clone();
		let qc_space = model.space.id.clone();
		let due = shown.due_reviews;
		Key::new(ctl(PAGE, "quick-check"), KeyKind::Plain)
			.h(px(48.))
			.px(px(16.))
			.gap(px(8.))
			.child(Words::new("Quick check", Role::Key, tokens.text.one).named(PAGE, "qc-label"))
			.child(Words::new(format!("{due} due"), Role::Count, spot).named(PAGE, "qc-due"))
			.on_click(move |_, _, cx| qc_frame.update(cx, |f, cx| f.open_quick_check(qc_space.clone(), cx)))
	});

	if let Now::Path(path) = &shown.now {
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

		let cont_frame = model.frame.clone();
		let cont_space = model.space.id.clone();
		let cont_topic = path.id.to_string();
		let cont_btn = keys::big_space_main(PAGE, "continue", "Continue", color_idx, cx).on_click(move |_, _, cx| {
			cont_frame.update(cx, |f, cx| f.start_path_lesson(cont_space.clone(), cont_topic.clone(), cx));
		});

		let change_frame = model.frame.clone();
		let change_space = model.space.id.clone();
		let change_label = format!("Ask {} to change the path", model.teacher);
		let change_btn = Key::new(ctl(PAGE, "change-path"), KeyKind::Plain)
			.h(px(48.))
			.px(px(18.))
			.child(Words::new(change_label, Role::Key, tokens.text.one).named(PAGE, "change-path"))
			.on_click(move |_, _, cx| change_frame.update(cx, |f, cx| f.ask_teacher("Change the path".into(), Some(change_space.clone()), cx)));

		let actions = h_flex()
			.w_full()
			.flex_wrap()
			.items_center()
			.justify_between()
			.gap(px(12.))
			.child(h_flex().flex_wrap().items_center().gap(px(10.)).child(cont_btn).child(change_btn).children(quick_check))
			.child(add_deadline);

		return v_flex().w_full().gap(px(16.)).child(title).child(bar).children(italic_line).child(actions).into_any_element();
	}

	let title = Words::new(model.space.name.clone(), Role::Mark { narrow }, tokens.text.one).named(PAGE, "space-title").wraps();
	let subtitle = Words::new(shown.headline.clone(), Role::Note, tokens.text.two).italic().named(PAGE, "space-note").wraps();
	let plan_frame = model.frame.clone();
	let plan_space = model.space.id.clone();
	let plan_label = format!("Ask {} to plan a path", model.teacher);
	let plan_btn = Key::new(ctl(PAGE, "plan-path"), KeyKind::Plain)
		.h(px(48.))
		.px(px(18.))
		.child(Words::new(plan_label, Role::Key, tokens.text.one).named(PAGE, "plan-path"))
		.on_click(move |_, _, cx| plan_frame.update(cx, |f, cx| f.ask_teacher("Plan a path for this space".into(), Some(plan_space.clone()), cx)));

	let actions = h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(h_flex().flex_wrap().items_center().gap(px(10.)).child(plan_btn).children(quick_check))
		.child(add_deadline);

	v_flex().w_full().gap(px(16.)).child(title).child(subtitle).child(actions).into_any_element()
}

/// Centered single-column layout for a space with no linked folder or files: Path heading +
/// segmented progress bar + teacher italic note + space-colored `Continue` +
/// `Ask <teacher> to change the path` + `+ Add a deadline`, composer, and `Earlier` sessions.
fn space_no_folder(model: &ProgressModel, shown: &Shown, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let swap_moves = SwapMoves { from: (px(0.), px(0.)), ..cx.look().moves.page };
	let drawn = model.page.update(cx, |p, cx| p.draw_inline_swap(swap_moves, window, cx));
	if let MiddleInline::CheatSheet { title, .. } = &drawn.content
		&& let Some(sheet_model) = model.cheat_sheet_model.as_deref()
	{
		let inner_w = folderless_inner_width(room);
		let contents = inline_sheet_contents(
			InlineSheetSpec {
				title,
				space_color: model.space.color_index,
				model: sheet_model,
				ask_model: &model.ask_model,
				frame: &model.frame,
				scroll: &model.inline_scroll,
				fill_height: true,
				inner_w,
			},
			window,
			cx,
		);
		let sheet_el = middle_sheet_frame(PAGE, Some(model.space.color_index), true, contents, drawn.opacity, cx);
		return div().size_full().p(px(12.)).child(div().size_full().max_w(px(860.)).mx_auto().child(sheet_el)).into_any_element();
	}

	let tokens = &cx.look().tokens;
	let side = tokens.space.page_side.at(room.width);
	let spot = tokens.spaces[model.space.color_index % tokens.spaces.len()].spot;
	let head_block = no_folder_head(model, shown, room, cx);

	let composer = one_window_composer(PAGE, &model.ask_model, false, true, window, cx);

	let page_toggle = model.page.clone();
	let on_toggle_earlier = Rc::new(move |_: &mut Window, cx: &mut App| {
		page_toggle.update(cx, |p, cx| {
			p.earlier.toggle(cx);
			cx.notify();
		});
	});
	let earlier = earlier_section(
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
	);

	let quick_card = crate::kit::ask::quick_check::quick_check_card(&model.ask_model, cx);
	let column = v_flex()
		.w_full()
		.max_w(px(NO_FOLDER_MAX_W))
		.mx_auto()
		.px(side)
		.pt(px(48.))
		.pb(px(64.))
		.gap(px(24.))
		.child(head_block)
		.children(quick_card)
		.child(composer)
		.children(earlier);

	div()
		.id(reg(&format!("scroll:progress:{}", room.width.name())))
		.size_full()
		.overflow_y_scroll()
		.track_scroll(&model.scroll)
		.opacity(drawn.opacity)
		.child(column)
		.test_support()
		.into_any_element()
}

fn space_made_actions(model: &ProgressModel, shown: &Shown, selected_sheet_id: Option<&str>) -> Vec<MadeFooterAction> {
	let mock_page = model.page.clone();
	let mut actions = vec![MadeFooterAction {
		thing: "take-mock",
		icon: IconName::CalendarClock,
		label: "Take a mock",
		selected: false,
		on_click: Rc::new(move |window, cx| mock_page.update(cx, |p, cx| p.open_take_mock(window, cx))),
	}];
	let space_key = space_sheet_key(&model.space.id);
	let has_space_sheet = shown
		.made
		.iter()
		.any(|item| matches!(&item.kind, MadeKind::CheatSheet { deadline_id, .. } if deadline_id.as_ref() == space_key));
	if !has_space_sheet {
		let sheet_frame = model.frame.clone();
		let space_id = model.space.id.clone();
		let target: SharedString = space_key.into();
		let selected = selected_sheet_id == Some(target.as_ref());
		actions.push(MadeFooterAction {
			thing: "cheat-sheet",
			icon: IconName::FileText,
			label: "Cheat sheet",
			selected,
			on_click: Rc::new(move |_, cx| {
				sheet_frame.update(cx, |f, cx| f.open_cheat_sheet_inline(Some(space_id.clone()), target.clone(), None, cx));
			}),
		});
	}
	actions
}

fn draw_new_mock_dialog(model: &ProgressModel, view: &NewMockDialogView, window: &mut Window, cx: &mut App) -> AnyElement {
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
		.child(crate::kit::keys::space_main(PAGE, "mock-start", if busy { "Writing…" } else { "Write the mock" }, model.space.color_index, cx).disabled(busy).on_click(move |_, window, cx| p_start.update(cx, |p, cx| p.confirm_mock_dialog(window, cx))));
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
