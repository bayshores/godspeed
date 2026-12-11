//! One Window Deadline detail page (`Place::Deadline(id)`):
//! Centered single column (`760 px` max width):
//! - Serif title + mono date line left; rounded space-colored countdown tile (`3` / `days`) right.
//! - Readiness segmented bar + `N% ready` (or homework problem steps).
//! - Italic serif description when `about` text exists.
//! - Action row: Pick A space-colored `Study` (48 px) + `Take a mock` plate on left; `Mark done` /
//!   `Mark open` plate right-aligned.
//! - Inline `MockBox` (when open) + taken mocks list, optional Homework problems card,
//!   `"What to study, weakest first"` topic rows, `"What's on it"` file checklist + `Pick files`,
//!   and optional lessons list.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, FontWeight, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::contracts::ideas::IdeaPick;
use gs_core::spaces::deadline_requests::RequestKind;
use gs_core::study::homework::has_problems;
use gs_core::study::progress::topic_status;

use crate::frame::{Frame, go_to};
use crate::kit::corner_room;
use crate::kit::deadlines::cards::{deadline_lessons_card, homework_card};
use crate::kit::deadlines::covers::{CoversSpec, covers_sheet};
use crate::kit::deadlines::model::{
	DETAIL_PAGE, count_block_parts, is_overdue, open_mock_label, progress_words, request_doing, request_failed_line, when_line,
};
use crate::derive::deadline_keys::{can_study, can_work_on};
use crate::kit::deadlines::path_mocks::{PathSpec, mocks_panel, what_to_study_section};
use crate::kit::glass;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::step_blocks;
use crate::kit::meters::{meter, tested_parts};
use crate::kit::placeholder::block;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::pages::Place;
use crate::pages::deadline_detail::DeadlineDetailPage;
use crate::records::Read;
use crate::records::deadlines_page::{DeadlineDetailData, open_mock};

const DEADLINE_MAX_W: f32 = 760.;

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

/// Renders the Deadline detail page in a centered single column (`760 px` max width).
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
			.gap(px(16.))
			.child(block(px(640.), px(120.), cx))
			.child(block(px(640.), px(200.), cx))
			.into_any_element(),
		Read::Failed(_) => {
			let p = model.page.clone();
			let text_two = cx.look().tokens.text.two;
			v_flex()
				.w_full()
				.gap(px(12.))
				.child(Words::new("Couldn't load this deadline.", Role::Body, text_two).named(DETAIL_PAGE, "load-failed"))
				.child(h_flex().child(keys::plain(DETAIL_PAGE, "retry", "Try again", cx).on_click(move |_, _, cx| p.update(cx, DeadlineDetailPage::reload))))
				.into_any_element()
		}
		Read::Ready(None) => {
			let text_two = cx.look().tokens.text.two;
			v_flex()
				.w_full()
				.gap(px(12.))
				.child(Words::new("This deadline was removed.", Role::Body, text_two).named(DETAIL_PAGE, "removed"))
				.child(h_flex().child(keys::plain(DETAIL_PAGE, "back-home", "Back to Home", cx).on_click(go_to(&model.frame, Place::Home, window))))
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
		.pt(px(36.))
		.pb(px(64.))
		.child(div().w_full().max_w(px(DEADLINE_MAX_W)).mx_auto().child(body))
		.child(corner_room::foot(cx))
		.test_support()
		.into_any_element()
}

fn request_banner(model: &DeadlineDetailModel, kind: RequestKind, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	h_flex()
		.id(reg("deadline:request-banner"))
		.w_full()
		.items_center()
		.gap(px(10.))
		.px(px(14.))
		.py(px(10.))
		.rounded(tokens.radius.row)
		.bg(tokens.surface.selected)
		.child(div().size(px(8.)).flex_none().rounded(tokens.radius.square).bg(tokens.spaces[model.color_index % tokens.spaces.len()].fill))
		.child(Words::new(format!("{} is {}...", model.teacher, request_doing(kind)), Role::Ui, tokens.text.one).named(DETAIL_PAGE, "req-running").wraps())
		.test_support()
		.into_any_element()
}

