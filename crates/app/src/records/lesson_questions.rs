//! Parsing, deterministic shuffling, and graded answer builders for every lesson question tool:
//! `quiz`, `probe`, `ask_user_question`, `explain`, `recall`, `write_code`, next-topic openers,
//! and app-posed questions from earlier.

use gpui_kit::SharedString;
use gs_base::{clock, time};
use gs_core::session::question_core::{coerce_correct_answer, level_percent, parse_options_if_string};
use gs_core::session::turn_cause::DONT_KNOW;
use gs_json::{Json, json};

use super::JsonExt;
use super::lesson::{ChoiceOption, PendingQuestion, QuestionKind};
use crate::derive::lesson::{Verdict, WARM_UP};

/// Rich metadata for a choice question (single-select or multi-select quiz, probe, ask with
/// options, next-topic opener, or question from earlier).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ChoiceSpec {
	pub(crate) choices: Vec<ChoiceOption>,
	pub(crate) descriptions: Vec<Option<SharedString>>,
	pub(crate) right: Vec<usize>,
	pub(crate) multi: bool,
	/// True for `ask_user_question` with options: box text submits as `other` when nothing is picked.
	pub(crate) allow_other: bool,
	/// True for quiz, probe, opener, and review questions; false for `ask_user_question`.
	pub(crate) show_confidence: bool,
	pub(crate) details: Option<SharedString>,
	pub(crate) tag: &'static str,
	pub(crate) tool: &'static str,
	pub(crate) question_type: Option<SharedString>,
	pub(crate) explanation: Option<SharedString>,
	/// Set for app-posed "From earlier" review questions (`{chatId, toolCallId}`).
	pub(crate) review_of: Option<Json>,
	pub(crate) review_topic: Option<SharedString>,
	/// Full payload returned by `gs_services::turns::review::next_review` for post-answer display.
	pub(crate) review_raw: Option<Json>,
}

/// Metadata for a free-text written question (`explain`, `recall`, or text-mode `ask_user_question`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WrittenSpec {
	pub(crate) correct_answer: Option<SharedString>,
	pub(crate) kind_name: &'static str,
	pub(crate) tool: &'static str,
	pub(crate) tag: &'static str,
	pub(crate) details: Option<SharedString>,
}

/// Metadata for a `write_code` question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CodeSpec {
	pub(crate) language: SharedString,
	pub(crate) starter: SharedString,
	pub(crate) details: Option<SharedString>,
	pub(crate) tag: &'static str,
}

impl PendingQuestion {
	/// True when the answer control sits above the writing box (choices, code editor, or review).
	pub(crate) fn is_choice(&self) -> bool {
		matches!(self.kind, QuestionKind::MultiChoice(_) | QuestionKind::Code(_))
	}

	pub(crate) fn is_code(&self) -> bool {
		matches!(self.kind, QuestionKind::Code(_))
	}

	pub(crate) fn code_spec(&self) -> Option<&CodeSpec> {
		match &self.kind {
			QuestionKind::Code(spec) => Some(spec),
			_ => None,
		}
	}

	pub(crate) fn is_multi(&self) -> bool {
		matches!(&self.kind, QuestionKind::MultiChoice(spec) if spec.multi)
	}

	pub(crate) fn allow_other(&self) -> bool {
		matches!(&self.kind, QuestionKind::MultiChoice(spec) if spec.allow_other)
	}

	pub(crate) fn show_confidence(&self) -> bool {
		match &self.kind {
			QuestionKind::MultiChoice(spec) => spec.show_confidence,
			QuestionKind::Written(_) | QuestionKind::Code(_) => false,
		}
	}

	pub(crate) fn is_review(&self) -> bool {
		self.review_of().is_some()
	}

	/// True when this waiting question is a plain-chat `quiz` or `ask_user_question` that the
	/// server folds to dismissed if the learner sends a regular message instead of answering it.
	pub(crate) fn is_ignorable_check(&self) -> bool {
		if self.opener_call_id.is_some() || self.is_review() {
			return false;
		}
		match &self.kind {
			QuestionKind::MultiChoice(spec) => matches!(spec.tool, "quiz" | "ask_user_question"),
			QuestionKind::Written(spec) => spec.tool == "ask_user_question",
			QuestionKind::Code(_) => false,
		}
	}

