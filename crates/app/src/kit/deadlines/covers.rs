//! Quiet "What's on it" (`CoversSheet`) card on the Deadline detail page:
//! week-grouped covered days, "Not on it, but before ..." highlight with Add / Leave out /
//! Leave all out, collapsible "N left out" with Add back, Add files link, and Ask teacher to check.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::spaces::deadline_requests::RequestKind;

use super::material::{DayState, DeadlineMaterial, MaterialDay, material_summary};
use super::model::{DETAIL_PAGE, month_day};
use crate::frame::{Frame, go_to};
use crate::kit::keys;
use crate::kit::reg;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::deadline_detail::DeadlineDetailPage;
use crate::pages::{Place, SpacePage};
use crate::records::deadlines_page::SpaceDeadlineRecord;

/// Rendering inputs for `covers_sheet`.
pub(crate) struct CoversSpec<'a> {
	pub(crate) frame: &'a Entity<Frame>,
	pub(crate) page: &'a Entity<DeadlineDetailPage>,
	pub(crate) space_id: &'a SharedString,
	pub(crate) color_index: usize,
	pub(crate) deadline: &'a SpaceDeadlineRecord,
	pub(crate) material: &'a DeadlineMaterial,
	pub(crate) teacher_name: &'a str,
	pub(crate) show_left_out: bool,
	pub(crate) saving: bool,
	pub(crate) requesting: bool,
	pub(crate) request_line: Option<String>,
}

/// Draws the "What's on it" card for a deadline.
pub(crate) fn covers_sheet(spec: CoversSpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	if spec.deadline.file_ids.is_empty() {
		return empty_covers_card(&spec, cx);
	}
	let before = if spec.deadline.kind.as_ref() == "exam" { "before the exam" } else { "before it's due" };
	let summary = match &spec.deadline.source {
		Some(src) => format!("{}. From {src}", material_summary(spec.material)),
		None => material_summary(spec.material),
	};

	let weeks: Vec<AnyElement> = spec.material.weeks.iter().map(|w| day_group(&format!("Week {}", w.number), &w.days, cx)).collect();
	let undated = (!spec.material.undated.is_empty()).then(|| day_group("Other", &spec.material.undated, cx));
	let not_included = (!spec.material.not_included.is_empty()).then(|| not_included_box(spec.page, &spec.material.not_included, before, spec.saving, cx));
	let all_accounted = (spec.material.not_included.is_empty() && spec.deadline.kind.as_ref() != "interview").then(|| {
		let text_two = cx.look().tokens.text.two;
		h_flex()
			.w_full()
			.items_center()
			.gap(px(8.))
			.child(day_mark(DayState::Ready, false, cx))
			.child(Words::new(format!("Every day {before} is on it or left out."), Role::Ui, text_two).named(DETAIL_PAGE, "all-accounted").wraps())
	});
	let left_out_list = (spec.show_left_out && !spec.material.left_out.is_empty()).then(|| left_out_rows(spec.page, &spec.material.left_out, spec.saving, cx));
	let foot = covers_footer(&spec, window, cx);
	let p_pick = spec.page.clone();
	let pick_btn = keys::quiet(DETAIL_PAGE, "covers-pick", "Pick files", cx).on_click(move |_, window, cx| p_pick.update(cx, |p, cx| p.open_edit(window, cx)));
	let tokens = &cx.look().tokens;
	let req_line = spec.request_line.map(|line| Words::new(line, Role::Ui, tokens.text.two).named(DETAIL_PAGE, "covers-req-line").wraps());

	sheet(Some(spec.color_index), cx)
		.id(reg("deadline:covers"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(14.))
		.child(
			h_flex()
				.w_full()
				.min_h(px(48.))
				.items_center()
				.justify_between()
				.gap(px(8.))
				.child(Words::new("What's on it", Role::Display, tokens.text.one).named(DETAIL_PAGE, "covers-title"))
				.child(pick_btn),
		)
		.child(Words::new(summary, Role::Ui, tokens.text.two).named(DETAIL_PAGE, "covers-summary").wraps())
		.child(v_flex().w_full().gap(px(8.)).children(weeks).children(undated))
		.children(not_included)
		.children(all_accounted)
		.child(foot)
		.children(req_line)
		.children(left_out_list)
		.test_support()
		.into_any_element()
}

fn empty_covers_card(spec: &CoversSpec<'_>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let message = if let Some(line) = &spec.request_line {
		Some(Words::new(line.clone(), Role::Body, tokens.text.two).named(DETAIL_PAGE, "covers-req-line").wraps())
	} else if !spec.requesting {
		Some(
			Words::new(format!("Nothing is linked yet. {} can work it out from your files, like a practice exam or the syllabus.", spec.teacher_name), Role::Body, tokens.text.two)
				.named(DETAIL_PAGE, "covers-empty")
				.wraps(),
		)
	} else {
		None
	};
	let (p_ask, p_pick) = (spec.page.clone(), spec.page.clone());
	let mut ask_btn = keys::plain(DETAIL_PAGE, "covers-ask", format!("Ask {}", spec.teacher_name), cx);
	if !spec.requesting {
		ask_btn = ask_btn.on_click(move |_, _, cx| p_ask.update(cx, |p, cx| p.request(RequestKind::Coverage, cx)));
	}
	let pick_btn = keys::plain(DETAIL_PAGE, "covers-pick", "Pick files", cx).on_click(move |_, window, cx| p_pick.update(cx, |p, cx| p.open_edit(window, cx)));
	sheet(Some(spec.color_index), cx)
		.id(reg("deadline:covers"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(12.))
		.child(Words::new("What's on it", Role::Display, tokens.text.one).named(DETAIL_PAGE, "covers-title"))
		.children(message)
		.child(h_flex().flex_wrap().gap(px(8.)).child(ask_btn).child(pick_btn))
		.test_support()
		.into_any_element()
}

fn covers_footer(spec: &CoversSpec<'_>, window: &Window, cx: &App) -> AnyElement {
	let left_toggle = (!spec.material.left_out.is_empty()).then(|| {
		let p = spec.page.clone();
		let action = if spec.show_left_out { "Hide" } else { "Show" };
		keys::quiet(DETAIL_PAGE, "left-out-toggle", format!("{} left out, {action}", spec.material.left_out.len()), cx)
			.on_click(move |_, _, cx| p.update(cx, DeadlineDetailPage::toggle_left_out))
	});
	let add_files = keys::plain(DETAIL_PAGE, "covers-add-files", "Add files", cx)
		.on_click(go_to(spec.frame, Place::Space { id: spec.space_id.clone(), page: SpacePage::Files }, window));
	let p_ask = spec.page.clone();
	let mut ask_btn = keys::plain(DETAIL_PAGE, "covers-ask", format!("Ask {} to check", spec.teacher_name), cx);
	if !spec.requesting {
		ask_btn = ask_btn.on_click(move |_, _, cx| p_ask.update(cx, |p, cx| p.request(RequestKind::Coverage, cx)));
	}
	h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(8.))
		.children(left_toggle)
		.child(div().flex_1())
		.child(add_files)
		.child(ask_btn)
		.into_any_element()
}

