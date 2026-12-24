//! One Window Deadline glass panels:
//! - `what_to_study_section`: `"What to study"` glass panel with topic rows (planned day, 8 px
//!   status square, topic title, muted right stats), plus interview study-guide button when needed.
//! - `mocks_panel`: `"Mocks"` glass panel with taken mocks list (inline `Remove it?`) and inline
//!   `MockBox` when opened.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::graph::topics::MIN_FACTS_FOR_TOPICS;
use gs_core::mocks::mock::MockState;
use gs_core::spaces::deadline_requests::RequestKind;
use gs_core::spaces::today_note::day_label;
use gs_core::study::Tally;
use gs_core::study::deadline_plan::{plan_days, status_of};
use gs_core::study::progress::TopicStatus;
use gs_json::Json;

use super::material::DeadlineMaterial;
use super::model::{DETAIL_PAGE, MINUTES_RANGE, QUESTIONS_RANGE, StepRange, mock_day_label, mock_row_line};
use crate::derive::deadline_keys::kind_takes_mocks;
use crate::derive::graph::sorts_next_line;
use crate::derive::progress::right_words;
use crate::frame::{Frame, go_to};
use crate::kit::choice::{ChoiceOption, segmented};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::step_blocks;
use crate::kit::meters::{meter, status_color, tested_parts};
use crate::kit::sheet::{inset, sheet};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::deadline_detail::DeadlineDetailPage;
use crate::records::deadlines_page::{MockSummaryRecord, SpaceDeadlineRecord, TopicTallyRecord, open_mock};
use crate::records::progress::DeadlineProgress;

/// Rendering inputs for `what_to_study_section` and `mocks_panel`.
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
	/// How many facts its whole space has while none is in a topic yet, `None` once it has topics.
	pub(crate) space_facts: Option<usize>,
	pub(crate) graph_off: bool,
	pub(crate) past: bool,
	pub(crate) teacher_name: &'a str,
	pub(crate) requesting: bool,
	pub(crate) guide_line: Option<String>,
	pub(crate) mocks: &'a [MockSummaryRecord],
	pub(crate) mocks_failed: bool,
}

/// Draws the `"What to study"` glass panel with readiness meter (when topics exist) and topic rows.
/// Only a deadline still ahead has days to study in; a done or passed one lists its topics as they
/// stand.
pub(crate) fn what_to_study_section(spec: &PathSpec<'_>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let ahead = !spec.deadline.done && !spec.past;
	let plan = if ahead { plan_days(spec.today, &spec.deadline.date, &spec.progress.topics) } else { Vec::new() };
	let all_strong = ahead && plan.is_empty() && !spec.progress.topics.is_empty() && spec.progress.topics.iter().all(|t| status_of(t) == TopicStatus::Strong);
	let needs_guide = ahead && spec.deadline.kind.as_ref() == "interview" && spec.progress.topics.is_empty() && spec.material.reading == 0 && spec.progress.file_facts == 0;

	// A plan whose only day is empty has nothing left to plan, so its topics are listed as they stand.
	let rows_el = if plan.iter().any(|day| !day["topics"].items().is_empty()) {
		Some(weakest_first_rows(&plan, spec.color_index, spec.tallies, cx))
	} else if !spec.progress.topics.is_empty() {
		Some(flat_topic_rows(&spec.progress.topics, spec.tallies, cx))
	} else {
		None
	};

	let note_text = if needs_guide {
		Some(format!("Nothing is planned yet. A plan needs study files, and the posting only tells {} about the interview.", spec.teacher_name))
	} else if rows_el.is_none() && ahead {
		Some(path_note(spec.teacher_name, spec.progress.has_files, spec.graph_off, spec.material.reading, spec.progress.file_facts, spec.space_facts))
	} else if all_strong {
		Some("Every topic is strong. Study them to keep it that way.".to_owned())
	} else {
		None
	};

	if rows_el.is_none() && note_text.is_none() && !needs_guide {
		return None;
	}

	let readiness = (!spec.progress.topics.is_empty()).then(|| {
		let shares: Vec<_> = spec.progress.topics.iter().map(|t| (status_of(t), 1.)).collect();
		let (shares, filled) = tested_parts(shares, cx);
		let bar = meter(&format!("dl-head-topics:{}", spec.deadline.id), &shares, filled, Some(px(8.)), window, cx);
		let ink_two = cx.look().tokens.text.two;
		let label = spec.progress.ready.map(|r| Words::new(format!("{}% ready", (r * 100.0).round() as u32), Role::Ui, ink_two).named(DETAIL_PAGE, "path-readiness"));
		h_flex()
			.id(reg("deadline:readiness"))
			.w_full()
			.items_center()
			.gap(px(12.))
			.child(div().flex_1().min_w(px(120.)).child(bar))
			.children(label)
			.test_support()
			.into_any_element()
	});

	let tokens = &cx.look().tokens;
	let guide_btn = needs_guide.then(|| {
		let p = spec.page.clone();
		let btn = keys::plain(DETAIL_PAGE, "ask-guide", format!("Ask {} for a study guide", spec.teacher_name), cx)
			.disabled(spec.requesting)
			.on_click(move |_, _, cx| p.update(cx, |p, cx| p.request(RequestKind::Guide, cx)));
		h_flex().w_full().child(btn)
	});
	let guide_err = (needs_guide && spec.guide_line.is_some()).then(|| {
		Words::new(spec.guide_line.clone().unwrap_or_default(), Role::Ui, tokens.text.two).named(DETAIL_PAGE, "guide-line").wraps()
	});

	Some(
		sheet(cx)
			.id(reg("deadline:path"))
			.flex()
			.flex_col()
			.w_full()
			.px(px(22.))
			.py(px(20.))
			.gap(px(14.))
			.child(Words::new("What to study", Role::Section, tokens.text.one).medium().named(DETAIL_PAGE, "path-title"))
			.children(readiness)
			.children(note_text.map(|line| Words::new(line, Role::Ui, tokens.text.two).named(DETAIL_PAGE, "path-note").wraps()))
			.children(guide_btn)
			.children(guide_err)
			.children(rows_el)
			.test_support()
			.into_any_element(),
	)
}

