//! Quiet "Path" sheet and "Mocks" box on the Deadline detail page:
//! day-by-day `plan_days` topic ramp, interview study-guide request, `Take a mock` / `Continue
//! Mock N`, inline `MockBox` (Questions stepper, Time limit toggle, Minutes stepper, Write the
//! mock), and mock list rows with inline `Remove it?` confirmation.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::mocks::mock::MockState;
use gs_core::spaces::deadline_requests::RequestKind;
use gs_core::spaces::today_note::{clock_label, day_label};
use gs_core::study::Tally;
use gs_core::study::deadline_plan::plan_days;
use gs_core::study::progress::{TopicStatus, topic_status};
use gs_json::Json;

use super::material::DeadlineMaterial;
use super::model::{
	DETAIL_PAGE, MINUTES_RANGE, QUESTIONS_RANGE, StepRange, can_write_mock, kind_takes_mocks, mock_day_label, mock_row_line, open_mock, open_mock_label,
};
use crate::derive::progress::right_words;
use crate::frame::{Frame, go_to};
use crate::kit::choice::{ChoiceOption, segmented};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel_icon::PixelGlyph;
use crate::kit::meters::{meter, problem_color, status_color};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::deadline_detail::DeadlineDetailPage;
use crate::records::deadlines_page::{MockSummaryRecord, SpaceDeadlineRecord, TopicTallyRecord};
use crate::records::progress::DeadlineProgress;

/// Rendering inputs for `path_sheet`.
pub(crate) struct PathSpec<'a> {
	pub(crate) frame: &'a Entity<Frame>,
	pub(crate) page: &'a Entity<DeadlineDetailPage>,
	pub(crate) space_id: &'a SharedString,
	pub(crate) color_index: usize,
	pub(crate) deadline: &'a SpaceDeadlineRecord,
	pub(crate) progress: &'a DeadlineProgress,
	pub(crate) today: &'a str,
	pub(crate) tallies: &'a HashMap<SharedString, TopicTallyRecord>,
	pub(crate) material: &'a DeadlineMaterial,
	pub(crate) past: bool,
	pub(crate) teacher_name: &'a str,
	pub(crate) requesting: bool,
	pub(crate) guide_line: Option<String>,
	pub(crate) has_about: bool,
	pub(crate) mocks: &'a [MockSummaryRecord],
}

/// Draws the Path card (day-by-day ramp + interview study guide + Mocks section).
pub(crate) fn path_sheet(spec: PathSpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let ahead = !spec.deadline.done && !spec.past;
	let plan = plan_days(spec.today, &spec.deadline.date, &spec.progress.topics);
	let all_strong = plan.is_empty() && !spec.progress.topics.is_empty() && spec.progress.topics.iter().all(|t| topic_status(t["rate"].as_f64()) == TopicStatus::Strong);
	let needs_guide = ahead && spec.deadline.kind.as_ref() == "interview" && spec.progress.topics.is_empty() && spec.material.reading == 0;

	let note_text = if needs_guide {
		format!("Nothing is planned yet. A plan needs study files, and the posting only tells {} about the interview.", spec.teacher_name)
	} else {
		path_note(spec.progress, !plan.is_empty(), all_strong, spec.material).to_owned()
	};
	let guide_btn = needs_guide.then(|| {
		let p = spec.page.clone();
		let mut btn = keys::plain(DETAIL_PAGE, "ask-guide", format!("Ask {} for a study guide", spec.teacher_name), cx);
		if !spec.requesting {
			btn = btn.on_click(move |_, _, cx| p.update(cx, |p, cx| p.request(RequestKind::Guide, cx)));
		}
		h_flex().w_full().justify_end().child(btn)
	});
	let guide_err = (needs_guide && spec.guide_line.is_some()).then(|| {
		Words::new(spec.guide_line.clone().unwrap_or_default(), Role::Ui, cx.look().tokens.text.two).named(DETAIL_PAGE, "guide-line").wraps()
	});
	let ramp_el = (ahead && !plan.is_empty()).then(|| plan_ramp(&plan, spec.deadline, spec.tallies, spec.color_index, cx));
	let mocks_el = kind_takes_mocks(&spec.deadline.kind).then(|| mocks_section(&spec, window, cx));

	let tokens = &cx.look().tokens;
	sheet(Some(spec.color_index), cx)
		.id(reg("deadline:path"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(14.))
		.child(Words::new("Path", Role::Display, tokens.text.one).named(DETAIL_PAGE, "path-title"))
		.children(ahead.then(|| Words::new(note_text, Role::Ui, tokens.text.two).named(DETAIL_PAGE, "path-note").wraps()))
		.children(guide_btn)
		.children(guide_err)
		.children(ramp_el)
		.children(mocks_el)
		.test_support()
		.into_any_element()
}

fn path_note(progress: &DeadlineProgress, has_plan: bool, all_strong: bool, material: &DeadlineMaterial) -> &'static str {
	if has_plan {
		return if progress.days_until == 0 {
			"Due today, so everything that needs work is on today."
		} else {
			"Topics that need work, weakest first."
		};
	}
	if all_strong {
		return "Every topic is strong. Study them to keep it that way.";
	}
	if !progress.has_files {
		return "A plan shows up once it knows what's on it.";
	}
	if material.reading > 0 {
		return "Its files are still being read. The plan shows up once their facts are built.";
	}
	"Its files have no facts yet, so there is nothing to plan. Space info files never make facts."
}

