//! One Window `"What's on it"` glass panel on the Deadline detail page:
//! - Header row: `"What's on it"` left + `Pick files` key right (or both actions below when empty),
//!   then where the teacher found the list, when it said so.
//! - Clean checklist rows with check squares (clicking toggles file inclusion), plus recessed
//!   `"Not on it, but before ..."` suggestions, the rest behind `"Show N left out"`, and
//!   `Ask <teacher> to check`.

use std::collections::HashMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, div, px};
use gs_core::spaces::deadline_requests::RequestKind;

use super::material::{DeadlineMaterial, MaterialDay};
use super::model::{DETAIL_PAGE, month_day};
use crate::frame::Frame;
use crate::kit::ctl;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::reg;
use crate::kit::sheet::{inset, sheet};
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::deadline_detail::DeadlineDetailPage;
use crate::records::deadlines_page::SpaceDeadlineRecord;
use crate::records::files::{FileCoverage, SpaceFile};

/// Rendering inputs for `covers_sheet`.
pub(crate) struct CoversSpec<'a> {
	pub(crate) frame: &'a Entity<Frame>,
	pub(crate) page: &'a Entity<DeadlineDetailPage>,
	pub(crate) space_id: &'a SharedString,
	pub(crate) deadline: &'a SpaceDeadlineRecord,
	pub(crate) files: &'a [SpaceFile],
	pub(crate) coverage: &'a HashMap<SharedString, FileCoverage>,
	pub(crate) material: &'a DeadlineMaterial,
	pub(crate) teacher_name: &'a str,
	pub(crate) show_left_out: bool,
	pub(crate) saving: bool,
	pub(crate) requesting: bool,
	pub(crate) request_line: Option<String>,
}

