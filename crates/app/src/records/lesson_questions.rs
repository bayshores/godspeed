//! UI adapters over `gs_core::session::question_core` for every lesson question tool: `quiz`,
//! `probe`, `ask_user_question`, `explain`, `recall`, `write_code`, next-topic openers, and
//! app-posed questions from earlier.

use gpui_kit::SharedString;
use gs_core::session::question_core::{
	ChoiceAnswerSpec, ChoicePair, ChoiceSubmission, ChoiceVerdict, build_code_answer_payload,
	build_written_answer_payload, grade_choice_answer, normalize_quiz_type, resolve_choices,
};
use gs_core::messages::pending::is_graded_tool;
use gs_core::session::turn_cause::DONT_KNOW;
use gs_json::Json;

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

	let quiz_type = normalize_quiz_type(&args["type"]);
	let (choices, descriptions, right) = choice_options_descriptions_and_right(args, is_graded_tool(tool_static).then_some(tool_call_id));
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
				tag: question_tag(tool_static, quiz_type),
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
			tag: question_tag(tool_static, quiz_type),
			details,
		})),
	}
}

/// The id of a question from earlier on this page, from its `of` (`{chatId, toolCallId}`).
pub(crate) fn review_key(of: &Json) -> SharedString {
	SharedString::from(format!("review:{}:{}", of["chatId"].str_or_empty(), of["toolCallId"].str_or_empty()))
}

/// Converts a payload from `gs_services::turns::review::next_review` (`{of, nodeId, topic, quiz}`)
/// into an app-posed `PendingQuestion` so it renders in Your turn and grades locally.
pub(crate) fn review_pending_question(raw: &Json) -> Option<PendingQuestion> {
	let of = raw.get("of")?.clone();
	of["chatId"].as_str()?;
	let call = of["toolCallId"].as_str()?;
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
		tool_call_id: review_key(&of),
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
			question_type: normalize_quiz_type(&quiz["type"]).map(SharedString::from),
			explanation: quiz["explanation"].trimmed_shared(),
			review_of: Some(of),
			review_topic: Some(SharedString::from(topic.to_owned())),
			review_raw: Some(raw.clone()),
		})),
	})
}

fn verdict_from_core(verdict: ChoiceVerdict) -> Verdict {
	match verdict {
		ChoiceVerdict::Right => Verdict::Right,
		ChoiceVerdict::Wrong => Verdict::Wrong,
		ChoiceVerdict::DidntKnow => Verdict::DidntKnow,
	}
}

/// Builds a graded choice (`quiz`, `probe`, opener, review) or ungraded option-list
/// (`ask_user_question`) answer payload and its local verdict. A prediction has no verdict: the
/// payload says whether it was right, for the teacher only.
pub(crate) fn build_choice_answer(
	question: &PendingQuestion,
	picked: &[usize],
	dont_know: bool,
	sure: Option<usize>,
	thinking: &str,
	other: Option<&str>,
) -> (Json, Option<Verdict>) {
	let choices: Vec<ChoicePair<'_>> = question
		.choices()
		.iter()
		.map(|opt| ChoicePair { label: opt.label.as_ref(), value: opt.value.as_ref() })
		.collect();
	let (tool, allow_other, question_type, explanation) = match &question.kind {
		QuestionKind::MultiChoice(spec) => (spec.tool, spec.allow_other, spec.question_type.as_deref(), spec.explanation.as_deref()),
		_ => ("quiz", false, None, None),
	};
	let spec = ChoiceAnswerSpec {
		question: question.question.as_ref(),
		tool,
		choices: &choices,
		right: question.right_indices(),
		allow_other,
		question_type,
		explanation,
	};
	let submission = ChoiceSubmission { picked, dont_know, confidence_level: sure, thinking, other };
	let (payload, verdict) = grade_choice_answer(&spec, &submission);
	(payload, verdict.filter(|_| question_type != Some("predict")).map(verdict_from_core))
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
	build_code_answer_payload(question.question.as_ref(), language, code, dont_know, thinking)
}

