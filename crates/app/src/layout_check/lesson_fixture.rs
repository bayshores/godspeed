//! Test-only fixed lesson records and printed page fixture for the Mac headless layout check.
//! Production code never references this module.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_core::contracts::chat::ChatKind;
use gs_core::spaces::work_weight::WeightTier;
use gs_json::json;

use crate::derive::lesson::Verdict;
use crate::derive::lesson_layout::SheetLabel;
use crate::reading::cite::Source;
use crate::records::lesson::{ApprovalItem, LessonPlan, LessonRecord, PendingQuestion, PlanStep, StepJump};
use crate::records::lesson_items::{AnsweredMore, AnsweredRecord, FigureData, RecordItem};
use crate::records::lesson_approvals::{ApprovalKind, ApprovalSubject, ApprovalSubjectKind, PlanApprovalItem};
use crate::records::lesson_questions::build_pending_question;

pub(super) const SPACE: &str = "spc_prob";
pub(super) const CHAT_ID: &str = "chat_bayes";

pub(super) const PAGE_BYTES: &[u8] = include_bytes!("fixtures/page-12.png");

const STEP_ONE: &str = "A test for a disease is right $99\\%$ of the time, and $1\\%$ of people have the disease. **Bayes' rule** turns what we know, $P(+ \\mid D)$, into what we want, $P(D \\mid +)$ [[f_0123456789ab/p. 12/Week 6 slides.pdf]].\n\n$$\nP(D \\mid +) = \\frac{P(+ \\mid D)\\,P(D)}{P(+ \\mid D)\\,P(D) + P(+ \\mid \\neg D)\\,P(\\neg D)}\n$$\n\nA **positive test** is less sure than it sounds. The sum over both cases, $\\sum_{d} P(+ \\mid d)\\,P(d)$, is the chance of a positive test at all [[f_0123456789ab/p. 12/Week 6 slides.pdf]].\n\nA simulation of many people gives the same answer as the formula:\n\n```python\nimport random\n\ndef chance_sick_if_positive(people: int = 100_000) -> float:\n    sick_and_positive = positive = 0\n    for _ in range(people):\n        sick = random.random() < 0.01\n        tested_positive = random.random() < (0.99 if sick else 0.01)\n        positive += tested_positive\n        sick_and_positive += sick and tested_positive\n    return sick_and_positive / positive  # about 0.5\n```";

const STEP_TWO: &str = "**Bayes' rule** turns the chance of a positive test when you have the disease into the chance of the disease when you test positive:\n\n$$\nP(D \\mid +) = \\frac{P(+ \\mid D)\\,P(D)}{P(+)}\n$$\n\nThe bottom, $P(+)$, counts every way to test positive: people who have the disease and test positive, and **healthy people** who test positive anyway. Page 12 of the slides counts both for 10,000 people.";

pub(super) const REPLY_STREAM: &str = "Most people guess near 99%, because the test sounds almost sure. Count out of 10,000 people instead: 100 have the disease and 99 test positive; 9,900 do not and 99 test positive anyway.";

/// A source mark of `range` in the file `name`, whose id is `file_id`.
pub(super) fn file_mark(file_id: &str, range: &str, name: &str) -> Source {
	Source::File { file_id: file_id.to_owned(), range: range.to_owned(), name: name.to_owned(), quote: None }
}

/// A long reply to stream: a paragraph, then the first step's text with its formula and its code.
pub(super) fn long_reply() -> String {
	format!("{REPLY_STREAM}\n\n{STEP_ONE}")
}

/// A long chat of 246 blocks: 60 rounds of a question, two of the teacher's passages with math and
/// code, and an answered check, with the slide's picture every tenth round.
pub(super) fn long_chat_record() -> LessonRecord {
	let mut items = Vec::new();
	for round in 0..60 {
		items.push(RecordItem::Learner(SharedString::from(format!("Round {round}: why does a rare disease give so many false positives?")), Vec::new()));
		items.push(RecordItem::Teacher(SharedString::from(STEP_ONE)));
		items.push(RecordItem::Teacher(SharedString::from(STEP_TWO)));
		if round % 10 == 0 {
			items.push(RecordItem::Figure(figure_data()));
		}
		items.push(RecordItem::Answered(answered_choice(&format!("q_round_{round}"))));
	}
	LessonRecord { items, ..plain_chat_record(CHAT_ID, "Bayes' rule, round after round", Some(SPACE), false) }
}