/// Draws the `"What's on it"` glass panel for the Deadline detail page.
pub(crate) fn covers_sheet(spec: CoversSpec<'_>, cx: &mut App) -> AnyElement {
	if spec.deadline.file_ids.is_empty() {
		return empty_covers_section(&spec, cx);
	}
	let tokens = &cx.look().tokens;
	let before = if spec.deadline.kind.as_ref() == "exam" { "before the exam" } else { "before it's due" };

	let p_pick = spec.page.clone();
	let pick_btn = keys::plain(DETAIL_PAGE, "covers-pick", "Pick files", cx)
		.on_click(move |_, window, cx| p_pick.update(cx, |p, cx| p.open_edit(window, cx)));

	let by_id: HashMap<&str, &SpaceFile> = spec.files.iter().map(|f| (f.id.as_ref(), f)).collect();
	let checklist_rows: Vec<AnyElement> = spec
		.deadline
		.file_ids
		.iter()
		.filter_map(|fid| by_id.get(fid.as_ref()).copied())
		.map(|file| file_checklist_row(&spec, file, cx))
		.collect();

	let not_included = (!spec.material.not_included.is_empty())
		.then(|| not_included_box(spec.page, &spec.material.not_included, before, spec.saving, cx));
	let (left_toggle, left_out_list) = left_out_parts(&spec, cx);
	let ask_btn = ask_key(&spec, format!("Ask {} to check", spec.teacher_name), cx);
	let foot = h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap(px(8.))
		.pt(px(4.))
		.child(h_flex().items_center().gap(px(8.)).children(left_toggle))
		.child(ask_btn);

	let source = spec
		.deadline
		.source
		.as_ref()
		.map(|source| Words::new(format!("From {source}"), Role::Ui, tokens.text.two).named(DETAIL_PAGE, "covers-source").wraps());
	let req_line = spec
		.request_line
		.map(|line| Words::new(line, Role::Ui, tokens.text.two).named(DETAIL_PAGE, "covers-req-line").wraps());

	sheet(cx)
		.id(reg("deadline:covers"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(22.))
		.py(px(20.))
		.gap(px(14.))
		.child(
			h_flex()
				.w_full()
				.items_center()
				.justify_between()
				.gap(px(12.))
				.child(Words::new("What's on it", Role::Section, tokens.text.one).medium().named(DETAIL_PAGE, "covers-title"))
				.child(pick_btn),
		)
		.children(source)
		.child(v_flex().w_full().gap(px(2.)).children(checklist_rows))
		.children(not_included)
		.child(foot)
		.children(req_line)
		.children(left_out_list)
		.test_support()
		.into_any_element()
}

fn file_checklist_row(spec: &CoversSpec<'_>, file: &SpaceFile, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let check_box = {
		let p = spec.page.clone();
		let fid = file.id.clone();
		let saving = spec.saving;
		let mut btn = Key::new(ctl(DETAIL_PAGE, &format!("cov-toggle-{}", file.id)), KeyKind::Row)
			.ml(px(-11.))
			.size(tokens.size.key)
			.justify_center()
			.tip("Leave out of deadline")
			.aria_label(format!("Leave {} out of deadline", file.name))
			.child(
				div()
					.size(px(18.))
					.rounded(tokens.radius.mark_key)
					.bg(tokens.surface.track)
					.flex()
					.items_center()
					.justify_center()
					.child(Icon::new(IconName::Check).size(px(12.)).text_color(tokens.text.one)),
			);
		if !saving {
			btn = btn.on_click(move |_, _, cx| p.update(cx, |p, cx| p.save_files(vec![fid.clone()], false, cx)));
		}
		btn
	};

	let meta_text = spec
		.coverage
		.get(&file.id)
		.filter(|c| c.facts > 0)
		.map(|c| format!("{} of {} facts", c.in_lessons, c.facts));

	let open_frame = spec.frame.clone();
	let open_space = spec.space_id.clone();
	let open_fid = file.id.clone();
	let name_key = Key::new(ctl(DETAIL_PAGE, &format!("cov-open-{}", file.id)), KeyKind::Row)
		.flex_1()
		.min_w_0()
		.min_h(tokens.size.key)
		.px(px(6.))
		// The key's glass reaches past its words, so the facts end at the sheet's own edge.
		.mr(px(-6.))
		.py(px(4.))
		.gap(px(12.))
		.justify_between()
		.child(div().flex_1().min_w_0().child(Words::new(file.name.clone(), Role::Ui, tokens.text.one).named(DETAIL_PAGE, &format!("cov-name-{}", file.id)).wraps()))
		.children(meta_text.map(|m| div().flex_none().child(Words::new(m, Role::Ui, tokens.text.two).named(DETAIL_PAGE, &format!("cov-meta-{}", file.id)))))
		.on_click(move |_, _, cx| open_frame.update(cx, |f, cx| f.open_space_file(open_space.clone(), open_fid.clone(), 1, cx)));

	h_flex()
		.w_full()
		.min_w_0()
		.items_center()
		.gap(px(8.))
		.child(check_box)
		.child(name_key)
		.into_any_element()
}

/// The key that asks the teacher what the deadline covers, off while a request runs.
fn ask_key(spec: &CoversSpec<'_>, words: String, cx: &App) -> Key {
	let p = spec.page.clone();
	keys::plain(DETAIL_PAGE, "covers-ask", words, cx)
		.disabled(spec.requesting)
		.on_click(move |_, _, cx| p.update(cx, |p, cx| p.request(RequestKind::Coverage, cx)))
}

/// The key that shows or hides what was left out, and its rows while they show. A panel with no
/// file on it has them too, so the last file left out can be added back.
fn left_out_parts(spec: &CoversSpec<'_>, cx: &App) -> (Option<Key>, Option<AnyElement>) {
	let left_out = &spec.material.left_out;
	if left_out.is_empty() {
		return (None, None);
	}
	let p = spec.page.clone();
	let action = if spec.show_left_out { "Hide" } else { "Show" };
	let toggle = keys::plain(DETAIL_PAGE, "left-out-toggle", format!("{action} {} left out", left_out.len()), cx)
		.on_click(move |_, _, cx| p.update(cx, DeadlineDetailPage::toggle_left_out));
	(Some(toggle), spec.show_left_out.then(|| left_out_rows(spec.page, left_out, spec.saving, cx)))
}