fn not_included_box(page: &Entity<DeadlineDetailPage>, days: &[MaterialDay], before: &str, saving: bool, cx: &App) -> AnyElement {
	let leave_all = (days.len() > 1).then(|| {
		let p = page.clone();
		let all_ids: Vec<SharedString> = days.iter().flat_map(|d| d.file_ids.iter().cloned()).collect();
		let mut btn = keys::plain(DETAIL_PAGE, "leave-all-out", "Leave all out", cx).h(px(26.));
		if !saving {
			btn = btn.on_click(move |_, _, cx| p.update(cx, |p, cx| p.save_files(all_ids.clone(), false, cx)));
		}
		btn
	});
	let rows: Vec<AnyElement> = days
		.iter()
		.map(|day| {
			let (p_add, p_leave, ids_add, ids_leave) = (page.clone(), page.clone(), day.file_ids.clone(), day.file_ids.clone());
			let mut add_btn = keys::plain(DETAIL_PAGE, &format!("add-day-{}", day.key), "Add", cx).h(px(26.));
			let mut leave_btn = keys::plain(DETAIL_PAGE, &format!("leave-day-{}", day.key), "Leave out", cx).h(px(26.));
			if !saving {
				add_btn = add_btn.on_click(move |_, _, cx| p_add.update(cx, |p, cx| p.save_files(ids_add.clone(), true, cx)));
				leave_btn = leave_btn.on_click(move |_, _, cx| p_leave.update(cx, |p, cx| p.save_files(ids_leave.clone(), false, cx)));
			}
			let actions = h_flex().flex_none().gap(px(6.)).child(add_btn).child(leave_btn).into_any_element();
			day_row(day, true, Some(actions), cx)
		})
		.collect();
	let tokens = &cx.look().tokens;
	v_flex()
		.id(reg("deadline:not-included"))
		.w_full()
		.p(px(12.))
		.gap(px(8.))
		.rounded(tokens.radius.field)
		.bg(tokens.surface.page)
		.border_1()
		.border_color(tokens.surface.border)
		.child(
			h_flex()
				.w_full()
				.items_center()
				.justify_between()
				.gap(px(8.))
				.child(Words::new(format!("Not on it, but {before}"), Role::Key, tokens.text.one).named(DETAIL_PAGE, "not-incl-head"))
				.children(leave_all),
		)
		.children(rows)
		.test_support()
		.into_any_element()
}