/// Builds the answer payload for a free-text written question (`explain`, `recall`, or text-mode
/// `ask_user_question`).
pub(crate) fn build_written_answer(question: &PendingQuestion, text: &str, dont_know: bool) -> Json {
	let (kind_name, tool, committed) = match &question.kind {
		QuestionKind::Written(spec) => (spec.kind_name, spec.tool, spec.correct_answer.as_deref()),
		QuestionKind::MultiChoice(_) | QuestionKind::Code(_) => ("ask", "ask_user_question", None),
	};
	build_written_answer_payload(question.question.as_ref(), kind_name, tool, committed, text, dont_know)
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

/// Parses choice options and optional descriptions, optionally applies deterministic Fisher-Yates
/// shuffling seeded by `shuffle_seed`, and resolves the 0-based right indices after shuffling.
pub(crate) fn choice_options_descriptions_and_right(args: &Json, shuffle_seed: Option<&str>) -> (Vec<ChoiceOption>, Vec<Option<SharedString>>, Vec<usize>) {
	let resolved = resolve_choices(args, shuffle_seed);
	let mut choices = Vec::with_capacity(resolved.choices.len());
	let mut descriptions = Vec::with_capacity(resolved.choices.len());
	for choice in resolved.choices {
		choices.push(ChoiceOption { label: SharedString::from(choice.label), value: SharedString::from(choice.value) });
		descriptions.push(choice.description.map(SharedString::from));
	}
	(choices, descriptions, resolved.right)
}

#[cfg(test)]
mod tests {
	use gs_core::messages::app_notes::app_note_for;
	use gs_core::messages::input_events::{About, ChatInput};
	use gs_core::session::question_core::choice_letter;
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
	fn a_prediction_has_no_verdict_and_the_teacher_is_still_told_whether_it_was_right() {
		let quiz = build_pending_question("call_p", None, "quiz", &json!({ "type": "predict", "question": "Which is prime?", "options": [{ "label": "9" }, { "label": "11" }], "correctAnswer": "11" }));
		let right = quiz.right_indices()[0];
		for (picked, correct) in [(right, true), (1 - right, false)] {
			let (payload, verdict) = build_choice_answer(&quiz, &[picked], false, None, "", None);
			assert_eq!((verdict, &payload["correct"], &payload["questionType"]), (None, &json!(correct), &json!("predict")));
		}
		let (payload, verdict) = build_dont_know_answer(&quiz);
		assert_eq!((verdict, &payload["dontKnow"]), (None, &json!(true)));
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

	/// The note reads the order on its own, so it is held to the order the window draws.
	#[test]
	fn the_letters_the_teacher_is_told_are_the_ones_the_window_shows() {
		let quiz = json!({ "type": "predict", "nodeId": "n", "question": "How likely?", "options": [{ "label": "60%" }, { "label": "25%" }, { "label": "10%" }, { "label": "9%" }], "correctAnswer": "9%" });
		let shown = |question: &PendingQuestion| question.choices().iter().enumerate().map(|(at, choice)| format!("{}. {}", choice_letter(at), choice.label)).collect::<Vec<_>>();
		let told = |messages: Json, about: Option<About>, asked: Option<&Json>| {
			let text = ChatInput::Text { text: "B".to_owned(), attachments: None, about };
			app_note_for(&json!({ "messages": messages }), &text, asked, None).expect("a note")["content"].str_or_empty().to_owned()
		};

		let waiting = json!([{ "role": "assistant", "content": [{ "type": "toolCall", "id": "q7", "name": "quiz", "arguments": quiz.clone() }] }]);
		assert!(told(waiting, None, None).ends_with(&shown(&build_pending_question("q7", None, "quiz", &quiz)).join("\n")), "a waiting quiz");

		let opener = json!([
			{ "role": "assistant", "content": [{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "solved" } }], "timestamp": 1 },
			{ "role": "toolResult", "toolCallId": "c1", "toolName": "conclude", "details": { "stop": { "kind": "topic", "nodeId": "m", "activeMinutes": 1, "at": "2026-11-11T21:00:00.000Z" } }, "isError": false, "timestamp": 1 },
			{ "role": "assistant", "content": [{ "type": "toolCall", "id": "t7", "name": "topic_done", "arguments": { "nodeId": "m", "opener": { "lead": "Now.", "quiz": quiz.clone() } } }], "timestamp": 2 },
			{ "role": "toolResult", "toolCallId": "t7", "toolName": "topic_done", "details": { "part": "topic_done", "v": 1, "lead": "Now." }, "isError": false, "timestamp": 2 },
		]);
		assert!(told(opener, Some(About::Opener("t7".to_owned())), None).ends_with(&shown(&build_pending_question("t7", Some("t7"), "quiz", &quiz)).join("\n")), "the next topic's opener");

		let item = json!({ "of": { "chatId": "c0", "toolCallId": "r7" }, "topic": "Bayes", "quiz": quiz });
		let about = About::Review { of: item["of"].clone(), picked: Vec::new() };
		assert!(told(json!([]), Some(about), Some(&item)).contains(&shown(&review_pending_question(&item).expect("a review")).join("; ")), "a question from earlier");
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
}
