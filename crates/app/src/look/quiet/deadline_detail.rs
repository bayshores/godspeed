//! One Window Deadline detail page (`Place::Deadline(id)`):
//! Two-column glass layout on wide windows (`>= 1100 px` at the usual text size), stacked single column on narrow:
//! - Left column: title, timing status ("In 3 days", "6 days late", "Done"), date line,
//!   glass action buttons (`Study` / `Work on it`, `Mark done` / `Mark open`), and optional
//!   italic `About` note.
//! - Right column: glass panels for `Mocks` (when present or opening), `Problems` (homework,
//!   with problem steps), `What to study` (with readiness bar), `What's on it`, and `Lessons`
//!   (when 2+).

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, FontWeight, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::contracts::ideas::IdeaPick;
use gs_core::spaces::deadline_requests::RequestKind;
use gs_core::study::homework::has_problems;

use crate::derive::deadline_keys::{can_study, can_work_on};
use crate::frame::{Frame, act};
use crate::kit::corner_room;
use crate::kit::deadlines::cards::{deadline_lessons_card, homework_card};
use crate::kit::deadlines::covers::{CoversSpec, covers_sheet};
use crate::kit::deadlines::model::{DETAIL_PAGE, is_overdue, request_doing, request_failed_line, status_line, when_line};
use crate::kit::deadlines::path_mocks::{PathSpec, mocks_panel, read_failed, what_to_study_section};
use crate::kit::gone::LEAVE;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::placeholder::block;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::pages::deadline_detail::DeadlineDetailPage;
use crate::records::Read;
use crate::records::deadlines_page::DeadlineDetailData;

const WIDE_SPAN: f32 = 1140.;
const NARROW_MAX: f32 = 640.;
const COLUMN_GAP: f32 = 48.;
const TWO_COLUMN_FROM: f32 = 1100.;

/// Everything needed to draw the Deadline detail page for a room.
pub(crate) struct DeadlineDetailModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<DeadlineDetailPage>,
	pub(crate) color_index: usize,
	pub(crate) teacher: SharedString,
	pub(crate) now_ms: i64,
}

struct DetailSnap {
	record: Read<Option<Rc<DeadlineDetailData>>>,
	show_left_out: bool,
	saving: bool,
	save_error: Option<SharedString>,
	request_busy: bool,
	ask_error: Option<(RequestKind, SharedString)>,
	mock_box_open: bool,
}

/// Renders the Deadline detail page in a two-column glass layout on wide windows and one column on narrow.
pub(crate) fn deadline_detail(model: &DeadlineDetailModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let side = cx.look().tokens.space.page_side.at(room.width);
	let snap = {
		let s = model.page.read(cx);
		DetailSnap {
			record: s.record.clone(),
			show_left_out: s.show_left_out,
			saving: s.saving,
			save_error: s.save_error.clone(),
			request_busy: s.request_busy,
			ask_error: s.ask_error.clone(),
			mock_box_open: s.mock_box_open,
		}
	};

	let body: AnyElement = match &snap.record {
		Read::Waiting { .. } => v_flex()
			.w_full()
			.max_w(px(NARROW_MAX))
			.mx_auto()
			.gap(px(16.))
			.child(block(px(560.), px(120.), cx))
			.child(block(px(560.), px(200.), cx))
			.into_any_element(),
		Read::Failed(_) => {
			let p = model.page.clone();
			let text_two = cx.look().tokens.text.two;
			sheet(cx)
				.flex()
				.flex_col()
				.w_full()
				.max_w(px(480.))
				.mx_auto()
				.px(px(22.))
				.py(px(20.))
				.gap(px(12.))
				.child(Words::new("Couldn't load this deadline.", Role::Body, text_two).named(DETAIL_PAGE, "load-failed"))
				.child(h_flex().child(keys::plain(DETAIL_PAGE, "retry", "Try again", cx).on_click(move |_, _, cx| p.update(cx, DeadlineDetailPage::reload))))
				.into_any_element()
		}
		Read::Ready(None) => {
			let text_two = cx.look().tokens.text.two;
			sheet(cx)
				.flex()
				.flex_col()
				.w_full()
				.max_w(px(480.))
				.mx_auto()
				.px(px(22.))
				.py(px(20.))
				.gap(px(12.))
				.child(Words::new("This deadline was removed.", Role::Body, text_two).named(DETAIL_PAGE, "removed"))
				.child(h_flex().child(keys::plain(DETAIL_PAGE, "leave", LEAVE, cx).on_click(act(&model.frame, window, Frame::go_start))))
				.into_any_element()
		}
		Read::Ready(Some(detail)) => ready_detail(model, detail, &snap, room, window, cx),
	};

	v_flex()
		.id(reg_fills(&format!("scroll:deadline-detail:{}", room.width.name()), "fills the panel height and scrolls"))
		.size_full()
		.min_w_0()
		.overflow_y_scroll()
		.px(side)
		.pt(px(40.))
		.pb(px(64.))
		.child(body)
		.child(corner_room::foot(cx))
		.test_support()
		.into_any_element()
}

