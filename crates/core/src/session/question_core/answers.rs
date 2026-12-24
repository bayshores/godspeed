//! Deterministic choice shuffling, choice grading, and answer/skip input builders for lesson
//! questions (`quiz`, `probe`, `ask_user_question`, `explain`, `recall`, `write_code`, openers,
//! and review questions).

use gs_base::text::trim_message;
use gs_base::{clock, time};
use gs_json::{Json, json};

use super::{coerce_correct_answer, level_percent, parse_options_if_string};
use crate::messages::input_events::{ChatInput, dismissed_answer_payload};
use crate::session::turn_cause::DONT_KNOW;

/// One parsed choice option after optional deterministic shuffling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedChoice {
	pub label: String,
	pub value: String,
	pub description: Option<String>,
}

/// Choice options in display order alongside the 0-based indices of the correct options.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedChoices {
	pub choices: Vec<ResolvedChoice>,
	pub right: Vec<usize>,
}

/// Local verdict of a graded choice submission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceVerdict {
	Right,
	Wrong,
	DidntKnow,
}

/// Borrowed label/value pair for one displayed choice option.
pub struct ChoicePair<'a> {
	pub label: &'a str,
	pub value: &'a str,
}

/// Static question fields needed to build and grade a choice answer payload.
pub struct ChoiceAnswerSpec<'a> {
	pub question: &'a str,
	pub tool: &'a str,
	pub choices: &'a [ChoicePair<'a>],
	pub right: &'a [usize],
	pub allow_other: bool,
	pub question_type: Option<&'a str>,
	pub explanation: Option<&'a str>,
}

/// Learner inputs for a choice question submission.
pub struct ChoiceSubmission<'a> {
	pub picked: &'a [usize],
	pub dont_know: bool,
	pub confidence_level: Option<usize>,
	pub thinking: &'a str,
	pub other: Option<&'a str>,
}

fn trimmed(value: &Json) -> Option<&str> {
	value.as_str().map(str::trim).filter(|s| !s.is_empty())
}

/// Parses choice options and optional descriptions from question tool arguments, optionally applies
/// deterministic Fisher-Yates shuffling seeded by `shuffle_seed`, and resolves the 0-based right
/// indices after shuffling.
pub fn resolve_choices(args: &Json, shuffle_seed: Option<&str>) -> ResolvedChoices {
	let options = parse_options_if_string(args.get("options")).and_then(|v| v.as_arr().cloned()).unwrap_or_default();
	let mut choices: Vec<ResolvedChoice> = options
		.iter()
		.filter_map(|opt| {
			let label = trimmed(&opt["label"])?;
			let value = trimmed(&opt["value"]).unwrap_or(label);
			let description = trimmed(&opt["description"]).map(str::to_owned);
			Some(ResolvedChoice { label: label.to_owned(), value: value.to_owned(), description })
		})
		.collect();

	if let Some(seed) = shuffle_seed
		&& choices.len() > 1
	{
		let mut rng = Mulberry32::from_seed(seed);
		for i in (1..choices.len()).rev() {
			let j = (rng.next_f64() * (i + 1) as f64) as usize;
			choices.swap(i, j.min(i));
		}
	}

	let keys: Vec<String> = choices.iter().map(|c| c.value.clone()).collect();
	let coerced = coerce_correct_answer(&args["correctAnswer"], &keys);
	let right = choices
		.iter()
		.enumerate()
		// A label counts only when no option has that key: one option's label can be another's key.
		.filter(|(_, opt)| coerced.iter().any(|want| want == &opt.value || (want == &opt.label && !keys.contains(want))))
		.map(|(i, _)| i)
		.collect();
	ResolvedChoices { choices, right }
}