fn ready_detail(model: &DeadlineDetailModel, detail: &DeadlineDetailData, snap: &DetailSnap, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let past = is_overdue(&detail.deadline, model.now_ms);
	let material_rc = model.page.read(cx).cached_material(detail);
	let material = material_rc.as_ref();
	let requesting = snap.request_busy || detail.request.running.is_some();
	let ask_ref = snap.ask_error.as_ref().map(|(k, m)| (*k, m.as_ref()));

	let running_banner = detail.request.running.map(|kind| request_banner(model, kind, cx));
	let save_err_el = snap
		.save_error
		.as_ref()
		.map(|msg| Words::new(msg.clone(), Role::Ui, cx.look().tokens.status.wrong).named(DETAIL_PAGE, "save-error").wraps());

	let narrow = matches!(room.width, Width::Narrow);
	let head = deadline_head(model, detail, past, narrow, cx);
	let readiness = if detail.progress_failed { Some(progress_failed(model, cx)) } else { readiness_row(detail, window, cx) };
	let about_el = detail.about.as_ref().map(|about| {
		let line = request_failed_line(&detail.request, ask_ref, RequestKind::About, &model.teacher);
		about_note(&about.text, line, cx)
	});
	let actions = action_row(model, detail, past, snap.saving, snap.mock_box_open, cx);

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
		past,
		teacher_name: &model.teacher,
		requesting,
		guide_line: request_failed_line(&detail.request, ask_ref, RequestKind::Guide, &model.teacher),
		mocks: &detail.mocks,
	};
	let mocks_el = mocks_panel(&path_spec, window, cx);
	let homework_el = has_problems(&detail.deadline.kind).then(|| {
		homework_card(&model.page, &detail.deadline, &detail.files, snap.saving, window, cx)
	});
	let study_el = what_to_study_section(&path_spec, cx);
	let show_covers = !(detail.deadline.kind == "interview" && detail.deadline.file_ids.is_empty());
	let covers_el = show_covers.then(|| {
		covers_sheet(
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
		)
	});
	let lessons_el = deadline_lessons_card(&model.frame, &detail.lessons, model.color_index, window, cx);

	v_flex()
		.id(reg("deadline:column"))
		.w_full()
		.gap(px(24.))
		.children(running_banner)
		.children(save_err_el)
		.child(head)
		.children(readiness)
		.children(about_el)
		.child(actions)
		.children(mocks_el)
		.children(homework_el)
		.children(study_el)
		.children(covers_el)
		.children(lessons_el)
		.test_support()
		.into_any_element()
}

/// Top row: serif title + mono date line on left; rounded space-colored countdown tile on right.
fn deadline_head(model: &DeadlineDetailModel, detail: &DeadlineDetailData, past: bool, narrow: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let spot = tokens.spaces[model.color_index % tokens.spaces.len()].spot;

	let title_col = v_flex()
		.flex_1()
		.min_w(px(200.))
		.gap(px(6.))
		.child(Words::new(detail.deadline.name.clone(), Role::Mark { narrow }, tokens.text.one).named(DETAIL_PAGE, "title").wraps())
		.child(Words::new(when_line(&detail.deadline), Role::Count, spot).named(DETAIL_PAGE, "when").wraps());

	let tile = countdown_tile(detail, model.now_ms, past, cx);

	h_flex()
		.id(reg("deadline:head"))
		.w_full()
		.flex_wrap()
		.items_start()
		.justify_between()
		.gap(px(20.))
		.child(title_col)
		.child(tile)
		.test_support()
		.into_any_element()
}