fn request_banner(model: &DeadlineDetailModel, kind: RequestKind, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	sheet(cx)
		.id(reg("deadline:request-banner"))
		.flex()
		.flex_row()
		.w_full()
		.items_center()
		.gap(px(10.))
		.px(px(16.))
		.py(px(12.))
		.child(div().size(px(8.)).flex_none().rounded(tokens.radius.square).bg(tokens.spaces[model.color_index % tokens.spaces.len()].fill))
		.child(Words::new(format!("{} is {}...", model.teacher, request_doing(kind)), Role::Ui, tokens.text.one).named(DETAIL_PAGE, "req-running").wraps())
		.test_support()
		.into_any_element()
}

fn ready_detail(model: &DeadlineDetailModel, detail: &DeadlineDetailData, snap: &DetailSnap, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let past = is_overdue(&detail.deadline, model.now_ms);
	let ask_ref = snap.ask_error.as_ref().map(|(k, m)| (*k, m.as_ref()));

	let running_banner = detail.request.running.map(|kind| request_banner(model, kind, cx));
	let save_err_el = snap
		.save_error
		.as_ref()
		.map(|msg| Words::new(msg.clone(), Role::Ui, cx.look().tokens.error_ink()).named(DETAIL_PAGE, "save-error").wraps());

	// A larger text size lays the page out as a narrower window would, with every width that holds
	// words grown as much as its words.
	let room_w = cx.look().tokens.laid_width(f32::from(room.size.width));
	let narrow = matches!(Width::of(px(room_w)), Width::Narrow);
	let left_col = head_column(model, detail, snap, past, narrow, ask_ref, cx);
	let panels = detail_panels(model, detail, snap, past, ask_ref, window, cx);

	let two_col = room_w >= TWO_COLUMN_FROM && !panels.is_empty();
	let content: AnyElement = if two_col {
		let left_w = cx.look().tokens.widen(if room_w >= 1320. { 380. } else { 340. });
		h_flex()
			.w_full()
			.items_start()
			.gap(px(COLUMN_GAP))
			.child(div().w(px(left_w)).flex_none().child(left_col))
			.child(v_flex().id(reg("deadline:panels")).flex_1().min_w_0().gap(px(16.)).children(panels).test_support())
			.into_any_element()
	} else {
		let mut col = v_flex().w_full().gap(px(24.)).child(left_col);
		if !panels.is_empty() {
			col = col.child(v_flex().id(reg("deadline:panels")).w_full().gap(px(16.)).children(panels).test_support());
		}
		col.into_any_element()
	};

	let span = if two_col { WIDE_SPAN } else { NARROW_MAX };
	v_flex()
		.id(reg("deadline:column"))
		.w_full()
		.max_w(px(cx.look().tokens.widen(span)))
		.mx_auto()
		.gap(px(20.))
		.children(running_banner)
		.children(save_err_el)
		.child(content)
		.test_support()
		.into_any_element()
}