/// Why a deadline ahead has no topics to plan yet.
fn path_note(teacher: &str, has_files: bool, graph_off: bool, reading: usize, file_facts: usize, space_facts: Option<usize>) -> String {
	if !has_files {
		return "A plan shows up once it knows what's on it.".to_owned();
	}
	// With the Graph off a study file waits and no fact is sorted into a topic.
	if graph_off && (reading > 0 || file_facts > 0) {
		return "No plan can be made while the Graph is off in Settings, Teacher.".to_owned();
	}
	if reading > 0 {
		return "Its files are still being read. The plan shows up once their facts are built.".to_owned();
	}
	if file_facts > 0 {
		// While the space has no topics, all its facts wait and the Graph says the same. After that
		// only these do, however few they are.
		return match (space_facts, file_facts) {
			(Some(facts), _) => sorts_next_line(teacher, facts, MIN_FACTS_FOR_TOPICS),
			(None, 1) => format!("{teacher} sorts this fact into a topic next."),
			(None, own) => sorts_next_line(teacher, own, 0),
		};
	}
	"Its files have no facts yet, so there is nothing to plan. Space info files never make facts.".to_owned()
}

fn weakest_first_rows(plan: &[Json], color_index: usize, tallies: &HashMap<SharedString, TopicTallyRecord>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let spot = tokens.spaces[color_index % tokens.spaces.len()].spot;
	let mut rows: Vec<AnyElement> = Vec::new();
	for (idx, day) in plan.iter().enumerate() {
		let day_str = day["day"].str_or_empty();
		let day_head = if idx == 0 { "Today".to_owned() } else { day_label(day_str) };
		for (t_idx, t) in day["topics"].items().iter().enumerate() {
			let tid = t["id"].str_or_empty();
			let tname = t["name"].str_or_empty().to_owned();
			let status = status_of(t);
			let dot_color = status_color(status, cx);
			let day_cell = if t_idx == 0 { day_head.clone() } else { String::new() };
			let day_w = px(7.4 * f32::from(tokens.type_.count.size)).max(px(96.));
			rows.push(
				h_flex()
					.w_full()
					.min_w_0()
					.min_h(px(34.))
					.py(px(4.))
					.items_center()
					.gap(px(12.))
					.child(
						div()
							.w(day_w)
							.flex_none()
							.children((!day_cell.is_empty()).then(|| Words::new(day_cell, Role::Count, spot).named(DETAIL_PAGE, &format!("plan-day-{idx}-{t_idx}")))),
					)
					.child(div().size(px(8.)).flex_none().rounded(tokens.radius.square).bg(dot_color))
					.child(div().flex_1().min_w_0().child(Words::new(tname, Role::Ui, tokens.text.one).named(DETAIL_PAGE, &format!("ramp-t-{tid}")).wraps()))
					.child(rate_words(tallies.get(tid), tid, cx))
					.into_any_element(),
			);
		}
	}
	v_flex().w_full().gap(px(2.)).children(rows).into_any_element()
}