fn countdown_tile(detail: &DeadlineDetailData, now_ms: i64, past: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (glass, fg, big, small): (_, _, String, Option<String>) = if detail.deadline.done {
		(tokens.glass.tile, tokens.status.right, "Done".to_owned(), None)
	} else if past {
		(tokens.glass.tile, tokens.status.wrong, "Late".to_owned(), None)
	} else if let Some(due_ms) = detail.deadline.due_ms {
		let (num, unit) = count_block_parts(due_ms, now_ms);
		(tokens.glass.lit, tokens.text.one, num, (!unit.is_empty()).then_some(unit))
	} else {
		(tokens.glass.lit, tokens.text.one, "Soon".to_owned(), None)
	};

	let big_el = div()
		.id(ElementId::Name("txt:deadline:tile-num".into()))
		.font_family(tokens.fonts.ui)
		.font_features(Role::Count.features())
		.text_size(tokens.type_.mark.size)
		.line_height(tokens.type_.mark.line)
		.font_weight(FontWeight::MEDIUM)
		.text_color(fg)
		.whitespace_nowrap()
		.child(big)
		.test_support();
	let small_el = small.map(|u| Words::new(u, Role::Ui, fg).named(DETAIL_PAGE, "tile-unit"));

	v_flex()
		.id(reg("deadline:tile"))
		.flex_none()
		.min_w(px(92.))
		.min_h(px(84.))
		.px(px(18.))
		.py(px(12.))
		.relative()
		.child(glass::backdrop(glass))
		.items_center()
		.justify_center()
		.gap(px(2.))
		.child(big_el)
		.children(small_el)
		.test_support()
		.into_any_element()
}

/// Thin horizontal readiness bar + `N% ready` on the same row (or homework problem blocks).
/// Said where the readiness row goes when the space's progress could not be read.
fn progress_failed(model: &DeadlineDetailModel, cx: &App) -> AnyElement {
	let p = model.page.clone();
	v_flex()
		.w_full()
		.gap(px(12.))
		.child(Words::new("Couldn't read your progress for this deadline.", Role::Body, cx.look().tokens.text.two).named(DETAIL_PAGE, "progress-failed").wraps())
		.child(h_flex().child(keys::plain(DETAIL_PAGE, "retry-progress", "Try again", cx).on_click(move |_, _, cx| p.update(cx, DeadlineDetailPage::reload))))
		.into_any_element()
}

fn readiness_row(detail: &DeadlineDetailData, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let progress = &detail.progress;
	let words = progress_words(progress);
	if !progress.topics.is_empty() {
		let shares: Vec<_> = progress.topics.iter().map(|t| (topic_status(t["rate"].as_f64()), 1.)).collect();
		let (shares, filled) = tested_parts(shares, cx);
		let bar = meter(&format!("dl-head-topics:{}", detail.deadline.id), &shares, filled, Some(px(8.)), window, cx);
		let ink_two = cx.look().tokens.text.two;
		let label = words.map(|w| Words::new(w, Role::Ui, ink_two).named(DETAIL_PAGE, "head-progress"));
		return Some(
			h_flex()
				.id(reg("deadline:readiness"))
				.w_full()
				.items_center()
				.gap(px(14.))
				.child(div().flex_1().min_w(px(140.)).child(bar))
				.children(label)
				.test_support()
				.into_any_element(),
		);
	}
	if let Some(p) = progress.problems {
		let steps = step_blocks(p.done, p.total, cx);
		let ink_two = cx.look().tokens.text.two;
		let label = words.map(|w| Words::new(w, Role::Ui, ink_two).named(DETAIL_PAGE, "head-progress"));
		return Some(
			h_flex()
				.id(reg("deadline:readiness"))
				.w_full()
				.flex_wrap()
				.items_center()
				.gap(px(12.))
				.child(steps)
				.children(label)
				.test_support()
				.into_any_element(),
		);
	}
	None
}