	pub(crate) fn review_of(&self) -> Option<&Json> {
		match &self.kind {
			QuestionKind::MultiChoice(spec) => spec.review_of.as_ref(),
			_ => None,
		}
	}

	pub(crate) fn review_topic(&self) -> Option<&SharedString> {
		match &self.kind {
			QuestionKind::MultiChoice(spec) => spec.review_topic.as_ref(),
			_ => None,
		}
	}

	pub(crate) fn review_raw(&self) -> Option<&Json> {
		match &self.kind {
			QuestionKind::MultiChoice(spec) => spec.review_raw.as_ref(),
			_ => None,
		}
	}

	pub(crate) fn details(&self) -> Option<&SharedString> {
		match &self.kind {
			QuestionKind::MultiChoice(spec) => spec.details.as_ref(),
			QuestionKind::Written(spec) => spec.details.as_ref(),
			QuestionKind::Code(spec) => spec.details.as_ref(),
		}
	}

	pub(crate) fn tag(&self) -> Option<&'static str> {
		match &self.kind {
			QuestionKind::MultiChoice(spec) => Some(spec.tag),
			QuestionKind::Written(spec) => Some(spec.tag),
			QuestionKind::Code(spec) => Some(spec.tag),
		}
	}

	pub(crate) fn choices(&self) -> &[ChoiceOption] {
		match &self.kind {
			QuestionKind::MultiChoice(spec) => &spec.choices,
			QuestionKind::Written(_) | QuestionKind::Code(_) => &[],
		}
	}

	pub(crate) fn option_description(&self, at: usize) -> Option<&SharedString> {
		match &self.kind {
			QuestionKind::MultiChoice(spec) => spec.descriptions.get(at).and_then(Option::as_ref),
			_ => None,
		}
	}

	pub(crate) fn right_indices(&self) -> &[usize] {
		match &self.kind {
			QuestionKind::MultiChoice(spec) => &spec.right,
			QuestionKind::Written(_) | QuestionKind::Code(_) => &[],
		}
	}

	pub(crate) fn typed_right(&self) -> Option<&SharedString> {
		match &self.kind {
			QuestionKind::Written(spec) => spec.correct_answer.as_ref(),
			QuestionKind::MultiChoice(_) | QuestionKind::Code(_) => None,
		}
	}
}

/// Normalizes a `write_code` language name to one lowercase word, defaulting to `"c"`.
pub(crate) fn code_language(raw: Option<&str>) -> SharedString {
	let name = raw.map(str::trim).unwrap_or_default().to_ascii_lowercase();
	if name.is_empty() {
		SharedString::from("c")
	} else if name == "c++" {
		SharedString::from("cpp")
	} else {
		SharedString::from(name)
	}
}

/// The short tag word for a question tool and optional quiz role (`"predict"` or `"check"`).
pub(crate) fn question_tag(tool: &str, quiz_type: Option<&str>) -> &'static str {
	match tool {
		"probe" => WARM_UP,
		"recall" => "Recall",
		"quiz" if quiz_type == Some("predict") => "Prediction",
		"quiz" => "Quiz",
		"explain" => "Explain",
		"write_code" => "Code",
		_ => "Question",
	}
}

