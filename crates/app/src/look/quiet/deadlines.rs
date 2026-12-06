//! Quiet's Space Deadlines tab (`Place::Space { page: SpacePage::Deadlines }`):
//! - "Coming up" section with "Ask <teacher> to update", "+ Add a deadline",
//!   optional WaitingDeadline outline row ("Add the date"), and a responsive 1/2-column grid of
//!   DeadlineRow cards and GapRow outlines.
//! - "Done or past" section with completed or overdue deadlines and Undo / Mark done controls.

use std::collections::HashMap;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::spaces::space_gaps::Gap;

use crate::kit::corner_room;
use crate::kit::cull::{ViewportBand, ViewportSlot, plan_viewport};
use crate::frame::{Frame, go_to};
use crate::kit::deadlines::cards::{BlockSize, count_block, deadline_block};
use crate::kit::deadlines::model::{PAGE, deadline_line, due_this_week, gap_due_ms, is_overdue, seed_from_gap, seed_from_waiting};
use crate::kit::home_gap::dashed_outline;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::placeholder::block;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::Place;
use crate::pages::deadlines::{ComingIndex, DeadlinesOrder, DeadlinesPage};
use crate::records::Read;
use crate::records::deadlines_page::{SpaceDeadlineRecord, SpaceDeadlinesData, WaitingDeadlineRecord};
use crate::records::progress::DeadlineProgress;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};

/// Everything needed to draw the Space Deadlines tab for a room.
pub(crate) struct DeadlinesModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<DeadlinesPage>,
	pub(crate) space_name: SharedString,
	pub(crate) color_index: usize,
	pub(crate) teacher: SharedString,
	pub(crate) now_ms: i64,
}

/// Renders the Space Deadlines tab.
pub(crate) fn deadlines(model: &DeadlinesModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let side = cx.look().tokens.space.page_side.at(room.width);

	let (record_read, scroll, gap_busy, gap_errors, done_busy) = {
		let state = model.page.read(cx);
		let gap_errors = if state.gap_errors.is_empty() { HashMap::new() } else { state.gap_errors.clone() };
		(state.record.clone(), state.scroll.clone(), state.gap_busy.clone(), gap_errors, state.done_busy.clone())
	};

	let body: AnyElement = match &record_read {
		Read::Waiting { .. } => v_flex()
			.w_full()
			.gap(px(16.))
			.child(block(px(320.), px(36.), cx))
			.child(block(px(560.), px(108.), cx))
			.child(block(px(560.), px(108.), cx))
			.into_any_element(),
		Read::Failed(_) => {
			let p = model.page.clone();
			let text_two = cx.look().tokens.text.two;
			v_flex()
				.w_full()
				.gap(px(12.))
				.child(Words::new("Couldn't load this space's deadlines.", Role::Body, text_two).named(PAGE, "load-failed"))
				.child(h_flex().child(keys::plain(PAGE, "retry", "Try again", cx).on_click(move |_, _, cx| p.update(cx, DeadlinesPage::reload))))
				.into_any_element()
		}
		Read::Ready(data) => {
			let order = model.page.read(cx).cached_order(data, model.now_ms);
			ready_body(model, (data, &order, &scroll), (gap_busy.as_ref(), &gap_errors, done_busy.as_ref()), room, window, cx)
		}
	};

	let max_w = cx.look().tokens.size.page_max_w;
	v_flex()
		.id(reg_fills(&format!("scroll:deadlines:{}", room.width.name()), "fills the panel height and scrolls"))
		.size_full()
		.min_w_0()
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.px(side)
		.pt(px(24.))
		.pb(px(64.))
		.child(div().w_full().max_w(max_w).mx_auto().child(body))
		.child(corner_room::foot(cx))
		.test_support()
		.into_any_element()
}

/// Approximate card row height (112 pt card + 24 pt row gap) used when culling >30 deadlines.
const DEADLINE_ROW_PITCH: f32 = 136.0;
const CULL_DEADLINES_OVER: usize = 30;