fn detail_panels(
	model: &DeadlineDetailModel,
	detail: &DeadlineDetailData,
	snap: &DetailSnap,
	past: bool,
	ask_ref: Option<(RequestKind, &str)>,
	window: &mut Window,
	cx: &mut App,
) -> Vec<AnyElement> {
	let material_rc = model.page.read(cx).cached_material(detail);
	let material = material_rc.as_ref();
	let requesting = snap.request_busy || detail.request.running.is_some();
	let path_spec = PathSpec {
		frame: &model.frame,
		page: &model.page,
		space_id: &detail.space_id,
		color_index: model.color_index,
		deadline: &detail.deadline,
		progress: &detail.progress,
		today: &detail.today,
		tallies: &detail.topic_tallies,
		material,
		file_facts: detail.deadline.file_ids.iter().filter_map(|id| detail.coverage.get(id)).map(|file| file.facts).sum(),
		space_facts: detail.space_facts,
		past,
		teacher_name: &model.teacher,
		requesting,
		guide_line: request_failed_line(&detail.request, ask_ref, RequestKind::Guide, &model.teacher),
		mocks: &detail.mocks,
		mocks_failed: detail.mocks_failed,
	};
	let mut panels: Vec<AnyElement> = Vec::new();
	if detail.progress_failed {
		panels.push(
			sheet(cx)
				.flex()
				.flex_col()
				.w_full()
				.px(px(22.))
				.py(px(20.))
				.child(read_failed(&model.page, ("Couldn't read your progress for this deadline.", "progress-failed", "retry-progress"), cx))
				.into_any_element(),
		);
	}
	if let Some(el) = mocks_panel(&path_spec, window, cx) {
		panels.push(el);
	}
	if has_problems(&detail.deadline.kind) {
		panels.push(homework_card(&model.page, &detail.deadline, &detail.progress, &detail.files, window, cx));
	}
	// Without the progress nothing is known of the topics, and the panel above says so.
	if !detail.progress_failed
		&& let Some(el) = what_to_study_section(&path_spec, window, cx)
	{
		panels.push(el);
	}
	let show_covers = !(detail.deadline.kind == "interview" && detail.deadline.file_ids.is_empty() && material.left_out.is_empty());
	if show_covers {
		panels.push(covers_sheet(
			CoversSpec {
				frame: &model.frame,
				page: &model.page,
				space_id: &detail.space_id,
				deadline: &detail.deadline,
				files: &detail.files,
				coverage: &detail.coverage,
				material,
				teacher_name: &model.teacher,
				show_left_out: snap.show_left_out,
				saving: snap.saving,
				requesting,
				request_line: request_failed_line(&detail.request, ask_ref, RequestKind::Coverage, &model.teacher),
			},
			cx,
		));
	}
	if let Some(el) = deadline_lessons_card(&model.frame, &detail.lessons, model.color_index, window, cx) {
		panels.push(el);
	}
	panels
}

/// Left hero column: title, timing status, date, glass actions, and optional note.
fn head_column(
	model: &DeadlineDetailModel,
	detail: &DeadlineDetailData,
	snap: &DetailSnap,
	past: bool,
	narrow: bool,
	ask_ref: Option<(RequestKind, &str)>,
	cx: &mut App,
) -> AnyElement {
	let (title_el, status_el, when_el) = {
		let tokens = &cx.look().tokens;
		let status_fg = if detail.deadline.done {
			tokens.status.right
		} else if past {
			tokens.error_ink()
		} else if detail.deadline.due_ms.is_some() {
			tokens.text.one
		} else {
			tokens.text.two
		};
		let status_text = status_line(&detail.deadline, model.now_ms);
		let title_el = Words::new(detail.deadline.name.clone(), Role::Mark { narrow }, tokens.text.one).named(DETAIL_PAGE, "title").wraps();
		let status_el = div()
			.id(ElementId::Name("txt:deadline:status".into()))
			.font_family(tokens.fonts.ui)
			.font_features(Role::Count.features())
			.text_size(tokens.type_.section.size)
			.line_height(tokens.type_.section.line)
			.font_weight(FontWeight::MEDIUM)
			.text_color(status_fg)
			.whitespace_nowrap()
			.child(status_text)
			.test_support();
		let when_el = Words::new(when_line(&detail.deadline), Role::Ui, tokens.text.two).named(DETAIL_PAGE, "when").wraps();
		(title_el, status_el, when_el)
	};

	let actions = action_row(model, detail, past, snap.saving, snap.mock_box_open, cx);
	let about_el = detail.about.as_ref().map(|about| {
		let line = request_failed_line(&detail.request, ask_ref, RequestKind::About, &model.teacher);
		about_note(&about.text, line, cx)
	});

	v_flex()
		.id(reg("deadline:head"))
		.w_full()
		.gap(px(16.))
		.child(v_flex().w_full().gap(px(6.)).child(title_el).child(h_flex().w_full().child(status_el)).child(when_el))
		.child(actions)
		.children(about_el)
		.test_support()
		.into_any_element()
}