/// Builds a graded choice (`quiz`, `probe`, opener, review) or ungraded option-list
/// (`ask_user_question`) answer payload and its local verdict.
pub fn grade_choice_answer(spec: &ChoiceAnswerSpec<'_>, submission: &ChoiceSubmission<'_>) -> (Json, Option<ChoiceVerdict>) {
	let snapshot_options: Vec<Json> = spec.choices.iter().enumerate().map(|(i, opt)| json!({ "index": i + 1, "label": opt.label })).collect();
	let now = time::iso(clock::now_ms());
	let thinking_clean = submission.thinking.trim();

	if spec.allow_other {
		return (ask_choice_answer(spec, submission, snapshot_options, now, thinking_clean), None);
	}

	let mut out = json!({
		"kind": "quiz",
		"tool": spec.tool,
		"questionText": spec.question,
		"options": snapshot_options,
		"dontKnow": submission.dont_know,
		"answers": [],
		"correctIndices": spec.right.iter().map(|i| Json::from((i + 1) as i64)).collect::<Vec<_>>(),
		"answeredAt": now,
	});
	if let Some(obj) = out.as_obj_mut() {
		if let Some(qt) = spec.question_type {
			obj.insert("questionType", qt);
		}
		if let Some(expl) = spec.explanation {
			obj.insert("explanation", expl);
		}
		if !thinking_clean.is_empty() {
			obj.insert("thinking", thinking_clean);
		}
	}
	if submission.dont_know {
		if let Some(obj) = out.as_obj_mut() {
			obj.insert("correct", false);
		}
		return (out, Some(ChoiceVerdict::DidntKnow));
	}

	let sorted = sorted_picks(submission.picked, spec.choices.len());
	if sorted.is_empty() {
		if let Some(obj) = out.as_obj_mut() {
			obj.insert("dontKnow", true);
			obj.insert("correct", false);
		}
		return (out, Some(ChoiceVerdict::DidntKnow));
	}
	let answers = picked_answer_entries(&sorted, spec.choices);
	let mut right_sorted = spec.right.to_vec();
	right_sorted.sort_unstable();
	right_sorted.dedup();
	let correct = sorted == right_sorted;
	if let Some(obj) = out.as_obj_mut() {
		obj.insert("answers", Json::Arr(answers));
		obj.insert("correct", correct);
		if let Some(conf) = submission.confidence_level.and_then(|level| u8::try_from(level).ok()).map(level_percent) {
			obj.insert("confidence", conf);
		}
	}
	let verdict = if correct { ChoiceVerdict::Right } else { ChoiceVerdict::Wrong };
	(out, Some(verdict))
}

fn ask_choice_answer(
	spec: &ChoiceAnswerSpec<'_>,
	submission: &ChoiceSubmission<'_>,
	snapshot_options: Vec<Json>,
	now: String,
	thinking_clean: &str,
) -> Json {
	let sorted = sorted_picks(submission.picked, spec.choices.len());
	let answers = picked_answer_entries(&sorted, spec.choices);
	let mut out = json!({
		"kind": "ask",
		"tool": spec.tool,
		"questionText": spec.question,
		"options": snapshot_options,
		"dontKnow": false,
		"answers": answers,
		"answeredAt": now,
	});
	if let Some(obj) = out.as_obj_mut() {
		if submission.dont_know {
			obj.insert("other", DONT_KNOW);
		} else if let Some(own) = submission.other.map(str::trim).filter(|s| !s.is_empty()) {
			obj.insert("other", own);
		}
		if !thinking_clean.is_empty() && (submission.dont_know || !sorted.is_empty()) {
			obj.insert("thinking", thinking_clean);
		}
	}
	out
}

fn sorted_picks(picked: &[usize], option_count: usize) -> Vec<usize> {
	let mut sorted: Vec<usize> = picked.iter().copied().filter(|at| *at < option_count).collect();
	sorted.sort_unstable();
	sorted.dedup();
	sorted
}