fn ready_body(
	model: &DeadlinesModel,
	(data, order, scroll): (&SpaceDeadlinesData, &DeadlinesOrder, &gpui_kit::ScrollHandle),
	(gap_busy, gap_errors, done_busy): (Option<&SharedString>, &HashMap<SharedString, SharedString>, Option<&SharedString>),
	room: Room,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let two_col = room.size.width >= px(1060.);
	let total_items = order.coming.len() + order.past.len();
	let cull_win = (total_items > CULL_DEADLINES_OVER).then(|| ViewportBand::from_scroll(scroll, 400.)).flatten();

	let p_ask = model.page.clone();
	let space_name = if model.space_name.is_empty() { data.space_name.clone() } else { model.space_name.clone() };
	let ask_btn = keys::quiet(PAGE, "ask-update", format!("Ask {} to update", model.teacher), cx)
		.on_click(move |_, _, cx| p_ask.update(cx, |p, cx| p.ask_update(&space_name, cx)));
	let p_add = model.page.clone();
	let add_btn = keys::quiet_plus(PAGE, "add-deadline", "Add a deadline", cx)
		.on_click(move |_, window, cx| p_add.update(cx, |p, cx| p.open_add(None, window, cx)));

	let waiting_el = data.waiting_deadline.as_ref().map(|w| waiting_row(&model.page, w, cx));

	let coming_rows_count = if two_col { order.coming.len().div_ceil(2) } else { order.coming.len() };
	let coming_start_y = 84.0 + if waiting_el.is_some() { 112.0 } else { 0.0 };
	let coming_content: AnyElement = if order.coming.is_empty() && data.waiting_deadline.is_none() {
		Words::new("Nothing is coming up.", Role::Body, cx.look().tokens.text.two).named(PAGE, "empty-coming").into_any_element()
	} else {
		culled_card_grid(
			"deadlines:coming-grid",
			order.coming.len(),
			two_col,
			cull_win.map(|win| (win, coming_start_y)),
			|idx, window, cx| match order.coming[idx] {
				ComingIndex::Deadline(d_idx) => {
					let dl = &data.deadlines[d_idx];
					let prog = data.progress_by_id.get(&dl.id);
					let has_sheet = data.sheets.get(&dl.id).is_some_and(|s| s.has_sheet);
					let pale = !due_this_week(dl, model.now_ms);
					deadline_row(model, dl, prog, (has_sheet, pale, done_busy == Some(&dl.id)), window, cx)
				}
				ComingIndex::Gap(g_idx) => gap_row(&model.page, &data.gaps[g_idx], model.color_index, gap_busy, gap_errors, model.now_ms, cx),
			},
			window,
			cx,
		)
	};

	let past_start_y = coming_start_y + (coming_rows_count as f32) * DEADLINE_ROW_PITCH + 92.0;
	let past_section = (!order.past.is_empty()).then(|| {
		let past_grid = culled_card_grid(
			"deadlines:past-grid",
			order.past.len(),
			two_col,
			cull_win.map(|win| (win, past_start_y)),
			|idx, window, cx| {
				let dl = &data.deadlines[order.past[idx]];
				let prog = data.progress_by_id.get(&dl.id);
				let has_sheet = data.sheets.get(&dl.id).is_some_and(|s| s.has_sheet);
				deadline_row(model, dl, prog, (has_sheet, true, done_busy == Some(&dl.id)), window, cx)
			},
			window,
			cx,
		);
		let text_one = cx.look().tokens.text.one;
		v_flex()
			.id(reg("deadlines:past"))
			.w_full()
			.gap(px(12.))
			.child(
				h_flex()
					.w_full()
					.min_h(px(48.))
					.items_center()
					.child(Words::new("Done or past", Role::Display, text_one).named(PAGE, "past-title")),
			)
			.child(past_grid)
			.test_support()
	});

	let text_one = cx.look().tokens.text.one;
	v_flex()
		.w_full()
		.gap(px(32.))
		.child(
			v_flex()
				.w_full()
				.gap(px(12.))
				.child(
					h_flex()
						.id(reg("deadlines:coming-head"))
						.w_full()
						.min_h(px(48.))
						.flex_wrap()
						.items_center()
						.gap(px(10.))
						.child(div().flex_1().min_w(px(140.)).child(Words::new("Coming up", Role::Display, text_one).named(PAGE, "coming-title")))
						.child(ask_btn)
						.child(add_btn)
						.test_support(),
				)
				.children(waiting_el)
				.child(coming_content),
		)
		.children(past_section)
		.into_any_element()
}