/// A topic's rate at a row's end: its own width while the row has room, wrapped when it has not.
fn rate_words(tally: Option<&TopicTallyRecord>, tid: &str, cx: &App) -> AnyElement {
	let tally = tally.filter(|t| t.answered > 0).map_or_else(
		|| "not tested".to_owned(),
		|t| right_words(Tally { answered: t.answered as usize, right: t.right as usize, hinted: t.hinted as usize, partial: t.partial as usize, wrong: 0, dont_know: 0, rate: None }),
	);
	div().min_w_0().child(Words::new(tally, Role::Ui, cx.look().tokens.text.two).wraps().named(DETAIL_PAGE, &format!("ramp-r-{tid}"))).into_any_element()
}

fn flat_topic_rows(topics: &[Json], tallies: &HashMap<SharedString, TopicTallyRecord>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let rows: Vec<AnyElement> = topics
		.iter()
		.map(|t| {
			let tid = t["id"].str_or_empty();
			let tname = t["name"].str_or_empty().to_owned();
			let status = status_of(t);
			let dot_color = status_color(status, cx);
			h_flex()
				.w_full()
				.min_w_0()
				.min_h(px(34.))
				.py(px(4.))
				.items_center()
				.gap(px(12.))
				.child(div().size(px(8.)).flex_none().rounded(tokens.radius.square).bg(dot_color))
				.child(div().flex_1().min_w_0().child(Words::new(tname, Role::Ui, tokens.text.one).named(DETAIL_PAGE, &format!("ramp-t-{tid}")).wraps()))
				.child(rate_words(tallies.get(tid), tid, cx))
				.into_any_element()
		})
		.collect();
	v_flex().w_full().gap(px(2.)).children(rows).into_any_element()
}

/// Draws the `"Mocks"` glass panel with taken mocks and inline `MockBox` (when open).
pub(crate) fn mocks_panel(spec: &PathSpec<'_>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if !kind_takes_mocks(&spec.deadline.kind) {
		return None;
	}
	let (box_open, questions, limited, minutes, busy, error, removing) = {
		let s = spec.page.read(cx);
		(s.mock_box_open, s.mock_questions, s.mock_limited, s.mock_minutes, s.mock_busy, s.mock_error.clone(), s.removing_mock.clone())
	};
	let open = open_mock(spec.mocks);
	let box_el = (box_open && open.is_none()).then(|| {
		mock_box_card(spec.page, MockBoxState { questions, limited, minutes, busy, error: error.as_ref() }, window, cx)
	});
	let rows: Vec<AnyElement> = spec.mocks.iter().map(|m| mock_row(spec, m, removing.as_ref() == Some(&m.id), busy, window, cx)).collect();
	let err_el = (!box_open)
		.then(|| error.map(|msg| Words::new(msg, Role::Ui, cx.look().tokens.error_ink()).named(DETAIL_PAGE, "mocks-error").wraps()))
		.flatten();
	let failed = spec.mocks_failed.then(|| read_failed(spec.page, ("Couldn't read your mocks for this deadline.", "mocks-failed", "retry-mocks"), cx));

	if box_el.is_none() && rows.is_empty() && err_el.is_none() && failed.is_none() {
		return None;
	}

	let tokens = &cx.look().tokens;
	Some(
		sheet(cx)
			.id(reg("deadline:mocks"))
			.flex()
			.flex_col()
			.w_full()
			.px(px(22.))
			.py(px(20.))
			.gap(px(12.))
			.child(Words::new("Mocks", Role::Section, tokens.text.one).medium().named(DETAIL_PAGE, "mocks-title"))
			.children(box_el)
			.children(failed)
			.children(rows)
			.children(err_el)
			.test_support()
			.into_any_element(),
	)
}