fn plan_ramp(plan: &[Json], deadline: &SpaceDeadlineRecord, tallies: &HashMap<SharedString, TopicTallyRecord>, color_index: usize, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let mut day_blocks: Vec<AnyElement> = Vec::with_capacity(plan.len() + 1);
	for (idx, day) in plan.iter().enumerate() {
		let day_str = day["day"].str_or_empty();
		let day_head = if idx == 0 { "Today".to_owned() } else { day_label(day_str) };
		let topics = day["topics"].items();
		let rows: Vec<AnyElement> = if topics.is_empty() {
			vec![Words::new("Nothing more planned for today.", Role::Ui, tokens.text.two).named(DETAIL_PAGE, &format!("plan-empty-{idx}")).into_any_element()]
		} else {
			topics
				.iter()
				.map(|t| {
					let tid = t["id"].str_or_empty();
					let tname = t["name"].str_or_empty().to_owned();
					let status = topic_status(t["rate"].as_f64());
					let dot_color = status_color(status, color_index, cx);
					let tally_text = tallies
						.get(tid)
						.filter(|t| t.answered > 0)
						.map(|t| right_words(Tally { answered: t.answered as usize, right: t.right as usize, hinted: t.hinted as usize, wrong: 0, dont_know: 0, rate: None }))
						.unwrap_or_else(|| "not tested".to_owned());
					h_flex()
						.w_full()
						.min_w_0()
						.items_center()
						.gap(px(8.))
						.child(div().size(px(8.)).flex_none().rounded(px(2.)).bg(dot_color))
						.child(div().flex_1().min_w_0().child(Words::new(tname, Role::Ui, tokens.text.one).named(DETAIL_PAGE, &format!("ramp-t-{tid}")).cut()))
						.child(Words::new(tally_text, Role::Ui, tokens.text.three).named(DETAIL_PAGE, &format!("ramp-r-{tid}")))
						.into_any_element()
				})
				.collect()
		};
		day_blocks.push(
			v_flex()
				.w_full()
				.gap(px(4.))
				.child(Words::new(day_head, Role::Key, tokens.text.two).named(DETAIL_PAGE, &format!("plan-day-{idx}")))
				.children(rows)
				.into_any_element(),
		);
	}
	let due_name = match deadline.time.as_deref() {
		Some(t) if !t.is_empty() => format!("{}, {}", deadline.name, clock_label(t)),
		_ => deadline.name.to_string(),
	};
	day_blocks.push(
		h_flex()
			.w_full()
			.pt(px(6.))
			.gap(px(8.))
			.child(Words::new(day_label(&deadline.date), Role::Key, tokens.text.one).named(DETAIL_PAGE, "plan-due-day"))
			.child(div().flex_1().min_w_0().child(Words::new(due_name, Role::Key, tokens.text.one).named(DETAIL_PAGE, "plan-due-name").cut()))
			.into_any_element(),
	);
	v_flex().w_full().gap(px(10.)).children(day_blocks).into_any_element()
}