fn culled_card_grid(
	name: &'static str,
	count: usize,
	two_col: bool,
	cull: Option<(ViewportBand, f32)>,
	mut render_item: impl FnMut(usize, &mut Window, &mut App) -> AnyElement,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let cols = if two_col { 2 } else { 1 };
	let row_count = count.div_ceil(cols);
	let render_row = |row_idx: usize, render_item: &mut dyn FnMut(usize, &mut Window, &mut App) -> AnyElement, window: &mut Window, cx: &mut App| -> AnyElement {
		if !two_col {
			return render_item(row_idx, window, cx);
		}
		let left = render_item(row_idx * 2, window, cx);
		let right = (row_idx * 2 + 1 < count).then(|| render_item(row_idx * 2 + 1, window, cx));
		match right {
			Some(right) => h_flex().w_full().items_stretch().gap(px(24.)).child(div().flex_1().min_w_0().child(left)).child(div().flex_1().min_w_0().child(right)).into_any_element(),
			None => h_flex().w_full().items_stretch().gap(px(24.)).child(div().flex_1().min_w_0().child(left)).child(div().flex_1().min_w_0()).into_any_element(),
		}
	};
	if let Some((band, start_y)) = cull {
		let plan = plan_viewport(row_count, start_y, band, |_| (DEADLINE_ROW_PITCH, false));
		let mut rows = Vec::with_capacity(plan.len());
		for slot in plan {
			match slot {
				ViewportSlot::Gap(h) => rows.push(div().w_full().h(px(h)).flex_none().into_any_element()),
				ViewportSlot::Item(r) => rows.push(div().w_full().when(r + 1 < row_count, |d| d.pb(px(24.))).child(render_row(r, &mut render_item, window, cx)).into_any_element()),
			}
		}
		return v_flex().id(reg(name)).w_full().children(rows).test_support().into_any_element();
	}
	let rows: Vec<AnyElement> = (0..row_count).map(|r| render_row(r, &mut render_item, window, cx)).collect();
	v_flex().id(reg(name)).w_full().gap(px(24.)).children(rows).test_support().into_any_element()
}

fn deadline_row(
	model: &DeadlinesModel,
	d: &SpaceDeadlineRecord,
	progress: Option<&DeadlineProgress>,
	(has_sheet, pale, done_busy): (bool, bool, bool),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let block_el = deadline_block(PAGE, d, (model.color_index, model.now_ms, BlockSize::List, pale), window, cx);
	let tokens = &cx.look().tokens;
	let sub_line = deadline_line(d, progress, model.now_ms);
	let show_sheet = d.kind.as_ref() != "interview";
	let sheet_btn = show_sheet.then(|| {
		let label = if has_sheet { "Cheat sheet" } else { "Make cheat sheet" };
		keys::own_press(
			keys::quiet(PAGE, &format!("sheet-{}", d.id), label, cx)
				.h(tokens.size.small_key)
				.on_click(go_to(&model.frame, Place::CheatSheet(d.id.clone()), window)),
		)
	});
	let (p_done, dl_id, next_done) = (model.page.clone(), d.id.clone(), !d.done);
	let done_label = if d.done { "Undo" } else { "Mark done" };
	let mut done_btn = keys::quiet(PAGE, &format!("done-{}", d.id), done_label, cx).h(tokens.size.small_key);
	if done_busy {
		done_btn = done_btn.opacity(0.45);
	} else {
		done_btn = done_btn.on_click(move |_, _, cx| p_done.update(cx, |p, cx| p.toggle_done(dl_id.clone(), next_done, cx)));
	}
	let done_btn = keys::own_press(done_btn);

	let name_color = if d.done { tokens.text.three } else { tokens.text.one };
	let spot = tokens.spaces[model.color_index % tokens.spaces.len()].spot;
	let open_key = Key::new(ctl(PAGE, &format!("open-{}", d.id)), KeyKind::Flat)
		.row_accent(spot)
		.flex_1()
		.min_w_0()
		.h_full()
		.px(px(24.))
		.py(px(12.))
		.gap(px(24.))
		.corner(px(0.))
		.items_center()
		.child(
			v_flex()
				.flex_1()
				.min_w_0()
				.gap(px(3.))
				.child(Words::new(d.name.clone(), Role::Title, name_color).named(PAGE, &format!("name-{}", d.id)).cut())
				.child(Words::new(sub_line, Role::Ui, tokens.text.two).named(PAGE, &format!("sub-{}", d.id)).wraps()),
		)
		.child(
			h_flex()
				.flex_none()
				.items_center()
				.gap(px(10.))
				.children(sheet_btn)
				.child(done_btn)
				.child(PixelIcon::new(PixelGlyph::Chevron).color(tokens.text.one)),
		)
		.on_click(go_to(&model.frame, Place::Deadline(d.id.clone()), window));

	// Completed or overdue cards carry a grey left tile, so keep their sheet neutral without a
	// competing space-color bottom accent strip.
	let card_color = (!d.done && !is_overdue(d, model.now_ms)).then_some(model.color_index);
	sheet(card_color, cx)
		.id(reg(&format!("deadlines:row-{}", d.id)))
		.flex()
		.flex_row()
		.items_stretch()
		.w_full()
		.h_full()
		.min_h(px(84.))
		.min_w_0()
		.overflow_hidden()
		.child(block_el)
		.child(open_key)
		.test_support()
		.into_any_element()
}