/// Parses any waiting question tool call into a typed `PendingQuestion`.
pub(crate) fn build_pending_question(tool_call_id: &str, opener_call_id: Option<&str>, tool: &str, args: &Json) -> PendingQuestion {
	let question = args["question"].shared();
	let details = args["details"].trimmed_shared().or_else(|| args["context"].trimmed_shared());
	let tool_static = canonical_tool(tool);
	if tool_static == "write_code" {
		let language = code_language(args["language"].as_str());
		let starter = args["starter"].shared();
		return PendingQuestion {
			tool_call_id: SharedString::from(tool_call_id.to_owned()),
			opener_call_id: opener_call_id.map(|id| SharedString::from(id.to_owned())),
			question,
			kind: QuestionKind::Code(Box::new(CodeSpec { language, starter, details, tag: question_tag(tool_static, None) })),
		};
	}

	let quiz_type = normalized_quiz_type(args["type"].as_str());
	let should_shuffle = matches!(tool_static, "quiz" | "probe");
	let (choices, descriptions, right) = choice_options_descriptions_and_right(args, should_shuffle.then_some(tool_call_id));
	if !choices.is_empty() {
		let multi = args["multiSelect"].truthy() || right.len() > 1;
		let is_ask = tool_static == "ask_user_question";
		let explanation = args["explanation"].trimmed_shared();
		return PendingQuestion {
			tool_call_id: SharedString::from(tool_call_id.to_owned()),
			opener_call_id: opener_call_id.map(|id| SharedString::from(id.to_owned())),
			question,
			kind: QuestionKind::MultiChoice(Box::new(ChoiceSpec {
				choices,
				descriptions,
				right,
				multi,
				allow_other: is_ask,
				show_confidence: !is_ask,
				details,
				tag: question_tag(tool_static, quiz_type.as_deref()),
				tool: tool_static,
				question_type: quiz_type.map(SharedString::from),
				explanation,
				review_of: None,
				review_topic: None,
				review_raw: None,
			})),
		};
	}

	let correct_answer = args["correctAnswer"].trimmed_shared();
	let kind_name = if matches!(tool_static, "explain" | "recall") { "explain" } else { "ask" };
	PendingQuestion {
		tool_call_id: SharedString::from(tool_call_id.to_owned()),
		opener_call_id: opener_call_id.map(|id| SharedString::from(id.to_owned())),
		question,
		kind: QuestionKind::Written(Box::new(WrittenSpec {
			correct_answer,
			kind_name,
			tool: tool_static,
			tag: question_tag(tool_static, quiz_type.as_deref()),
			details,
		})),
	}
}

/// Converts a payload from `gs_services::turns::review::next_review` (`{of, nodeId, topic, quiz}`)
/// into an app-posed `PendingQuestion` so it renders in Your turn and grades locally.
pub(crate) fn review_pending_question(raw: &Json) -> Option<PendingQuestion> {
	let of = raw.get("of")?.clone();
	let chat = of["chatId"].as_str()?;
	let call = of["toolCallId"].as_str()?;
	let id = format!("review:{chat}:{call}");
	let quiz = raw.get("quiz")?;
	let question = quiz["question"].shared();
	if question.trim().is_empty() {
		return None;
	}
	let (choices, descriptions, right) = choice_options_descriptions_and_right(quiz, Some(call));
	if choices.is_empty() {
		return None;
	}
	let topic = raw["topic"].as_str().filter(|t| !t.trim().is_empty()).or_else(|| raw["nodeId"].as_str()).unwrap_or("Earlier topic");
	let multi = quiz["multiSelect"].truthy() || right.len() > 1;
	Some(PendingQuestion {
		tool_call_id: SharedString::from(id),
		opener_call_id: None,
		question,
		kind: QuestionKind::MultiChoice(Box::new(ChoiceSpec {
			choices,
			descriptions,
			right,
			multi,
			allow_other: false,
			show_confidence: true,
			details: quiz["details"].trimmed_shared(),
			tag: "From earlier",
			tool: "quiz",
			question_type: normalized_quiz_type(quiz["type"].as_str()).map(SharedString::from),
			explanation: quiz["explanation"].trimmed_shared(),
			review_of: Some(of),
			review_topic: Some(SharedString::from(topic.to_owned())),
			review_raw: Some(raw.clone()),
		})),
	})
}