fn mocks_section(spec: &PathSpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (box_open, questions, limited, minutes, busy, error, removing) = {
		let s = spec.page.read(cx);
		(s.mock_box_open, s.mock_questions, s.mock_limited, s.mock_minutes, s.mock_busy, s.mock_error.clone(), s.removing_mock.clone())
	};
	let open = open_mock(spec.mocks);
	let can_take = can_write_mock(!spec.progress.topics.is_empty(), spec.has_about);

	let top_key: Option<AnyElement> = if let Some(m) = open {
		Some(
			h_flex()
				.w_full()
				.justify_end()
				.child(keys::plain(DETAIL_PAGE, "mock-continue", open_mock_label(m), cx).on_click(go_to(spec.frame, Place::Mock { space: spec.space_id.clone(), mock: m.id.clone() }, window)))
				.into_any_element(),
		)
	} else if !spec.deadline.done && can_take {
		let p = spec.page.clone();
		Some(
			h_flex()
				.w_full()
				.justify_end()
				.child(keys::plain(DETAIL_PAGE, "mock-take", "Take a mock", cx).on_click(move |_, _, cx| p.update(cx, DeadlineDetailPage::toggle_mock_box)))
				.into_any_element(),
		)
	} else {
		None
	};

	let box_el = (box_open && open.is_none()).then(|| {
		mock_box_card(spec.page, MockBoxState { questions, limited, minutes, busy, error: error.as_ref() }, window, cx)
	});
	let rows: Vec<AnyElement> = spec.mocks.iter().map(|m| mock_row(spec, m, removing.as_ref() == Some(&m.id), busy, window, cx)).collect();
	let err_el = (!box_open).then(|| error.map(|msg| Words::new(msg, Role::Ui, cx.look().tokens.status.wrong).named(DETAIL_PAGE, "mocks-error").wraps())).flatten();

	v_flex()
		.id(reg("deadline:mocks"))
		.w_full()
		.gap(px(10.))
		.children(top_key)
		.children(box_el)
		.children(rows)
		.children(err_el)
		.test_support()
		.into_any_element()
}

struct MockBoxState<'a> {
	questions: i64,
	limited: bool,
	minutes: i64,
	busy: bool,
	error: Option<&'a SharedString>,
}

fn mock_box_card(page: &Entity<DeadlineDetailPage>, state: MockBoxState<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let MockBoxState { questions, limited, minutes, busy, error } = state;
	let p_mode = page.clone();
	let time_seg = segmented(
		"mock-time-mode",
		DETAIL_PAGE,
		vec![ChoiceOption { id: "no-limit".into(), label: "No time limit".into() }, ChoiceOption { id: "time-limit".into(), label: "Time limit".into() }],
		usize::from(limited),
		Rc::new(move |idx, _, cx| p_mode.update(cx, |p, cx| p.set_mock_limited(idx == 1, cx))),
		window,
		cx,
	);
	let q_stepper = stepper_row(
		"Questions",
		"mock-q",
		QUESTIONS_RANGE,
		questions,
		busy,
		{
			let p = page.clone();
			move |delta, cx| p.update(cx, |p, cx| p.step_mock_questions(delta, cx))
		},
		cx,
	);
	let m_stepper = limited.then(|| {
		stepper_row(
			"Minutes",
			"mock-min",
			MINUTES_RANGE,
			minutes,
			busy,
			{
				let p = page.clone();
				move |delta, cx| p.update(cx, |p, cx| p.step_mock_minutes(delta, cx))
			},
			cx,
		)
	});
	let p_write = page.clone();
	let mut write_btn = keys::main(DETAIL_PAGE, "mock-write", "Write the mock", cx);
	if !busy {
		write_btn = write_btn.on_click(move |_, _, cx| p_write.update(cx, DeadlineDetailPage::write_mock));
	}
	let tokens = &cx.look().tokens;
	let err_el = error.map(|msg| Words::new(msg.clone(), Role::Ui, tokens.status.wrong).named(DETAIL_PAGE, "mock-box-err").wraps());
	v_flex()
		.id(reg("deadline:mock-box"))
		.w_full()
		.p(px(14.))
		.gap(px(12.))
		.rounded(tokens.radius.field)
		.bg(tokens.surface.page)
		.border_1()
		.border_color(tokens.surface.border)
		.child(q_stepper)
		.child(v_flex().w_full().gap(px(6.)).child(Words::new("Time", Role::Ui, tokens.text.two).named(DETAIL_PAGE, "mock-time-lbl")).child(time_seg))
		.children(m_stepper)
		.children(err_el)
		.child(h_flex().w_full().justify_end().child(write_btn))
		.test_support()
		.into_any_element()
}