fn left_out_rows(page: &Entity<DeadlineDetailPage>, days: &[MaterialDay], saving: bool, cx: &App) -> AnyElement {
	let rows: Vec<AnyElement> = days
		.iter()
		.map(|day| {
			let (p, ids) = (page.clone(), day.file_ids.clone());
			let mut btn = keys::plain(DETAIL_PAGE, &format!("add-back-{}", day.key), "Add back", cx).h(px(26.));
			if !saving {
				btn = btn.on_click(move |_, _, cx| p.update(cx, |p, cx| p.save_files(ids.clone(), true, cx)));
			}
			day_row(day, true, Some(btn.into_any_element()), cx)
		})
		.collect();
	v_flex().id(reg("deadline:left-out")).w_full().gap(px(4.)).children(rows).test_support().into_any_element()
}

fn day_group(label: &str, days: &[MaterialDay], cx: &App) -> AnyElement {
	let text_one = cx.look().tokens.text.one;
	let rows: Vec<AnyElement> = days.iter().map(|d| day_row(d, false, None, cx)).collect();
	h_flex()
		.w_full()
		.min_w_0()
		.items_start()
		.gap(px(8.))
		.py(px(4.))
		.child(div().w(px(70.)).flex_none().py(px(5.)).child(Words::new(label.to_owned(), Role::Count, text_one).named(DETAIL_PAGE, &format!("wk-{}", label.replace(' ', "-")))))
		.child(v_flex().flex_1().min_w_0().children(rows))
		.into_any_element()
}

fn day_row(day: &MaterialDay, open: bool, actions: Option<AnyElement>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let date_el = day.date.as_deref().map(|d| div().w(px(56.)).flex_none().child(Words::new(month_day(d), Role::Count, tokens.text.two).named(DETAIL_PAGE, &format!("dd-{}", day.key))));
	let parts_text = if day.state == DayState::Failed {
		DayState::Failed.word().to_owned()
	} else if day.state == DayState::Info && day.parts.is_empty() {
		DayState::Info.word().to_owned()
	} else {
		day.parts.join(", ")
	};
	let parts_color = if day.state == DayState::Failed { tokens.status.wrong } else { tokens.text.two };
	let parts_el = (!parts_text.is_empty()).then(|| Words::new(parts_text, Role::Ui, parts_color).named(DETAIL_PAGE, &format!("dp-{}", day.key)).cut());
	h_flex()
		.w_full()
		.min_w_0()
		.items_center()
		.gap(px(10.))
		.py(px(5.))
		.child(day_mark(day.state, open, cx))
		.children(date_el)
		.child(div().flex_1().min_w_0().child(Words::new(day.title.clone(), Role::Ui, tokens.text.one).named(DETAIL_PAGE, &format!("dt-{}", day.key)).cut()))
		.children(parts_el)
		.children(actions)
		.into_any_element()
}

fn day_mark(state: DayState, open: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	if open || state == DayState::Info {
		return div().size(px(15.)).flex_none().rounded(px(3.)).bg(tokens.surface.track).into_any_element();
	}
	match state {
		DayState::Ready => div()
			.size(px(15.))
			.flex_none()
			.rounded(px(3.))
			.bg(tokens.status.right)
			.flex()
			.items_center()
			.justify_center()
			.child(Icon::new(IconName::Check).size(px(10.)).text_color(tokens.text.on_main))
			.into_any_element(),
		DayState::Failed => div()
			.size(px(15.))
			.flex_none()
			.rounded(px(3.))
			.bg(tokens.status.wrong)
			.flex()
			.items_center()
			.justify_center()
			.child(Icon::new(IconName::Close).size(px(10.)).text_color(tokens.text.on_main))
			.into_any_element(),
		DayState::Reading => div().size(px(15.)).flex_none().rounded(px(3.)).bg(tokens.status.soon).into_any_element(),
		DayState::Info => div().size(px(15.)).flex_none().rounded(px(3.)).bg(tokens.surface.track).into_any_element(),
	}
}