pub(super) fn answered_choice(tool_call_id: &str) -> AnsweredRecord {
	AnsweredRecord {
		tool_call_id: SharedString::from(tool_call_id.to_owned()),
		question: choice_question().question,
		details: None,
		options: vec![SharedString::from("About 9%"), SharedString::from("About 50%"), SharedString::from("About 90%")],
		is_choice: true,
		is_code: false,
		given_text: Some(SharedString::from("About 9%")),
		own_words: None,
		dont_know: false,
		verdict: Some(Verdict::Right),
		right_text: Some(SharedString::from("About 9%")),
		thinking: Some(SharedString::from("Base rate is 1%, so false positives dominate.")),
		files: Vec::new(),
		more: Some(AnsweredMore {
			kind: SharedString::from("Quiz, sure 4 of 5"),
			others: vec![SharedString::from("About 50%"), SharedString::from("About 90%")],
			explanation: Some(SharedString::from("Of $10{,}000$ people, $99$ sick ones and about $1{,}000$ healthy ones test positive, so $P(D \\mid +) \\approx \\frac{99}{1{,}099} \\approx 9\\%$.")),
		}),
	}
}

pub(super) fn figure_data() -> FigureData {
	FigureData {
		bytes: Arc::from(PAGE_BYTES),
		file: SharedString::from("Week 6 slides.pdf"),
		page_label: SharedString::from("Page 12"),
		caption: SharedString::from("Week 6 slides.pdf, p. 12"),
	}
}

/// A plan that branches after its first step and joins again at its last, so it has a map.
pub(super) fn plan(done: usize, current: Option<usize>) -> LessonPlan {
	let steps = ["False positives", "Bayes' rule", "Base rates", "Updating twice"]
		.into_iter()
		.enumerate()
		.map(|(i, title)| PlanStep { id: SharedString::from(format!("step_{i}")), title: SharedString::from(title), jump: None, visited: i < current.unwrap_or(done) })
		.collect();
	LessonPlan { steps, done, current, links: vec![(0, 1), (0, 2), (1, 3), (2, 3)] }
}

/// Realistic 8-step branching plan with mixed 1/2/3-line titles (including a long counting title)
/// and a jump target on step 0 so both horizontal scrolling and interactive map nodes are tested.
pub(super) fn eight_step_branching_plan() -> LessonPlan {
	let titles = [
		"Logic and proofs",
		"Sets and functions",
		"Big-O asymptotics",
		"Loop invariants and induction",
		"Counting: stars and bars, inclusion-exclusion",
		"Probability and expected value",
		"Encoding: Huffman codes and ranking",
		"Graphs: Euler paths, DAGs, trees",
	];
	let steps = titles
		.into_iter()
		.enumerate()
		.map(|(i, title)| PlanStep {
			id: SharedString::from(format!("s{i}")),
			title: SharedString::from(title),
			jump: (i == 0).then(|| StepJump { to: SharedString::from("q_choice"), right: Some((3, 4)) }),
			visited: i < 2,
		})
		.collect();
	let links = vec![(0, 1), (0, 2), (1, 3), (2, 3), (3, 4), (3, 5), (4, 6), (5, 6), (6, 7)];
	LessonPlan { steps, done: 2, current: Some(2), links }
}

pub(super) fn eight_step_record() -> LessonRecord {
	let mut record = after_choice_record();
	record.plan = eight_step_branching_plan();
	record.pending = None;
	record
}

pub(super) fn choice_question() -> PendingQuestion {
	build_pending_question(
		"q_choice",
		None,
		"quiz",
		&json!({
			"question": "With a base rate of $1\\%$ and a $10\\%$ false-positive rate, roughly what is $P(D \\mid +)$?",
			"options": [
				{ "label": "About 99%" },
				{ "label": "About 50%" },
				{ "label": "About 9%" },
				{ "label": "About 1%" }
			],
			"correctAnswer": "About 9%",
		}),
	)
}

pub(super) fn choice_right() -> usize {
	choice_question().right_indices().first().copied().unwrap_or(0)
}

pub(super) fn typed_question() -> PendingQuestion {
	build_pending_question(
		"q_typed",
		None,
		"explain",
		&json!({
			"question": "Write $P(D \\mid +)$ as a fraction when 99 sick and 99 healthy people test positive.",
			"correctAnswer": "\\frac{1}{2}",
		}),
	)
}

pub(super) fn approval_item() -> ApprovalItem {
	ApprovalItem {
		id: SharedString::from("appr_search"),
		text: SharedString::from("Quigley wants to search the web for this."),
		kind: ApprovalKind::Permission {
			subject: Some(ApprovalSubject {
				kind: ApprovalSubjectKind::Search,
				text: SharedString::from("bayes medical test screening false positive rate"),
			}),
		},
		from_job: false,
	}
}