/// Builds a graded choice (`quiz`, `probe`, opener, review) or ungraded option-list
/// (`ask_user_question`) answer payload and its local verdict.
pub(crate) fn build_choice_answer(
	question: &PendingQuestion,
	picked: &[usize],
	dont_know: bool,
	sure: Option<usize>,
	thinking: &str,
	other: Option<&str>,
) -> (Json, Option<Verdict>) {
	let options = question.choices();
	let right = question.right_indices();
	let (tool, is_ask, question_type, explanation) = match &question.kind {
		QuestionKind::MultiChoice(spec) => (spec.tool, spec.allow_other, spec.question_type.as_deref(), spec.explanation.as_deref()),
		_ => ("quiz", false, None, None),
	};
	let snapshot_options: Vec<Json> = options.iter().enumerate().map(|(i, opt)| json!({ "index": i + 1, "label": opt.label.as_ref() })).collect();
	let now = time::iso(clock::now_ms());
	let thinking_clean = thinking.trim();

	if is_ask {
		let mut sorted: Vec<usize> = picked.iter().copied().filter(|at| *at < options.len()).collect();
		sorted.sort_unstable();
		sorted.dedup();
		let answers: Vec<Json> = sorted
			.iter()
			.map(|&at| json!({ "index": at + 1, "label": options[at].label.as_ref(), "value": options[at].value.as_ref() }))
			.collect();
		let mut out = json!({
			"kind": "ask",
			"tool": tool,
			"questionText": question.question.as_ref(),
			"options": snapshot_options,
			"dontKnow": false,
			"answers": answers,
			"answeredAt": now,
		});
		if let Some(obj) = out.as_obj_mut() {
			if dont_know {
				obj.insert("other", DONT_KNOW);
			} else if answers.is_empty()
				&& let Some(own) = other.map(str::trim).filter(|s| !s.is_empty())
			{
				obj.insert("other", own);
			}
			if !thinking_clean.is_empty() && (dont_know || !answers.is_empty()) {
				obj.insert("thinking", thinking_clean);
			}
		}
		return (out, None);
	}

	let mut out = json!({
		"kind": "quiz",
		"tool": tool,
		"questionText": question.question.as_ref(),
		"options": snapshot_options,
		"dontKnow": dont_know,
		"answers": [],
		"correctIndices": right.iter().map(|i| Json::from((i + 1) as i64)).collect::<Vec<_>>(),
		"answeredAt": now,
	});
	if let Some(obj) = out.as_obj_mut() {
		if let Some(qt) = question_type {
			obj.insert("questionType", qt);
		}
		if let Some(expl) = explanation {
			obj.insert("explanation", expl);
		}
		if !thinking_clean.is_empty() {
			obj.insert("thinking", thinking_clean);
		}
	}
	if dont_know {
		if let Some(obj) = out.as_obj_mut() {
			obj.insert("correct", false);
		}
		return (out, Some(Verdict::DidntKnow));
	}

	let mut sorted: Vec<usize> = picked.iter().copied().filter(|at| *at < options.len()).collect();
	sorted.sort_unstable();
	sorted.dedup();
	if sorted.is_empty() {
		if let Some(obj) = out.as_obj_mut() {
			obj.insert("dontKnow", true);
			obj.insert("correct", false);
		}
		return (out, Some(Verdict::DidntKnow));
	}
	let answers: Vec<Json> = sorted
		.iter()
		.map(|&at| json!({ "index": at + 1, "label": options[at].label.as_ref(), "value": options[at].value.as_ref() }))
		.collect();
	let mut right_sorted = right.to_vec();
	right_sorted.sort_unstable();
	right_sorted.dedup();
	let correct = sorted == right_sorted;
	if let Some(obj) = out.as_obj_mut() {
		obj.insert("answers", Json::Arr(answers));
		obj.insert("correct", correct);
		if let Some(conf) = sure.and_then(|level| u8::try_from(level).ok()).map(level_percent) {
			obj.insert("confidence", conf);
		}
	}
	let verdict = if correct { Verdict::Right } else { Verdict::Wrong };
	(out, Some(verdict))
}

/// Builds the answer the "I don't know" key gives `question`, with a graded choice's verdict.
pub(crate) fn build_dont_know_answer(question: &PendingQuestion) -> (Json, Option<Verdict>) {
	if question.is_code() {
		(build_code_answer(question, "", true, ""), None)
	} else if question.is_choice() {
		build_choice_answer(question, &[], true, None, "", None)
	} else {
		(build_written_answer(question, DONT_KNOW, true), None)
	}
}