fn stepper_row(label: &'static str, thing: &'static str, range: StepRange, value: i64, busy: bool, on_step: impl Fn(i64, &mut App) + Clone + 'static, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let mut less = keys::plain(DETAIL_PAGE, &format!("{thing}-less"), "−", cx).h(px(30.)).px(px(10.));
	let mut more = keys::plain(DETAIL_PAGE, &format!("{thing}-more"), "+", cx).h(px(30.)).px(px(10.));
	let on_less = on_step.clone();
	if !busy && value > range.min {
		less = less.on_click(move |_, _, cx| on_less(-range.step, cx));
	} else {
		less = less.opacity(0.45);
	}
	if !busy && value < range.max {
		more = more.on_click(move |_, _, cx| on_step(range.step, cx));
	} else {
		more = more.opacity(0.45);
	}
	h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(8.))
		.child(Words::new(label, Role::Ui, tokens.text.two).named(DETAIL_PAGE, &format!("{thing}-lbl")))
		.child(
			h_flex()
				.items_center()
				.gap(px(8.))
				.child(less)
				.child(div().min_w(px(36.)).flex().justify_center().child(Words::new(value.to_string(), Role::Key, tokens.text.one).named(DETAIL_PAGE, &format!("{thing}-val"))))
				.child(more),
		)
		.into_any_element()
}

fn mock_row(spec: &PathSpec<'_>, mock: &MockSummaryRecord, asking: bool, busy: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	if asking {
		let (p_go, p_keep, mid) = (spec.page.clone(), spec.page.clone(), mock.id.clone());
		let mut go = keys::danger(DETAIL_PAGE, &format!("mock-rm-go-{}", mock.id), "Remove", cx).h(px(26.));
		let mut keep = keys::plain(DETAIL_PAGE, &format!("mock-rm-keep-{}", mock.id), "Keep", cx).h(px(26.));
		if !busy {
			go = go.on_click(move |_, _, cx| p_go.update(cx, |p, cx| p.confirm_remove_mock(mid.clone(), cx)));
			keep = keep.on_click(move |_, _, cx| p_keep.update(cx, |p, cx| p.ask_remove_mock(None, cx)));
		}
		let text_one = cx.look().tokens.text.one;
		return h_flex()
			.w_full()
			.items_center()
			.gap(px(8.))
			.py(px(4.))
			.child(Words::new(format!("Mock {}", mock.n), Role::Ui, text_one).named(DETAIL_PAGE, &format!("mock-n-{}", mock.id)))
			.child(div().flex_1().child(Words::new("Remove it?", Role::Ui, text_one).named(DETAIL_PAGE, &format!("mock-ask-{}", mock.id))))
			.child(go)
			.child(keep)
			.into_any_element();
	}
	let score_meter = (mock.state == MockState::Graded).then(|| {
		let solved = mock.solved.unwrap_or(0);
		let shares: Vec<_> = (0..mock.questions).map(|i| (1., problem_color(i < solved, spec.color_index, cx))).collect();
		div().w(px(56.)).flex_none().child(meter(&format!("dl-mock:{}", mock.id), &shares, 1., window, cx))
	});
	let day = mock_day_label(mock.ended_at.as_deref().unwrap_or(&mock.created_at));
	let tokens = &cx.look().tokens;
	let open_key = Key::new(ctl(DETAIL_PAGE, &format!("mock-{}", mock.id)), KeyKind::Flat)
		.flex_1()
		.min_w_0()
		.h(px(34.))
		.px(px(8.))
		.gap(px(8.))
		.child(Words::new(format!("Mock {}", mock.n), Role::Ui, tokens.text.one).named(DETAIL_PAGE, &format!("mock-n-{}", mock.id)))
		.child(div().flex_1().min_w_0().child(Words::new(day, Role::Ui, tokens.text.two).named(DETAIL_PAGE, &format!("mock-d-{}", mock.id)).cut()))
		.children(score_meter)
		.child(Words::new(mock_row_line(mock), Role::Ui, tokens.text.one).named(DETAIL_PAGE, &format!("mock-s-{}", mock.id)))
		.child(Icon::new(IconName::ChevronRight).size(px(12.)).text_color(tokens.text.three))
		.on_click(go_to(spec.frame, Place::Mock { space: spec.space_id.clone(), mock: mock.id.clone() }, window));
	let (p_rm, mid) = (spec.page.clone(), mock.id.clone());
	let rm_btn = keys::icon(DETAIL_PAGE, &format!("mock-rm-{}", mock.id), PixelGlyph::Close, "Remove mock", cx)
		.tip(format!("Remove Mock {}", mock.n))
		.size(px(28.))
		.on_click(move |_, _, cx| p_rm.update(cx, |p, cx| p.ask_remove_mock(Some(mid.clone()), cx)));
	h_flex().w_full().min_w_0().items_center().gap(px(4.)).child(open_key).child(rm_btn).into_any_element()
}
