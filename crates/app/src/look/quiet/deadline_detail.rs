//! Quiet's Deadline detail page (`Place::Deadline(id)`):
//! - Live request banner while the teacher runs a coverage / guide / about request.
//! - Raised Head Card with countdown / Done / was due block, title, due line, topic readiness
//!   strip (with status legend) or homework problem blocks, and Study / Continue / Work on it keys.
//! - Responsive 2-column body (left: AboutSheet, HomeworkCard, CoversSheet; right: PathSheet with
//!   day-by-day ramp & Mocks + MockBox, plus DeadlineLessonsCard when there are 2+ lessons).

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::spaces::deadline_requests::RequestKind;
use gs_core::study::homework::has_problems;
use gs_core::study::progress::{TopicStatus, topic_status};

use crate::kit::corner_room;
use crate::frame::{Frame, go_to};
use crate::kit::deadlines::cards::{BlockSize, about_sheet, deadline_block, deadline_lessons_card, homework_card};
use crate::kit::deadlines::covers::{CoversSpec, covers_sheet};
use crate::kit::deadlines::material::DeadlineMaterial;
use crate::kit::deadlines::model::{DETAIL_PAGE, is_overdue, progress_words, request_doing, request_failed_line, when_line};
use crate::kit::deadlines::path_mocks::{PathSpec, path_sheet};
use crate::kit::keys::{self, KeyKind};
use crate::kit::marks::step_blocks;
use crate::kit::meters::{meter, status_color, tested_parts};
use crate::kit::pixel;
use crate::kit::placeholder::block;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::Place;
use crate::pages::deadline_detail::DeadlineDetailPage;
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::deadlines_page::DeadlineDetailData;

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
	material: Option<Rc<DeadlineMaterial>>,
	about_md: Option<Entity<TeacherText>>,
	show_left_out: bool,
	saving: bool,
	save_error: Option<SharedString>,
	request_busy: bool,
	ask_error: Option<(RequestKind, SharedString)>,
	mock_box_open: bool,
}