/// The right options' labels as an answered question shows them. None when no option is right.
pub(crate) fn right_answer_text(choices: &[ChoiceOption], right: &[usize]) -> Option<SharedString> {
	let labels: Vec<&str> = right.iter().filter_map(|&at| choices.get(at)).map(|option| option.label.as_ref()).collect();
	(!labels.is_empty()).then(|| SharedString::from(labels.join(" and ")))
}

/// Builds the answer payload for a `write_code` question. Trailing whitespace is trimmed; leading
/// indentation is preserved. `"I don't know"` omits the code.
pub(crate) fn build_code_answer(question: &PendingQuestion, code: &str, dont_know: bool, thinking: &str) -> Json {
	let language = match &question.kind {
		QuestionKind::Code(spec) => spec.language.as_ref(),
		_ => "c",
	};
	let mut out = json!({
		"kind": "code",
		"tool": "write_code",
		"questionText": question.question.as_ref(),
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
pub(crate) fn build_written_answer(question: &PendingQuestion, text: &str, dont_know: bool) -> Json {
	let (kind_name, tool, committed) = match &question.kind {
		QuestionKind::Written(spec) => (spec.kind_name, spec.tool, spec.correct_answer.as_deref()),
		QuestionKind::MultiChoice(_) | QuestionKind::Code(_) => ("ask", "ask_user_question", None),
	};
	let mut out = json!({
		"kind": kind_name,
		"tool": tool,
		"questionText": question.question.as_ref(),
		"dontKnow": dont_know && kind_name != "ask",
		"answers": [],
		"answeredAt": time::iso(clock::now_ms()),
	});
	if let Some(obj) = out.as_obj_mut() {
		if kind_name == "ask" {
			let body = if dont_know { DONT_KNOW } else { text.trim() };
			if !body.is_empty() {
				obj.insert("text", body);
			}
		} else {
			if !dont_know && !text.trim().is_empty() {
				obj.insert("text", text.trim());
			}
			if let Some(committed) = committed {
				obj.insert("committed", committed);
			}
		}
	}
	out
}

fn canonical_tool(tool: &str) -> &'static str {
	match tool {
		"quiz" => "quiz",
		"probe" => "probe",
		"ask_user_question" => "ask_user_question",
		"explain" => "explain",
		"recall" => "recall",
		"write_code" => "write_code",
		_ => "ask_user_question",
	}
}

fn normalized_quiz_type(raw: Option<&str>) -> Option<String> {
	let clean = raw?.trim().trim_matches(|c| matches!(c, '"' | '\'' | '`')).trim();
	match clean {
		"predict" | "check" => Some(clean.to_owned()),
		_ => None,
	}
}

/// Parses choice options and optional descriptions, optionally applies deterministic Fisher-Yates
/// shuffling seeded by `shuffle_seed`, and resolves the 0-based right indices after shuffling.
pub(crate) fn choice_options_descriptions_and_right(args: &Json, shuffle_seed: Option<&str>) -> (Vec<ChoiceOption>, Vec<Option<SharedString>>, Vec<usize>) {
	let options = parse_options_if_string(args.get("options")).and_then(|v| v.as_arr().cloned()).unwrap_or_default();
	let mut entries: Vec<(ChoiceOption, Option<SharedString>)> = options
		.iter()
		.filter_map(|opt| {
			let label = opt["label"].trimmed()?;
			let value = opt["value"].trimmed().unwrap_or(label);
			let desc = opt["description"].trimmed_shared();
			Some((ChoiceOption { label: SharedString::from(label.to_owned()), value: SharedString::from(value.to_owned()) }, desc))
		})
		.collect();

	if let Some(seed) = shuffle_seed
		&& entries.len() > 1
	{
		let mut rng = Mulberry32::from_seed(seed);
		for i in (1..entries.len()).rev() {
			let j = (rng.next_f64() * (i + 1) as f64) as usize;
			entries.swap(i, j.min(i));
		}
	}

	let choices: Vec<ChoiceOption> = entries.iter().map(|(c, _)| c.clone()).collect();
	let descriptions: Vec<Option<SharedString>> = entries.into_iter().map(|(_, d)| d).collect();
	let keys: Vec<String> = choices.iter().map(|c| c.value.to_string()).collect();
	let coerced = coerce_correct_answer(&args["correctAnswer"], &keys);
	let right = choices
		.iter()
		.enumerate()
		.filter(|(_, opt)| coerced.iter().any(|want| want == opt.value.as_ref() || want == opt.label.as_ref()))
		.map(|(i, _)| i)
		.collect();
	(choices, descriptions, right)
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
	fn every_question_tool_maps_to_its_expected_kind_and_tag() {
		let quiz = build_pending_question(
			"call_q1",
			None,
			"quiz",
			&json!({
				"type": "predict",
				"question": "Which are prime?",
				"multiSelect": true,
				"options": [
					{ "label": "2", "value": "2" },
					{ "label": "3", "value": "3" },
					{ "label": "4", "value": "4" }
				],
				"correctAnswer": ["2", "3"],
				"explanation": "2 and 3 have only two divisors."
			}),
		);
		assert!(quiz.is_choice());
		assert!(quiz.is_multi());
		assert_eq!(quiz.tag(), Some("Prediction"));
		assert_eq!(quiz.right_indices().len(), 2);

		let probe = build_pending_question(
			"call_p1",
			None,
			"probe",
			&json!({
				"question": "Warm-up?",
				"options": [{ "label": "A", "value": "a" }, { "label": "B", "value": "b" }],
				"correctAnswer": "a"
			}),
		);
		assert_eq!(probe.tag(), Some("Warm-up"));
		assert!(probe.show_confidence());

		let ask_opts = build_pending_question(
			"call_a1",
			None,
			"ask_user_question",
			&json!({
				"question": "Which pace?",
				"options": [
					{ "label": "Fast", "value": "fast", "description": "Skip basics" },
					{ "label": "Steady", "value": "steady", "description": "Step by step" }
				]
			}),
		);
		assert!(ask_opts.is_choice());
		assert!(ask_opts.allow_other());
		assert!(!ask_opts.show_confidence());
		assert_eq!(ask_opts.option_description(0).map(AsRef::as_ref), Some("Skip basics"));

		let ask_text = build_pending_question("call_a2", None, "ask_user_question", &json!({ "question": "What topic?" }));
		assert!(!ask_text.is_choice());

		let recall = build_pending_question(
			"call_r1",
			None,
			"recall",
			&json!({ "question": "State Bayes' rule.", "correctAnswer": "P(A|B)=P(B|A)P(A)/P(B)" }),
		);
		assert!(!recall.is_choice());
		assert_eq!(recall.tag(), Some("Recall"));
		assert_eq!(recall.typed_right().map(AsRef::as_ref), Some("P(A|B)=P(B|A)P(A)/P(B)"));

		let code = build_pending_question(
			"call_c1",
			None,
			"write_code",
			&json!({ "question": "Write fib.", "language": "C++", "starter": "int fib(int n) {\n}\n" }),
		);
		assert!(code.is_choice());
		assert!(code.is_code());
		assert_eq!(code.tag(), Some("Code"));
		assert_eq!(code.code_spec().map(|s| s.language.as_ref()), Some("cpp"));
	}

	#[test]
	fn multi_select_grading_requires_exact_set_and_code_answer_keeps_indentation() {
		let quiz = build_pending_question(
			"call_ms",
			None,
			"quiz",
			&json!({
				"question": "Pick primes",
				"multiSelect": true,
				"options": [{ "label": "2", "value": "2" }, { "label": "3", "value": "3" }, { "label": "4", "value": "4" }],
				"correctAnswer": ["2", "3"]
			}),
		);
		let right = quiz.right_indices().to_vec();
		let (ok_json, ok_verdict) = build_choice_answer(&quiz, &right, false, Some(4), "checked divisors", None);
		assert_eq!(ok_verdict, Some(Verdict::Right));
		assert_eq!(ok_json["correct"], json!(true));
		assert_eq!(ok_json["confidence"], json!(80.0));
		assert_eq!(ok_json["thinking"], json!("checked divisors"));

		let (partial_json, partial_verdict) = build_choice_answer(&quiz, &[right[0]], false, Some(3), "", None);
		assert_eq!(partial_verdict, Some(Verdict::Wrong));
		assert_eq!(partial_json["correct"], json!(false));

		let (dk_json, dk_verdict) = build_choice_answer(&quiz, &[], true, Some(5), "unsure", None);
		assert_eq!(dk_verdict, Some(Verdict::DidntKnow));
		assert_eq!(dk_json["dontKnow"], json!(true));
		assert!(dk_json.get("confidence").is_none(), "I don't know carries no confidence");

		let code = build_pending_question("call_c", None, "write_code", &json!({ "question": "Sum", "language": "python" }));
		let payload = build_code_answer(&code, "    return a + b   \n", false, "simple add");
		assert_eq!(payload["kind"], json!("code"));
		assert_eq!(payload["language"], json!("python"));
		assert_eq!(payload["code"], json!("    return a + b"));
		assert_eq!(payload["thinking"], json!("simple add"));
		let dk_code = build_code_answer(&code, "ignored", true, "");
		assert!(dk_code.get("code").is_none());
		assert_eq!(dk_code["dontKnow"], json!(true));
	}

	#[test]
	fn deterministic_shuffle_is_stable_for_the_same_tool_call_id() {
		let args = json!({
			"question": "Pick one",
			"options": [
				{ "label": "Alpha", "value": "a" },
				{ "label": "Beta", "value": "b" },
				{ "label": "Gamma", "value": "c" },
				{ "label": "Delta", "value": "d" }
			],
			"correctAnswer": "c"
		});
		let first = build_pending_question("call_stable_42", None, "quiz", &args);
		let second = build_pending_question("call_stable_42", None, "quiz", &args);
		assert_eq!(first.choices(), second.choices());
		assert_eq!(first.right_indices(), second.right_indices());
		let right_idx = first.right_indices()[0];
		assert_eq!(first.choices()[right_idx].value.as_ref(), "c");
	}

	#[test]
	fn is_ignorable_check_matches_only_plain_chat_quiz_and_ask_user_question() {
		let quiz = build_pending_question(
			"q1",
			None,
			"quiz",
			&json!({ "question": "Pick", "options": [{ "label": "A" }, { "label": "B" }], "correctAnswer": "A" }),
		);
		let ask_choice = build_pending_question(
			"q2",
			None,
			"ask_user_question",
			&json!({ "question": "Focus?", "options": [{ "label": "Exam" }, { "label": "HW" }] }),
		);
		let ask_text = build_pending_question("q3", None, "ask_user_question", &json!({ "question": "What topic?" }));
		let explain = build_pending_question("q4", None, "explain", &json!({ "question": "Why?" }));
		let probe = build_pending_question(
			"q5",
			None,
			"probe",
			&json!({ "question": "Warm-up", "options": [{ "label": "A" }, { "label": "B" }], "correctAnswer": "A" }),
		);
		let code = build_pending_question("q6", None, "write_code", &json!({ "question": "Sum", "language": "python" }));
		let opener = build_pending_question(
			"q7",
			Some("td_1"),
			"quiz",
			&json!({ "question": "Opener", "options": [{ "label": "A" }, { "label": "B" }], "correctAnswer": "A" }),
		);
		let review = review_pending_question(&json!({
			"of": { "chatId": "c1", "toolCallId": "q_old" },
			"topic": "Bayes",
			"quiz": { "question": "Review", "options": [{ "label": "A" }, { "label": "B" }], "correctAnswer": "A" }
		}))
		.unwrap();

		assert!(quiz.is_ignorable_check());
		assert!(ask_choice.is_ignorable_check());
		assert!(ask_text.is_ignorable_check());
		assert!(!explain.is_ignorable_check());
		assert!(!probe.is_ignorable_check());
		assert!(!code.is_ignorable_check());
		assert!(!opener.is_ignorable_check());
		assert!(!review.is_ignorable_check());
	}
}