fn empty_covers_section(spec: &CoversSpec<'_>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let message = if let Some(line) = &spec.request_line {
		Some(Words::new(line.clone(), Role::Body, tokens.text.two).named(DETAIL_PAGE, "covers-req-line").wraps())
	} else if !spec.requesting {
		Some(
			Words::new(
				format!("Nothing is linked yet. {} can work it out from your files, like a practice exam or the syllabus.", spec.teacher_name),
				Role::Body,
				tokens.text.two,
			)
			.named(DETAIL_PAGE, "covers-empty")
			.wraps(),
		)
	} else {
		None
	};
	let p_pick = spec.page.clone();
	let ask_btn = ask_key(spec, format!("Ask {}", spec.teacher_name), cx);
	let pick_btn = keys::plain(DETAIL_PAGE, "covers-pick", "Pick files", cx)
		.on_click(move |_, window, cx| p_pick.update(cx, |p, cx| p.open_edit(window, cx)));
	let (left_toggle, left_out_list) = left_out_parts(spec, cx);
	sheet(cx)
		.id(reg("deadline:covers"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(22.))
		.py(px(20.))
		.gap(px(14.))
		.child(Words::new("What's on it", Role::Section, tokens.text.one).medium().named(DETAIL_PAGE, "covers-title"))
		.children(message)
		.child(h_flex().flex_wrap().items_center().gap(px(8.)).child(ask_btn).child(pick_btn).children(left_toggle))
		.children(left_out_list)
		.test_support()
		.into_any_element()
}

fn not_included_box(page: &Entity<DeadlineDetailPage>, days: &[MaterialDay], before: &str, saving: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let leave_all = (days.len() > 1).then(|| {
		let p = page.clone();
		let all_ids: Vec<SharedString> = days.iter().flat_map(|d| d.file_ids.iter().cloned()).collect();
		let mut btn = keys::plain(DETAIL_PAGE, "leave-all-out", "Leave all out", cx);
		if !saving {
			btn = btn.on_click(move |_, _, cx| p.update(cx, |p, cx| p.save_files(all_ids.clone(), false, cx)));
		}
		btn
	});
	let rows: Vec<AnyElement> = days
		.iter()
		.map(|day| {
			let (p_add, p_leave, ids_add, ids_leave) = (page.clone(), page.clone(), day.file_ids.clone(), day.file_ids.clone());
			let mut add_btn = keys::plain(DETAIL_PAGE, &format!("add-day-{}", day.key), "Add", cx).aria_label(format!("Add {}", day.title));
			let mut leave_btn = keys::plain(DETAIL_PAGE, &format!("leave-day-{}", day.key), "Leave out", cx).aria_label(format!("Leave out {}", day.title));
			if !saving {
				add_btn = add_btn.on_click(move |_, _, cx| p_add.update(cx, |p, cx| p.save_files(ids_add.clone(), true, cx)));
				leave_btn = leave_btn.on_click(move |_, _, cx| p_leave.update(cx, |p, cx| p.save_files(ids_leave.clone(), false, cx)));
			}
			let actions = h_flex().flex_none().gap(px(6.)).child(add_btn).child(leave_btn).into_any_element();
			day_suggestion_row(day, Some(actions), cx)
		})
		.collect();
	inset(cx)
		.id(reg("deadline:not-included"))
		.flex()
		.flex_col()
		.w_full()
		.p(px(14.))
		.gap(px(8.))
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
			let mut btn = keys::plain(DETAIL_PAGE, &format!("add-back-{}", day.key), "Add back", cx).aria_label(format!("Add back {}", day.title));
			if !saving {
				btn = btn.on_click(move |_, _, cx| p.update(cx, |p, cx| p.save_files(ids.clone(), true, cx)));
			}
			day_suggestion_row(day, Some(btn.into_any_element()), cx)
		})
		.collect();
	v_flex().id(reg("deadline:left-out")).w_full().gap(px(4.)).children(rows).test_support().into_any_element()
}

fn day_suggestion_row(day: &MaterialDay, actions: Option<AnyElement>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let date_el = day
		.date
		.as_deref()
		.map(|d| div().w(px(56.)).flex_none().child(Words::new(month_day(d), Role::Count, tokens.text.two).named(DETAIL_PAGE, &format!("dd-{}", day.key))));
	h_flex()
		.w_full()
		.min_w_0()
		.items_center()
		.gap(px(10.))
		.py(px(4.))
		.children(date_el)
		.child(div().flex_1().min_w_0().child(Words::new(day.title.clone(), Role::Ui, tokens.text.one).named(DETAIL_PAGE, &format!("dt-{}", day.key)).cut()))
		.children(actions)
		.into_any_element()
}