/// Renders the Deadline detail page.
pub(crate) fn deadline_detail(model: &DeadlineDetailModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let side = cx.look().tokens.space.page_side.at(room.width);
	let snap = {
		let s = model.page.read(cx);
		DetailSnap {
			record: s.record.clone(),
			material: s.cached_material(),
			about_md: s.about_md_view.clone(),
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
			.child(block(px(640.), px(148.), cx))
			.child(block(px(640.), px(220.), cx))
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

	let max_w = cx.look().tokens.size.page_max_w;
	v_flex()
		.id(reg_fills(&format!("scroll:deadline-detail:{}", room.width.name()), "fills the panel height and scrolls"))
		.size_full()
		.min_w_0()
		.overflow_y_scroll()
		.px(side)
		.pt(px(40.))
		.pb(px(64.))
		.child(div().w_full().max_w(max_w).mx_auto().child(body))
		.child(corner_room::foot(cx))
		.test_support()
		.into_any_element()
}

/// What the teacher is doing for this deadline while a request runs.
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
		.child(div().size(px(8.)).flex_none().rounded(px(0.)).bg(tokens.spaces[model.color_index % tokens.spaces.len()].fill))
		.child(Words::new(format!("{} is {}...", model.teacher, request_doing(kind)), Role::Ui, tokens.text.one).named(DETAIL_PAGE, "req-running").wraps())
		.test_support()
		.into_any_element()
}

fn ready_detail(model: &DeadlineDetailModel, detail: &DeadlineDetailData, snap: &DetailSnap, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let past = is_overdue(&detail.deadline, model.now_ms);
	let material = snap.material.as_deref().expect("cached_material is populated when record is Ready(Some)");
	let requesting = snap.request_busy || detail.request.running.is_some();
	let ask_ref = snap.ask_error.as_ref().map(|(k, m)| (*k, m.as_ref()));

	let running_banner = detail.request.running.map(|kind| request_banner(model, kind, cx));

	let save_err_el = snap
		.save_error
		.as_ref()
		.map(|msg| Words::new(msg.clone(), Role::Ui, cx.look().tokens.status.wrong).named(DETAIL_PAGE, "save-error").wraps());

	let head_card = detail_head_card(model, detail, past, snap.saving, snap.mock_box_open, window, cx);

	let about_el = detail.about.as_ref().map(|about| {
		let line = request_failed_line(&detail.request, ask_ref, RequestKind::About, &model.teacher);
		about_sheet(&model.page, about, snap.about_md.clone(), model.color_index, &model.teacher, (requesting, line), cx)
	});
	// The problems run in two columns from 760 px of card (`@[760px]:columns-2`).
	let two_col = room.size.width >= px(900.);
	let side = cx.look().tokens.space.page_side.at(room.width);
	let page_w = (room.size.width - side * 2.).min(cx.look().tokens.size.page_max_w);
	let left_w = if two_col { page_w - px(424.) } else { page_w };
	let problem_columns = left_w - px(48.) >= px(760.);
	let homework_el = has_problems(&detail.deadline.kind).then(|| homework_card(&model.page, &detail.deadline, &detail.files, (model.color_index, problem_columns), snap.saving, window, cx));
	let show_covers = !(detail.deadline.kind == "interview" && detail.deadline.file_ids.is_empty());
	let covers_el = show_covers.then(|| {
		covers_sheet(
			CoversSpec {
				frame: &model.frame,
				page: &model.page,
				space_id: &detail.space_id,
				color_index: model.color_index,
				deadline: &detail.deadline,
				material,
				teacher_name: &model.teacher,
				show_left_out: snap.show_left_out,
				saving: snap.saving,
				requesting,
				request_line: request_failed_line(&detail.request, ask_ref, RequestKind::Coverage, &model.teacher),
			},
			window,
			cx,
		)
	});

	let path_el = path_sheet(
		PathSpec {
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
			has_about: detail.about.is_some(),
			mocks: &detail.mocks,
		},
		window,
		cx,
	);
	let lessons_el = deadline_lessons_card(&model.frame, &detail.lessons, model.color_index, window, cx);

	let left_col = v_flex().flex_1().min_w_0().gap(px(24.)).children(about_el).children(homework_el).children(covers_el);
	let right_col = v_flex().w_full().min_w_0().gap(px(24.)).child(path_el).children(lessons_el);

	let columns: AnyElement = if two_col {
		h_flex()
			.id(reg("deadline:body-two"))
			.w_full()
			.items_start()
			.gap(px(24.))
			.child(left_col)
			.child(div().w(px(400.)).flex_none().child(right_col))
			.test_support()
			.into_any_element()
	} else {
		v_flex().id(reg("deadline:body-one")).w_full().gap(px(24.)).child(left_col).child(right_col).test_support().into_any_element()
	};

	v_flex()
		.w_full()
		.gap(px(24.))
		.children(running_banner)
		.children(save_err_el)
		.child(head_card)
		.child(columns)
		.into_any_element()
}

fn detail_head_card(model: &DeadlineDetailModel, detail: &DeadlineDetailData, past: bool, saving: bool, mute_primary: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let block_el = deadline_block(DETAIL_PAGE, &detail.deadline, (model.color_index, model.now_ms, BlockSize::Head, false), window, cx);
	let strip_el = head_readiness_strip(detail, window, cx);
	let actions_el = head_actions(model, detail, past, saving, mute_primary, cx);
	let tokens = &cx.look().tokens;
	sheet(Some(model.color_index), cx)
		.id(reg("deadline:head"))
		.flex()
		.flex_row()
		.items_stretch()
		.w_full()
		.min_h(px(120.))
		.overflow_hidden()
		.child(block_el)
		.child(
			h_flex()
				.flex_1()
				.min_w_0()
				.flex_wrap()
				.items_center()
				.gap(px(24.))
				.px(px(24.))
				.py(px(16.))
				.child(
					v_flex()
						.flex_1()
						.min_w(px(220.))
						.gap(px(12.))
						.child(Words::new(when_line(&detail.deadline), Role::Ask, tokens.text.one).named(DETAIL_PAGE, "when").wraps())
						.children(strip_el),
				)
				.children(actions_el),
		)
		.test_support()
		.into_any_element()
}

/// Under the head's when line: the problems as 12 px steps with how many are
/// done, then the topics as one 16 px bar in the ramp's colors with a count of each status.
fn head_readiness_strip(detail: &DeadlineDetailData, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let progress = &detail.progress;
	let words = progress_words(progress);
	let tokens = &cx.look().tokens;
	let (ink, ink_two) = (tokens.text.one, tokens.text.two);
	let problems = (progress.problems.is_some() || progress.topics.is_empty()).then_some(()).and(words.clone()).map(|said| {
		let steps = progress.problems.map(|p| step_blocks(p.done, p.total, cx));
		h_flex().flex_wrap().items_center().gap(px(12.)).children(steps).child(Words::new(said, Role::Section, ink_two).named(DETAIL_PAGE, "head-progress")).into_any_element()
	});
	let topics = (!progress.topics.is_empty()).then(|| {
		let mut counts = [0usize; 4];
		let shares: Vec<_> = progress
			.topics
			.iter()
			.map(|t| {
				let status = topic_status(t["rate"].as_f64());
				counts[status_at(status)] += 1;
				(status, 1.)
			})
			.collect();
		let (shares, filled) = tested_parts(shares, cx);
		let bar = meter(&format!("dl-head-topics:{}", detail.deadline.id), &shares, filled, Some(px(16.)), window, cx);
		let legend = [(TopicStatus::Strong, "strong"), (TopicStatus::Shaky, "shaky"), (TopicStatus::Weak, "weak"), (TopicStatus::Untested, "not tested")].into_iter().filter(|(status, _)| counts[status_at(*status)] > 0).map(|(status, label)| {
			h_flex()
				.items_center()
				.gap(px(6.))
				// Untested topics are the bar's dotted track, so their swatch is too.
				.child(if status == TopicStatus::Untested {
					div().size(px(10.)).flex_none().child(pixel::quarter_tone_track(ink_two))
				} else {
					div().size(px(10.)).flex_none().bg(status_color(status, cx))
				})
				.child(Words::new(format!("{} {label}", counts[status_at(status)]), Role::Ui, ink_two).named(DETAIL_PAGE, &format!("leg-{}", label.replace(' ', "-"))))
		});
		let ready = progress.problems.is_none().then_some(words).flatten().map(|ready| Words::new(ready, Role::Section, ink).named(DETAIL_PAGE, "head-progress"));
		v_flex().w_full().gap(px(8.)).child(bar).child(h_flex().w_full().flex_wrap().items_center().gap_x(px(18.)).gap_y(px(4.)).children(ready).children(legend)).into_any_element()
	});
	(problems.is_some() || topics.is_some()).then(|| v_flex().w_full().gap(px(12.)).children(problems).children(topics).into_any_element())
}

fn status_at(status: TopicStatus) -> usize {
	match status {
		TopicStatus::Strong => 0,
		TopicStatus::Shaky => 1,
		TopicStatus::Weak => 2,
		TopicStatus::Untested => 3,
	}
}

fn head_actions(model: &DeadlineDetailModel, detail: &DeadlineDetailData, past: bool, saving: bool, mute_primary: bool, cx: &App) -> Option<AnyElement> {
	let is_hw = has_problems(&detail.deadline.kind);
	let p_done = model.page.clone();
	let next_done = !detail.deadline.done;
	let mut done_btn = keys::quiet(DETAIL_PAGE, "head-mark-done", if detail.deadline.done { "Undo" } else { "Mark done" }, cx);
	if saving {
		done_btn = done_btn.opacity(0.5);
	} else {
		done_btn = done_btn.on_click(move |_, _, cx| p_done.update(cx, |p, cx| p.toggle_done(next_done, cx)));
	}
	if detail.deadline.done || (!is_hw && past) {
		return Some(h_flex().flex_none().items_center().gap(px(8.)).child(done_btn).into_any_element());
	}
	let f_study = model.frame.clone();
	let (sp_study, dl_study) = (detail.space_id.clone(), detail.deadline.id.clone());

	if is_hw {
		let f_work = model.frame.clone();
		let (sp_work, dl_work) = (detail.space_id.clone(), detail.deadline.id.clone());
		let study_btn = (!past).then(|| {
			keys::big(KeyKind::Plain, DETAIL_PAGE, "study", "Study", cx)
				.on_click(move |_, _, cx| f_study.update(cx, |f, cx| f.start_deadline_lesson(sp_study.clone(), dl_study.clone(), false, cx)))
		});
		let work_btn = keys::big(if mute_primary { KeyKind::Plain } else { KeyKind::Main }, DETAIL_PAGE, "work", "Work on it", cx)
			.on_click(move |_, _, cx| f_work.update(cx, |f, cx| f.start_deadline_lesson(sp_work.clone(), dl_work.clone(), true, cx)));
		Some(h_flex().flex_none().items_center().gap(px(10.)).child(done_btn).children(study_btn).child(work_btn).into_any_element())
	} else {
		let label = if detail.progress.continue_study.is_some() { "Continue" } else { "Study" };
		let study_btn = keys::big(if mute_primary { KeyKind::Plain } else { KeyKind::Main }, DETAIL_PAGE, "study", label, cx)
			.on_click(move |_, _, cx| f_study.update(cx, |f, cx| f.start_deadline_lesson(sp_study.clone(), dl_study.clone(), false, cx)));
		Some(h_flex().flex_none().items_center().gap(px(10.)).child(done_btn).child(study_btn).into_any_element())
	}
}