pub(super) fn plan_approval_item() -> ApprovalItem {
	ApprovalItem {
		id: SharedString::from("plan_update"),
		text: SharedString::from("Update Probability notes"),
		kind: ApprovalKind::Plan {
			title: SharedString::from("Update Probability notes"),
			summary: Some(SharedString::from("Review Week 6 slides and sync the upcoming homework deadlines.")),
			weight_tier: WeightTier::Medium,
			weight_label: Some(SharedString::from("2 files, ~8k tokens")),
			items: vec![
				PlanApprovalItem { id: SharedString::from("hw7"), label: SharedString::from("Add Homework 7"), detail: Some(SharedString::from("Due Friday at 5:00 PM")) },
				PlanApprovalItem { id: SharedString::from("slides"), label: SharedString::from("Read Week 6 slides.pdf"), detail: Some(SharedString::from("Extract Bayes' rule examples")) },
				PlanApprovalItem { id: SharedString::from("notes"), label: SharedString::from("Refresh study sheet"), detail: None },
			],
		},
		from_job: false,
	}
}

pub(super) fn arrival_record() -> LessonRecord {
	LessonRecord {
		id: SharedString::from(CHAT_ID),
		title: SharedString::from("Bayes' rule and false positives"),
		space_id: Some(SharedString::from(SPACE)),
		deadline_id: None,
		kind: ChatKind::Chat,
		plan_running: true,
		must_answer_first: true,
		plan: plan(1, Some(1)),
		items: vec![RecordItem::Teacher(SharedString::from(STEP_ONE)), RecordItem::Teacher(SharedString::from(STEP_TWO)), RecordItem::Figure(figure_data())],
		kept: Vec::new(),
		pending: Some(choice_question()),
		at_end: false,
		unstarted: false,
		teacher_spoke: true,
		after_give_up: false,
		open_problem: false,
		sheet_labels: HashMap::from([(0, SheetLabel::step(1, "False positives".into())), (1, SheetLabel::step(2, "Bayes' rule".into()))]),
	}
}

pub(super) fn after_choice_record() -> LessonRecord {
	let mut record = arrival_record();
	record.plan = plan(2, Some(2));
	record.items.push(RecordItem::Answered(answered_choice("q_choice")));
	record.pending = Some(typed_question());
	record
}

pub(super) fn empty_record() -> LessonRecord {
	LessonRecord {
		id: SharedString::from(CHAT_ID),
		title: SharedString::from("Bayes' rule and false positives"),
		space_id: Some(SharedString::from(SPACE)),
		deadline_id: None,
		kind: ChatKind::Chat,
		plan_running: true,
		must_answer_first: false,
		plan: plan(0, Some(0)),
		items: Vec::new(),
		kept: Vec::new(),
		pending: None,
		at_end: false,
		unstarted: false,
		teacher_spoke: false,
		after_give_up: false,
		open_problem: false,
		sheet_labels: HashMap::new(),
	}
}

pub(super) fn unstarted_record() -> LessonRecord {
	LessonRecord { unstarted: true, ..empty_record() }
}

/// A plain chat (no running study plan) with an optional space and an optional skipped check.
pub(super) fn plain_chat_record(id: &str, title: &str, space_id: Option<&str>, with_skipped_check: bool) -> LessonRecord {
	let mut items = vec![
		RecordItem::Learner(SharedString::from("Why does a positive test for a rare disease still have so many false positives?"), Vec::new()),
		RecordItem::Teacher(SharedString::from(
			"With a $1\\%$ base rate and a $99\\%$ accurate test, out of $10{,}000$ people about $99$ sick people and $99$ healthy people test positive, so $P(D \\mid +) \\approx 50\\%$.",
		)),
	];
	if with_skipped_check {
		items.push(RecordItem::Answered(AnsweredRecord {
			tool_call_id: SharedString::from("q_skipped_check"),
			question: SharedString::from("If the base rate drops to 0.1%, does P(D | +) go up or down?"),
			details: None,
			options: vec![SharedString::from("Up"), SharedString::from("Down")],
			is_choice: true,
			is_code: false,
			given_text: None,
			own_words: None,
			dont_know: false,
			verdict: Some(Verdict::Skipped),
			right_text: None,
			thinking: None,
			files: Vec::new(),
			more: None,
		}));
	}
	LessonRecord {
		id: SharedString::from(id.to_owned()),
		title: SharedString::from(title.to_owned()),
		space_id: space_id.map(|s| SharedString::from(s.to_owned())),
		deadline_id: None,
		kind: ChatKind::Chat,
		plan_running: false,
		must_answer_first: false,
		plan: LessonPlan::default(),
		items,
		kept: Vec::new(),
		pending: None,
		at_end: false,
		unstarted: false,
		teacher_spoke: true,
		after_give_up: false,
		open_problem: false,
		sheet_labels: HashMap::new(),
	}
}