fn about_note(raw: &str, req_line: Option<String>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let plain: String = raw.replace("**", "").replace('*', "");
	v_flex()
		.id(reg("deadline:about"))
		.w_full()
		.gap(px(6.))
		.child(Words::new(plain, Role::Note, tokens.text.two).italic().named(DETAIL_PAGE, "about-note").wraps())
		.children(req_line.map(|line| Words::new(line, Role::Ui, tokens.text.three).named(DETAIL_PAGE, "about-req-line").wraps()))
		.test_support()
		.into_any_element()
}

/// Primary Pick A space-colored `Study` (`48 px`) and `Take a mock` plate on left; `Mark done` /
/// `Mark open` plate right-aligned.
fn action_row(
	model: &DeadlineDetailModel,
	detail: &DeadlineDetailData,
	past: bool,
	saving: bool,
	mute_primary: bool,
	cx: &mut App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let is_hw = has_problems(&detail.deadline.kind);

	let p_done = model.page.clone();
	let next_done = !detail.deadline.done;
	let done_label = if detail.deadline.done { "Mark open" } else { "Mark done" };
	let mut done_btn = Key::new(ctl(DETAIL_PAGE, "head-mark-done"), KeyKind::Tile)
		.h(px(48.))
		.px(px(18.))
		.child(Words::new(done_label, Role::Key, tokens.text.one).named(DETAIL_PAGE, "head-mark-done"));
	if saving {
		done_btn = done_btn.disabled(true);
	} else {
		done_btn = done_btn.on_click(move |_, _, cx| p_done.update(cx, |p, cx| p.toggle_done(next_done, cx)));
	}

	let mut left: Vec<AnyElement> = Vec::new();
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
			left.push(work_btn.into_any_element());
			if studies {
				let study_btn = keys::big(KeyKind::Tile, DETAIL_PAGE, "study", IdeaPick::Study.words(), cx)
					.on_click(move |_, _, cx| f_study.update(cx, |f, cx| f.start_deadline_lesson(sp_study.clone(), dl_study.clone(), false, cx)));
				left.push(study_btn.into_any_element());
			}
		} else {
			let label = if detail.progress.continue_study.is_some() { "Continue" } else { IdeaPick::Study.words() };
			let study_btn = if mute_primary {
				keys::big(KeyKind::Tile, DETAIL_PAGE, "study", label, cx)
			} else {
				keys::big_main(DETAIL_PAGE, "study", label, cx)
			}
			.on_click(move |_, _, cx| f_study.update(cx, |f, cx| f.start_deadline_lesson(sp_study.clone(), dl_study.clone(), false, cx)));
			left.push(study_btn.into_any_element());
		}
	}

	if detail.progress.can_take_mock {
		// The key takes the mock as an Ideas row does: the unfinished one, else the mock's choices,
		// which a second press closes.
		let open = open_mock(&detail.mocks);
		let (thing, label) = open.map_or(("mock-take", SharedString::from("Take a mock")), |m| ("mock-continue", SharedString::from(open_mock_label(m))));
		let open = open.map(|m| m.id.clone());
		let (f_mock, p_mock, sp_mock, dl_mock) = (model.frame.clone(), model.page.clone(), detail.space_id.clone(), detail.deadline.id.clone());
		let btn = Key::new(ctl(DETAIL_PAGE, thing), KeyKind::Tile)
			.h(px(48.))
			.px(px(18.))
			.child(Words::new(label, Role::Key, tokens.text.one).named(DETAIL_PAGE, thing))
			.on_click(move |_, _, cx| {
				if open.is_none() && p_mock.read(cx).mock_box_open {
					p_mock.update(cx, DeadlineDetailPage::close_mock_box);
				} else {
					f_mock.update(cx, |f, cx| f.take_deadline_mock(sp_mock.clone(), dl_mock.clone(), Some(open.clone()), cx));
				}
			});
		left.push(btn.into_any_element());
	}

	h_flex()
		.id(reg("deadline:actions"))
		.w_full()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(h_flex().flex_wrap().items_center().gap(px(10.)).children(left))
		.child(done_btn)
		.test_support()
		.into_any_element()
}