fn about_note(raw: &str, req_line: Option<String>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let plain: String = raw.replace("**", "").replace('*', "");
	v_flex()
		.id(reg("deadline:about"))
		.w_full()
		.pt(px(4.))
		.gap(px(6.))
		.child(Words::new(plain, Role::Note, tokens.text.two).italic().named(DETAIL_PAGE, "about-note").wraps())
		.children(req_line.map(|line| Words::new(line, Role::Ui, tokens.text.three).named(DETAIL_PAGE, "about-req-line").wraps()))
		.test_support()
		.into_any_element()
}

/// Left-aligned glass action keys (`48 px` tall): `Study` / `Work on it` and `Mark done` / `Mark open`.
fn action_row(model: &DeadlineDetailModel, detail: &DeadlineDetailData, past: bool, saving: bool, mute_primary: bool, cx: &mut App) -> AnyElement {
	let is_hw = has_problems(&detail.deadline.kind);

	let p_done = model.page.clone();
	let next_done = !detail.deadline.done;
	let done_label = if detail.deadline.done { "Mark open" } else { "Mark done" };
	let text_one = cx.look().tokens.text.one;
	let mut done_btn = Key::new(ctl(DETAIL_PAGE, "head-mark-done"), KeyKind::Tile)
		.h(cx.look().tokens.size.big_key)
		.px(px(18.))
		.child(Words::new(done_label, Role::Key, text_one).named(DETAIL_PAGE, "head-mark-done"));
	if saving {
		done_btn = done_btn.disabled(true);
	} else {
		done_btn = done_btn.on_click(move |_, _, cx| p_done.update(cx, |p, cx| p.toggle_done(next_done, cx)));
	}

	let mut buttons: Vec<AnyElement> = Vec::new();
	let (done, studies) = (detail.deadline.done, can_study(detail.deadline.done, past));
	if can_work_on(is_hw, done) || studies {
		let f_study = model.frame.clone();
		let (sp_study, dl_study) = (detail.space_id.clone(), detail.deadline.id.clone());
		if is_hw {
			let f_work = model.frame.clone();
			let (sp_work, dl_work) = (detail.space_id.clone(), detail.deadline.id.clone());
			let work_btn = if mute_primary {
				keys::big(KeyKind::Tile, DETAIL_PAGE, "work", IdeaPick::WorkOnIt.words(), cx)
			} else {
				keys::big_main(DETAIL_PAGE, "work", IdeaPick::WorkOnIt.words(), cx)
			}
			.on_click(move |_, _, cx| f_work.update(cx, |f, cx| f.start_deadline_lesson(sp_work.clone(), dl_work.clone(), true, cx)));
			buttons.push(work_btn.into_any_element());
			if studies {
				let study_btn = keys::big(KeyKind::Tile, DETAIL_PAGE, "study", IdeaPick::Study.words(), cx)
					.on_click(move |_, _, cx| f_study.update(cx, |f, cx| f.start_deadline_lesson(sp_study.clone(), dl_study.clone(), false, cx)));
				buttons.push(study_btn.into_any_element());
			}
		} else {
			let label = if detail.progress.continue_study.is_some() { "Continue" } else { IdeaPick::Study.words() };
			let study_btn = if mute_primary {
				keys::big(KeyKind::Tile, DETAIL_PAGE, "study", label, cx)
			} else {
				keys::big_main(DETAIL_PAGE, "study", label, cx)
			}
			.on_click(move |_, _, cx| f_study.update(cx, |f, cx| f.start_deadline_lesson(sp_study.clone(), dl_study.clone(), false, cx)));
			buttons.push(study_btn.into_any_element());
		}
	}
	buttons.push(done_btn.into_any_element());

	h_flex()
		.id(reg("deadline:actions"))
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(10.))
		.children(buttons)
		.test_support()
		.into_any_element()
}