/// Said with Try again, which reads the page again, where a part of the deadline page would show
/// when its read failed: the sentence, and the names of the sentence and of its key.
pub(crate) fn read_failed(page: &Entity<DeadlineDetailPage>, (words, name, retry): (&'static str, &str, &str), cx: &App) -> AnyElement {
	let page = page.clone();
	v_flex()
		.w_full()
		.gap(px(12.))
		.child(Words::new(words, Role::Body, cx.look().tokens.text.two).named(DETAIL_PAGE, name).wraps())
		.child(h_flex().child(keys::plain(DETAIL_PAGE, retry, "Try again", cx).on_click(move |_, _, cx| page.update(cx, DeadlineDetailPage::reload))))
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
	let tokens = &cx.look().tokens;
	let p_write = page.clone();
	let mut write_btn = keys::main(DETAIL_PAGE, "mock-write", "Write the mock", cx).px(px(20.));
	if !busy {
		write_btn = write_btn.on_click(move |_, _, cx| p_write.update(cx, DeadlineDetailPage::write_mock));
	} else {
		write_btn = write_btn.disabled(true);
	}
	let p_cancel = page.clone();
	let cancel_btn = Key::new(ctl(DETAIL_PAGE, "mock-cancel"), KeyKind::Tile)
		.h(tokens.size.key)
		.px(px(14.))
		.child(Words::new("Cancel", Role::Key, tokens.text.one).named(DETAIL_PAGE, "mock-cancel"))
		.on_click(move |_, _, cx| p_cancel.update(cx, DeadlineDetailPage::close_mock_box));

	let err_el = error.map(|msg| Words::new(msg.clone(), Role::Ui, tokens.error_ink()).named(DETAIL_PAGE, "mock-box-err").wraps());
	inset(cx)
		.id(reg("deadline:mock-box"))
		.flex()
		.flex_col()
		.w_full()
		.p(px(16.))
		.gap(px(12.))
		.child(q_stepper)
		.child(h_flex().w_full().flex_wrap().items_center().justify_between().gap(px(8.)).child(Words::new("Time", Role::Ui, tokens.text.two).named(DETAIL_PAGE, "mock-time-lbl")).child(time_seg))
		.children(m_stepper)
		.children(err_el)
		.child(h_flex().w_full().justify_end().gap(px(8.)).child(cancel_btn).child(write_btn))
		.test_support()
		.into_any_element()
}

fn stepper_row(label: &'static str, thing: &'static str, range: StepRange, value: i64, busy: bool, on_step: impl Fn(i64, &mut App) + Clone + 'static, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let counted = label.to_lowercase();
	let mut less = keys::sign(DETAIL_PAGE, &format!("{thing}-less"), "−", cx).aria_label(format!("Fewer {counted}"));
	let mut more = keys::sign(DETAIL_PAGE, &format!("{thing}-more"), "+", cx).aria_label(format!("More {counted}"));
	let on_less = on_step.clone();
	if !busy && value > range.min {
		less = less.on_click(move |_, _, cx| on_less(-range.step, cx));
	} else {
		less = less.disabled(true);
	}
	if !busy && value < range.max {
		more = more.on_click(move |_, _, cx| on_step(range.step, cx));
	} else {
		more = more.disabled(true);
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
				.child(div().min_w(px(36.)).flex().justify_center().child(Words::new(value.to_string(), Role::Count, tokens.text.one).named(DETAIL_PAGE, &format!("{thing}-val"))))
				.child(more),
		)
		.into_any_element()
}

fn mock_row(spec: &PathSpec<'_>, mock: &MockSummaryRecord, asking: bool, busy: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	if asking {
		let (p_go, p_keep, mid) = (spec.page.clone(), spec.page.clone(), mock.id.clone());
		let mut go = keys::danger(DETAIL_PAGE, &format!("mock-rm-go-{}", mock.id), "Remove", cx);
		let mut keep = keys::plain(DETAIL_PAGE, &format!("mock-rm-keep-{}", mock.id), "Keep", cx);
		if !busy {
			go = go.on_click(keys::once(move |_, cx| p_go.update(cx, |p, cx| p.confirm_remove_mock(mid.clone(), cx))));
			keep = keep.on_click(keys::once(move |_, cx| p_keep.update(cx, |p, cx| p.ask_remove_mock(None, cx))));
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
	let score_meter = (mock.state == MockState::Graded).then(|| step_blocks(mock.solved.unwrap_or(0), mock.questions, cx));
	let day = mock_day_label(mock.ended_at.as_deref().unwrap_or(&mock.created_at));
	let tokens = &cx.look().tokens;
	let open_key = Key::new(ctl(DETAIL_PAGE, &format!("mock-{}", mock.id)), KeyKind::Row)
		.ml(px(-8.))
		.flex_1()
		.min_w_0()
		.h(tokens.size.key)
		.px(px(8.))
		.gap(px(10.))
		.child(Words::new(format!("Mock {}", mock.n), Role::Ui, tokens.text.one).named(DETAIL_PAGE, &format!("mock-n-{}", mock.id)))
		.child(div().flex_1().min_w_0().child(Words::new(day, Role::Count, tokens.text.two).named(DETAIL_PAGE, &format!("mock-d-{}", mock.id)).cut()))
		.children(score_meter)
		.child(Words::new(mock_row_line(mock), Role::Count, tokens.text.one).named(DETAIL_PAGE, &format!("mock-s-{}", mock.id)))
		.child(Icon::new(IconName::ChevronRight).size(px(14.)).text_color(tokens.text.three))
		.on_click(go_to(spec.frame, Place::Mock { space: spec.space_id.clone(), mock: mock.id.clone() }, window));
	let (p_rm, mid) = (spec.page.clone(), mock.id.clone());
	let remove = format!("Remove Mock {}", mock.n);
	let rm_btn = keys::close(DETAIL_PAGE, &format!("mock-rm-{}", mock.id), cx)
		.tip(remove.clone())
		.aria_label(remove)
		.on_click(move |_, _, cx| p_rm.update(cx, |p, cx| p.ask_remove_mock(Some(mid.clone()), cx)));
	h_flex().w_full().min_w_0().items_center().gap(px(6.)).child(open_key).child(rm_btn).into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_note_says_no_facts_only_when_the_files_gave_none() {
		let note = |reading, file_facts, space_facts| path_note("Quigley", true, false, reading, file_facts, space_facts);
		assert_eq!(note(0, 0, Some(9)), "Its files have no facts yet, so there is nothing to plan. Space info files never make facts.");
		assert_eq!(note(0, 3, Some(3)), "Topics appear once this space has 4 facts.");
		assert_eq!(note(0, 3, Some(10)), "Quigley sorts these 10 facts into topics next.");
		assert_eq!(note(0, 3, None), "Quigley sorts these 3 facts into topics next.", "a space with topics has only this deadline's facts to sort");
		assert_eq!(note(0, 1, None), "Quigley sorts this fact into a topic next.");
		assert_eq!(note(1, 3, Some(3)), "Its files are still being read. The plan shows up once their facts are built.");
		assert_eq!(path_note("Quigley", false, false, 0, 0, Some(9)), "A plan shows up once it knows what's on it.");
	}

	/// A file added while the Graph is off waits until it is on again, so no read is promised.
	#[test]
	fn the_note_says_the_graph_is_off_while_it_holds_the_plan_back() {
		let note = |has_files, reading, file_facts| path_note("Quigley", has_files, true, reading, file_facts, None);
		let off = "No plan can be made while the Graph is off in Settings, Teacher.";
		assert_eq!(note(true, 1, 0), off, "its file waits");
		assert_eq!(note(true, 0, 3), off, "its facts are sorted into no topic");
		assert_eq!(note(true, 0, 0), "Its files have no facts yet, so there is nothing to plan. Space info files never make facts.");
		assert_eq!(note(false, 0, 0), "A plan shows up once it knows what's on it.");
	}
}