fn picked_answer_entries(sorted: &[usize], choices: &[ChoicePair<'_>]) -> Vec<Json> {
	sorted
		.iter()
		.map(|&at| json!({ "index": at + 1, "label": choices[at].label, "value": choices[at].value }))
		.collect()
}

/// Builds the answer payload for a `write_code` question. Trailing whitespace is trimmed; leading
/// indentation is preserved. `"I don't know"` omits the code.
pub fn build_code_answer_payload(question: &str, language: &str, code: &str, dont_know: bool, thinking: &str) -> Json {
	let mut out = json!({
		"kind": "code",
		"tool": "write_code",
		"questionText": question,
		"dontKnow": dont_know,
		"answers": [],
		"language": language,
		"answeredAt": time::iso(clock::now_ms()),
	});
	let trimmed_end = code.trim_end();
	let thinking_clean = thinking.trim();
	if let Some(obj) = out.as_obj_mut() {
		if !dont_know && !trimmed_end.is_empty() {
			obj.insert("code", trimmed_end);
		}
		if !thinking_clean.is_empty() {
			obj.insert("thinking", thinking_clean);
		}
	}
	out
}

/// Builds the answer payload for a free-text written question (`explain`, `recall`, or text-mode
/// `ask_user_question`).
pub fn build_written_answer_payload(
	question: &str,
	kind_name: &str,
	tool: &str,
	committed: Option<&str>,
	text: &str,
	dont_know: bool,
) -> Json {
	let mut out = json!({
		"kind": kind_name,
		"tool": tool,
		"questionText": question,
		"dontKnow": dont_know && kind_name != "ask",
		"answers": [],
		"answeredAt": time::iso(clock::now_ms()),
	});
	if let Some(obj) = out.as_obj_mut() {
		if kind_name == "ask" {
			let body = if dont_know { DONT_KNOW } else { trim_message(text) };
			if !body.is_empty() {
				obj.insert("text", body);
			}
		} else {
			if !dont_know && !text.trim().is_empty() {
				obj.insert("text", trim_message(text));
			}
			if let Some(committed) = committed {
				obj.insert("committed", committed);
			}
		}
	}
	out
}

/// Wraps an answer payload as the wire `ChatInput`: `OpenerAnswer` for a next-topic opener, or
/// `Answer` for a teacher-asked question.
pub fn question_answer_input(tool_call_id: &str, opener_call_id: Option<&str>, answer: Json) -> ChatInput {
	match opener_call_id {
		Some(id) => ChatInput::OpenerAnswer { topic_done_call_id: id.to_owned(), answer: Some(answer) },
		None => ChatInput::Answer { tool_call_id: tool_call_id.to_owned(), answer },
	}
}

/// Builds the `ChatInput` that skips/dismisses a waiting question without recording a graded miss:
/// `OpenerAnswer { answer: None }` for a next-topic opener, or `Answer { dismissed: true }` for a
/// teacher-asked question.
pub fn question_skip_input(tool_call_id: &str, opener_call_id: Option<&str>, kind_name: &str, question: &str) -> ChatInput {
	if let Some(id) = opener_call_id {
		return ChatInput::OpenerAnswer { topic_done_call_id: id.to_owned(), answer: None };
	}
	ChatInput::Answer {
		tool_call_id: tool_call_id.to_owned(),
		answer: dismissed_answer_payload(kind_name, question),
	}
}

/// Deterministic mulberry32 PRNG seeded with FNV-1a over UTF-16 code units, so a lesson saved by
/// any version shuffles in the same order on every reload.
struct Mulberry32(u32);

impl Mulberry32 {
	fn from_seed(seed: &str) -> Self {
		let mut h: u32 = 2_166_136_261;
		for unit in seed.encode_utf16() {
			h ^= u32::from(unit);
			h = h.wrapping_mul(16_777_619);
		}
		Self(h)
	}

	fn next_f64(&mut self) -> f64 {
		self.0 = self.0.wrapping_add(0x6d2b_79f5);
		let mut t = (self.0 ^ (self.0 >> 15)).wrapping_mul(1 | self.0);
		t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
		f64::from(t ^ (t >> 14)) / 4_294_967_296.0
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn resolve_choices_shuffles_deterministically_and_tracks_right_indices() {
		let args = json!({
			"options": [
				{ "label": "Alpha", "value": "a", "description": "First" },
				{ "label": "Beta", "value": "b" },
				{ "label": "Gamma", "value": "c" },
				{ "label": "Delta", "value": "d" }
			],
			"correctAnswer": "c"
		});
		let first = resolve_choices(&args, Some("call_stable_42"));
		let second = resolve_choices(&args, Some("call_stable_42"));
		assert_eq!(first, second);
		assert_eq!(first.right.len(), 1);
		assert_eq!(first.choices[first.right[0]].value, "c");

		let unshuffled = resolve_choices(&args, None);
		assert_eq!(unshuffled.choices[0].label, "Alpha");
		assert_eq!(unshuffled.choices[0].description.as_deref(), Some("First"));
		assert_eq!(unshuffled.right, vec![2]);
	}

	#[test]
	fn a_label_that_is_another_options_key_is_not_a_right_answer() {
		let options = json!([
			{ "label": "0", "value": "1" },
			{ "label": "1", "value": "2" },
			{ "label": "2", "value": "3" },
			{ "label": "3", "value": "4" }
		]);
		let by_key = resolve_choices(&json!({ "options": options.clone(), "correctAnswer": "2" }), None);
		assert_eq!(by_key.right, vec![1], "only the option whose key is 2");
		let by_label = resolve_choices(&json!({ "options": options, "correctAnswer": "0" }), None);
		assert_eq!(by_label.right, vec![0], "a label that is no option's key still names its option");
	}

	#[test]
	fn grade_choice_answer_handles_quiz_multi_select_dont_know_and_ask_other() {
		let choices = [
			ChoicePair { label: "2", value: "2" },
			ChoicePair { label: "3", value: "3" },
			ChoicePair { label: "4", value: "4" },
		];
		let spec = ChoiceAnswerSpec {
			question: "Pick primes",
			tool: "quiz",
			choices: &choices,
			right: &[0, 1],
			allow_other: false,
			question_type: Some("check"),
			explanation: Some("2 and 3 are prime."),
		};
		let (ok, verdict) = grade_choice_answer(
			&spec,
			&ChoiceSubmission { picked: &[1, 0], dont_know: false, confidence_level: Some(4), thinking: "checked", other: None },
		);
		assert_eq!(verdict, Some(ChoiceVerdict::Right));
		assert_eq!(ok["correct"], json!(true));
		assert_eq!(ok["confidence"], json!(80.0));
		assert_eq!(ok["questionType"], json!("check"));
		assert_eq!(ok["explanation"], json!("2 and 3 are prime."));
		assert_eq!(ok["thinking"], json!("checked"));

		let (wrong, verdict) = grade_choice_answer(
			&spec,
			&ChoiceSubmission { picked: &[0], dont_know: false, confidence_level: Some(2), thinking: "", other: None },
		);
		assert_eq!(verdict, Some(ChoiceVerdict::Wrong));
		assert_eq!(wrong["correct"], json!(false));

		let (dk, verdict) = grade_choice_answer(
			&spec,
			&ChoiceSubmission { picked: &[], dont_know: true, confidence_level: Some(5), thinking: "unsure", other: None },
		);
		assert_eq!(verdict, Some(ChoiceVerdict::DidntKnow));
		assert_eq!(dk["dontKnow"], json!(true));
		assert_eq!(dk["correct"], json!(false));
		assert!(dk.get("confidence").is_none());

		let ask_spec = ChoiceAnswerSpec { allow_other: true, tool: "ask_user_question", right: &[], question_type: None, explanation: None, ..spec };
		let (ask_other, verdict) = grade_choice_answer(
			&ask_spec,
			&ChoiceSubmission { picked: &[], dont_know: false, confidence_level: None, thinking: "ignored without pick", other: Some("  custom  ") },
		);
		assert_eq!(verdict, None);
		assert_eq!(ask_other["kind"], json!("ask"));
		assert_eq!(ask_other["other"], json!("custom"));
		assert!(ask_other.get("thinking").is_none());

		let (picked_and_typed, _) = grade_choice_answer(
			&ask_spec,
			&ChoiceSubmission { picked: &[0], dont_know: false, confidence_level: None, thinking: "", other: Some(" only on weekdays ") },
		);
		assert_eq!(picked_and_typed["answers"], json!([{ "index": 1, "label": "2", "value": "2" }]));
		assert_eq!(picked_and_typed["other"], json!("only on weekdays"), "words typed beside a pick are sent with it");
	}

	#[test]
	fn code_written_and_wire_input_builders_match_contract() {
		let code = build_code_answer_payload("Sum", "python", "    return a + b   \n", false, "simple");
		assert_eq!(code["kind"], json!("code"));
		assert_eq!(code["code"], json!("    return a + b"));
		assert_eq!(code["thinking"], json!("simple"));

		let dk_code = build_code_answer_payload("Sum", "python", "ignored", true, "");
		assert!(dk_code.get("code").is_none());
		assert_eq!(dk_code["dontKnow"], json!(true));

		let explain = build_written_answer_payload("Why?", "explain", "explain", Some("Because."), "  My answer  ", false);
		assert_eq!(explain["text"], json!("My answer"));
		assert_eq!(explain["committed"], json!("Because."));
		assert_eq!(explain["dontKnow"], json!(false));
		let code = build_written_answer_payload("Why?", "explain", "explain", None, "    x = 1\n    y = 2\n", false);
		assert_eq!(code["text"], json!("    x = 1\n    y = 2"));

		let ask_dk = build_written_answer_payload("Topic?", "ask", "ask_user_question", None, "", true);
		assert_eq!(ask_dk["dontKnow"], json!(false));
		assert_eq!(ask_dk["text"], json!(DONT_KNOW));

		assert_eq!(
			question_answer_input("c1", Some("td1"), json!({ "kind": "quiz" })),
			ChatInput::OpenerAnswer { topic_done_call_id: "td1".to_owned(), answer: Some(json!({ "kind": "quiz" })) },
		);
		assert_eq!(
			question_answer_input("c1", None, json!({ "kind": "quiz" })),
			ChatInput::Answer { tool_call_id: "c1".to_owned(), answer: json!({ "kind": "quiz" }) },
		);
		assert_eq!(
			question_skip_input("c1", Some("td1"), "quiz", "Q?"),
			ChatInput::OpenerAnswer { topic_done_call_id: "td1".to_owned(), answer: None },
		);
		match question_skip_input("c1", None, "quiz", "Q?") {
			ChatInput::Answer { tool_call_id, answer } => {
				assert_eq!(tool_call_id, "c1");
				assert_eq!(answer["kind"], json!("quiz"));
				assert_eq!(answer["questionText"], json!("Q?"));
				assert_eq!(answer["dismissed"], json!(true));
				assert_eq!(answer["dontKnow"], json!(false));
				assert_eq!(answer["answers"], json!([]));
			}
			other => panic!("expected Answer, got {other:?}"),
		}
	}
}