fn waiting_row(page: &Entity<DeadlinesPage>, waiting: &WaitingDeadlineRecord, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let p = page.clone();
	let seed = seed_from_waiting(waiting);
	let add_btn = keys::plain(PAGE, "waiting-add-date", "Add the date", cx)
		.on_click(move |_, window, cx| p.update(cx, |p, cx| p.open_add(Some(seed.clone()), window, cx)));

	h_flex()
		.id(reg("deadlines:waiting"))
		.relative()
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(14.))
		.px(px(24.))
		.py(px(16.))
		.bg(tokens.surface.sheet)
		.child(dashed_outline(tokens.surface.border))
		.child(
			v_flex()
				.flex_1()
				.min_w(px(200.))
				.gap(px(4.))
				.child(Words::new(waiting.name.clone(), Role::Title, tokens.text.one).named(PAGE, "waiting-name"))
				.child(Words::new("Waiting for a date. Add the date when you have it.", Role::Ui, tokens.text.two).named(PAGE, "waiting-reason").wraps()),
		)
		.child(add_btn)
		.test_support()
		.into_any_element()
}

fn gap_row(
	page: &Entity<DeadlinesPage>,
	gap: &Gap,
	color_index: usize,
	gap_busy: Option<&SharedString>,
	gap_errors: &HashMap<SharedString, SharedString>,
	now_ms: i64,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let title = gap.label.clone().or_else(|| gap.name.clone()).unwrap_or_else(|| "Missing deadline".to_owned());
	let when = gap_due_ms(gap).map(|due| crate::kit::deadlines::model::count_block_parts(due, now_ms));
	let block_el = count_block(
		PAGE,
		(&format!("gap-n-{}", gap.key), &format!("gap-u-{}", gap.key)),
		(when.as_ref().map_or("?".into(), |(n, _)| n.clone().into()), when.map_or("missing".into(), |(_, u)| u.into())),
		// The gap row is a square dashed box, not a sheet, so its block keeps square corners.
		(tokens.surface.page, tokens.text.one, None),
		BlockSize::List,
		cx,
	);

	let busy = gap_busy.is_some();
	let (p_ans, key_ss) = (page.clone(), SharedString::from(gap.key.clone()));
	let mut answer_btn = keys::quiet(PAGE, &format!("gap-answer-{}", gap.key), gap.answer.clone(), cx).h(tokens.size.small_key);
	if !busy {
		answer_btn = answer_btn.on_click(move |_, _, cx| p_ans.update(cx, |p, cx| p.answer_gap(key_ss.clone(), cx)));
	}
	let p_add = page.clone();
	let seed = seed_from_gap(gap);
	let mut add_btn = keys::plain(PAGE, &format!("gap-add-{}", gap.key), "Add it myself", cx).h(tokens.size.small_key);
	if !busy {
		add_btn = add_btn.on_click(move |_, window, cx| p_add.update(cx, |p, cx| p.open_add(Some(seed.clone()), window, cx)));
	}
	let err_el = gap_errors
		.get(gap.key.as_str())
		.map(|msg| Words::new(msg.clone(), Role::Ui, tokens.status.wrong).named(PAGE, &format!("gap-err-{}", gap.key)).wraps());

	let dash_color = tokens.spaces[color_index % tokens.spaces.len()].fill;
	h_flex()
		.id(reg(&format!("deadlines:gap-{}", gap.key)))
		.relative()
		.w_full()
		.h_full()
		.min_h(px(84.))
		.min_w_0()
		.items_center()
		.overflow_hidden()
		.child(block_el)
		.child(
			v_flex()
				.flex_1()
				.min_w_0()
				.px(px(24.))
				.py(px(12.))
				.gap(px(3.))
				.child(Words::new(title, Role::Title, tokens.text.one).named(PAGE, &format!("gap-title-{}", gap.key)).wraps())
				.child(err_el.unwrap_or_else(|| Words::new(gap.line.clone(), Role::Ui, tokens.text.two).named(PAGE, &format!("gap-detail-{}", gap.key)).wraps())),
		)
		.child(h_flex().flex_none().items_center().gap(px(10.)).pr(px(24.)).child(answer_btn).child(add_btn))
		// Drawn last, so the outline runs over the count block too (`lh-dashed` is an outline).
		.child(dashed_outline(dash_color))
		.test_support()
		.into_any_element()
}
