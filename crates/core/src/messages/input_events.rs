//! The events a chat turn takes and the record
//! appends each one makes. A send tells the server what happened, never what the client's list
//! looks like, and a refused event appends nothing.

use std::fmt;

use gs_base::{clock, time};
use gs_json::{Json, json};

use super::attachments::ChatAttachment;
use super::native_messages::{
	concluded_by_dismissal_pair, dangling_question_of, active_problem_of, new_answer_result, new_idea_message, new_next_message, new_problem_dismissed_marker,
	must_answer_first, new_open_problem_message, new_side_question, new_user_message, open_question_calls, pending_problem_dismissal_of,
};
use super::app_notes::opener_answer_text;
use super::lesson_markers::new_opener_answer_marker;
use super::pending::tool_question_kind;
use crate::contracts::chat::ChatKind;
use crate::contracts::ideas::{IdeaOn, IdeaPick};
use crate::spaces::problem_list::lesson_list_owner;
use crate::study::topic_end::shown_openers;

/// A malformed input event: the honest 400.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatInputError(pub String);

impl fmt::Display for ChatInputError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str(&self.0)
	}
}

impl std::error::Error for ChatInputError {}

fn refuse<T>(message: impl Into<String>) -> Result<T, ChatInputError> {
	Err(ChatInputError(message.into()))
}

/// What Ask Teacher asks about. Either question stays open.
#[derive(Clone, Debug, PartialEq)]
pub enum About {
	/// A shown opener, by its topic_done call id.
	Opener(String),
	/// The open question from earlier, by the call it came from (`{chatId, toolCallId}`), with the
	/// labels of the options the learner has picked so far.
	Review { of: Json, picked: Vec<String> },
}

/// One client input event (the POST body's `input`).
#[derive(Clone, Debug, PartialEq)]
pub enum ChatInput {
	/// A learner-authored message; `about` when Ask Teacher sent it.
	Text { text: String, attachments: Option<Vec<ChatAttachment>>, about: Option<About> },
	/// The pending question's graded result.
	Answer { tool_call_id: String, answer: Json },
	/// Run the next turn on the current record.
	Continue,
	/// A side question asked while a question waits. With a problem open, a message is plain text.
	Side { text: String, attachments: Option<Vec<ChatAttachment>> },
	/// The learner's go-ahead between problems.
	Next,
	/// The learner picked a homework problem to open, done or not.
	Open { number: String },
	/// The learner's answer to the next topic's opener, which has no tool call of its own; none is
	/// Skip question.
	OpenerAnswer { topic_done_call_id: String, answer: Option<Json> },
	/// A pick from Ideas: what to do and on what, which the teacher reads and the learner's side of the
	/// chat never shows.
	Idea { pick: IdeaPick, on: IdeaOn },
}

impl ChatInput {
	/// Whether the input skips even a waiting question the learner must answer first: another
	/// problem opened, or a pick that asks a question itself, since the teacher asks one at a time.
	pub fn skips_any_question(&self) -> bool {
		match self {
			ChatInput::Open { .. } => true,
			ChatInput::Idea { pick, .. } => pick.asks_question(),
			_ => false,
		}
	}
}

/// Every input a turn accepts: a client event, or the wake pipeline's queued steers.
#[derive(Clone, Debug, PartialEq)]
pub enum TurnInput {
	Chat(ChatInput),
	Steers(Vec<Json>),
}

/// The problem discard. It never composes a turn: the silent route appends and persists and
/// wakes nothing; the conclude pair rides the learner's next input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DismissInput {
	pub problem_call_id: String,
}

/// The native append a problem discard makes: the problem must be the active one.
pub fn dismiss_appends(record: &Json, input: &DismissInput) -> Result<Vec<Json>, ChatInputError> {
	match active_problem_of(record["messages"].items()) {
		Some(active) if active.tool_call_id == input.problem_call_id => Ok(vec![new_problem_dismissed_marker(&input.problem_call_id)]),
		_ => refuse("dismiss-problem input targets no active problem"),
	}
}

/// The native appends an input event makes to the record. `attachments` are the input's files as
/// the server stored them (pictures resized, PDFs saved); they join the learner's message.
///
/// A question's answer must target a waiting question call, and anything else is refused instead
/// of silently interrupting a question or answering one twice.
pub fn input_appends(record: &Json, input: &ChatInput, attachments: &[Json]) -> Result<Vec<Json>, ChatInputError> {
	let messages = record["messages"].items();
	match input {
		ChatInput::Text { text, about, .. } => {
			if let Some(About::Opener(opener)) = about {
				open_opener(messages, opener)?;
			}
			if dangling_question_of(messages).is_some() && (matches!(about, Some(About::Review { .. })) || must_answer_first(record)) {
				return Ok(vec![new_side_question(text, attachments)]);
			}
			Ok(past_waiting_question(messages, new_user_message(text, attachments)))
		}
		// As a typed line: it passes a check the learner may ignore, and goes as a side question
		// around one the learner must answer, unless it skips any question.
		ChatInput::Idea { pick, on } => {
			if must_answer_first(record) && !input.skips_any_question() {
				return Ok(vec![new_idea_message(*pick, on, true)]);
			}
			Ok(past_waiting_question(messages, new_idea_message(*pick, on, false)))
		}
		ChatInput::Answer { tool_call_id, answer } => {
			let Some(pending) = dangling_question_of(messages).filter(|p| p.tool_call_id == *tool_call_id) else { return refuse("answer input targets no pending question call") };
			Ok(vec![new_answer_result(tool_call_id, &pending.tool, answer, Some(&pending.input))])
		}
		ChatInput::Continue => Ok(dismissal_conclusion(messages)),
		ChatInput::Side { text, .. } => {
			if dangling_question_of(messages).is_none() {
				return refuse("side input requires a waiting question");
			}
			Ok(vec![new_side_question(text, attachments)])
		}
		ChatInput::Next => {
			if !matches!(ChatKind::of(record), ChatKind::Practice | ChatKind::Chat | ChatKind::Homework) {
				return refuse("next input is a practice, study or homework session affordance");
			}
			if active_problem_of(messages).is_some() {
				return refuse("next input requires no active problem");
			}
			Ok(with_dismissal_conclusion(messages, new_next_message()))
		}
		ChatInput::Open { number } => {
			if lesson_list_owner(record).is_none() {
				return refuse("open input is for a lesson with a problem list");
			}
			if active_problem_of(messages).is_some_and(|open| open.input["number"].as_str() == Some(number.as_str())) {
				return refuse("that problem is already open");
			}
			// It skips any question (`skips_any_question`): the learner never has to answer one
			// before moving to another problem.
			Ok(past_waiting_question(messages, new_open_problem_message(number)))
		}
		ChatInput::OpenerAnswer { topic_done_call_id, answer } => {
			open_opener(messages, topic_done_call_id)?;
			let stamped = match answer {
				None => Json::Null,
				Some(answer) => match stamped_quiz_answer(answer) {
					Some(stamped) => stamped,
					None => return refuse("an opener answer is a quiz answer with a pick, or I don't know"),
				},
			};
			let content = opener_answer_text(record, topic_done_call_id, &stamped);
			Ok(with_dismissal_conclusion(messages, new_opener_answer_marker(content, json!({ "topicDoneCallId": topic_done_call_id, "answer": stamped }))))
		}
	}
}

/// The dismissed answer payload shared by skipping a waiting question, ending a plan, and typing
/// past an ignorable check.
pub fn dismissed_answer_payload(kind_name: &str, question: &str) -> Json {
	json!({
		"kind": kind_name,
		"questionText": question,
		"dismissed": true,
		"dontKnow": false,
		"answers": [],
	})
}

/// The result that sets aside a waiting question the learner went past, from the call that asks it.
fn dismissed(call: &Json) -> Json {
	let (tool, input) = (call["name"].str_or_empty(), &call["arguments"]);
	let answer = dismissed_answer_payload(tool_question_kind(tool), input["question"].str_or_empty());
	new_answer_result(call["id"].str_or_empty(), tool, &answer, Some(input))
}

/// A quiz answer with a pick or I don't know, stamped with the server's clock like every record
/// time; none for anything else.
pub fn stamped_quiz_answer(answer: &Json) -> Option<Json> {
	let picked = answer["dontKnow"].truthy() || answer["answers"].as_arr().is_some_and(|a| !a.is_empty());
	if answer["kind"].as_str() != Some("quiz") || !picked {
		return None;
	}
	let mut stamped = answer.clone();
	stamped.as_obj_mut()?.insert("answeredAt", time::iso(clock::now_ms()));
	Some(stamped)
}

/// The 400s of an input about an opener: it must be on screen (its topic_done stored it) and not
/// answered yet.
fn open_opener(messages: &[Json], topic_done_call_id: &str) -> Result<(), ChatInputError> {
	let openers = shown_openers(messages);
	let Some(opener) = openers.get(topic_done_call_id) else { return refuse("no opener is shown for that topic_done (none was stored)") };
	if opener.get("answer").is_some() {
		return refuse("that opener was already answered");
	}
	Ok(())
}

/// A problem dismissal waiting for the learner's next input: the synthetic conclude call and its
/// ack ride ahead of that input, so the teacher reads the dismissal in its own vocabulary and the
/// problem slot frees. Empty when none waits.
fn dismissal_conclusion(messages: &[Json]) -> Vec<Json> {
	// An empty id is falsy in the TypeScript check, so it concludes nothing.
	pending_problem_dismissal_of(messages).filter(|id| !id.is_empty()).map(|problem_call_id| concluded_by_dismissal_pair(&problem_call_id).to_vec()).unwrap_or_default()
}

fn with_dismissal_conclusion(messages: &[Json], message: Json) -> Vec<Json> {
	let mut appends = dismissal_conclusion(messages);
	appends.push(message);
	appends
}

/// The learner's `message` with each waiting question set aside as skipped ahead of it, so the
/// teacher reads that the learner went past the questions and then what they did instead.
fn past_waiting_question(messages: &[Json], message: Json) -> Vec<Json> {
	let waiting = open_question_calls(messages).map(|(_, calls)| calls).unwrap_or_default();
	let mut appends: Vec<Json> = waiting.into_iter().map(dismissed).collect();
	appends.extend(with_dismissal_conclusion(messages, message));
	appends
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::contracts::chat::open_problem_text;
	use crate::contracts::ideas::idea_text;
	use crate::messages::native_messages::{IDEA, is_side_turn};

	fn error_of<T: fmt::Debug>(result: Result<T, ChatInputError>) -> String {
		result.unwrap_err().0
	}

	fn quiz_record() -> Json {
		json!({ "kind": "practice", "messages": [{ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": {} }] }] })
	}

	#[test]
	fn an_answer_must_target_the_waiting_question() {
		let record = quiz_record();
		let answer = ChatInput::Answer { tool_call_id: "q1".into(), answer: json!({ "kind": "quiz", "correct": true }) };
		let appends = input_appends(&record, &answer, &[]).unwrap();
		assert_eq!(appends.len(), 1);
		assert_eq!(appends[0]["toolName"], json!("quiz"));
		let wrong = ChatInput::Answer { tool_call_id: "q2".into(), answer: json!({}) };
		assert_eq!(error_of(input_appends(&record, &wrong, &[])), "answer input targets no pending question call");
		let skipped = ChatInput::Answer { tool_call_id: "q1".into(), answer: json!({ "kind": "quiz", "dismissed": true }) };
		assert_eq!(input_appends(&record, &skipped, &[]).unwrap()[0]["details"]["dismissed"], json!(true), "a skip is an answer carrying dismissed");
		assert_eq!(input_appends(&record, &ChatInput::Side { text: "q".into(), attachments: None }, &[]).unwrap()[0]["side"], json!(true));
		let ask = ChatInput::Text { text: "Why?".into(), attachments: None, about: Some(About::Review { of: json!({ "chatId": "c", "toolCallId": "t" }), picked: vec![] }) };
		assert_eq!(input_appends(&record, &ask, &[]).unwrap()[0]["side"], json!(true), "Ask Teacher on a question from earlier keeps the waiting one open");
	}

	#[test]
	fn a_side_question_never_passes_a_check_the_learner_may_ignore() {
		let mut record = quiz_record();
		record.as_obj_mut().unwrap().insert("kind", "study");
		assert!(!must_answer_first(&record));
		let side = ChatInput::Side { text: "Give me a hint".into(), attachments: None };
		let appends = input_appends(&record, &side, &[]).unwrap();
		assert_eq!((appends.len(), appends[0]["side"].as_bool()), (1, Some(true)), "a hint skipped the question it is about");
		let messages = [record["messages"].items(), &appends[..]].concat();
		assert_eq!(dangling_question_of(&messages).map(|open| open.tool_call_id), Some("q1".to_owned()), "the question still waits");
	}

	#[test]
	fn a_dismissed_problem_concludes_ahead_of_the_next_input() {
		let record = json!({
			"kind": "practice",
			"messages": [
				{ "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": {} }] },
				{ "role": "toolResult", "toolCallId": "p1", "isError": false },
			],
		});
		let work = ChatInput::Text { text: "work".into(), attachments: None, about: None };
		assert_eq!(input_appends(&record, &work, &[]).unwrap().len(), 1);
		let side = ChatInput::Side { text: "q".into(), attachments: None };
		assert_eq!(error_of(input_appends(&record, &side, &[])), "side input requires a waiting question");
		assert_eq!(error_of(input_appends(&record, &ChatInput::Next, &[])), "next input requires no active problem");
		let dismiss = DismissInput { problem_call_id: "p1".into() };
		let marker = dismiss_appends(&record, &dismiss).unwrap();
		let mut dismissed = record.clone();
		dismissed.get_mut("messages").and_then(Json::as_arr_mut).unwrap().extend(marker);
		let appends = input_appends(&dismissed, &ChatInput::Next, &[]).unwrap();
		assert_eq!(appends.len(), 3);
		assert_eq!(appends[1]["toolCallId"], json!("call_conc_p1"));
		assert_eq!(appends[2]["customType"], json!("practice-next"));
		assert_eq!(input_appends(&dismissed, &ChatInput::Continue, &[]).unwrap().len(), 2);
		let unnamed = json!({ "messages": [{ "role": "custom", "customType": "problem-dismissed", "details": { "problemCallId": "" } }] });
		assert!(input_appends(&unnamed, &ChatInput::Continue, &[]).unwrap().is_empty());
		let teach = json!({ "kind": "teach", "messages": [] });
		assert_eq!(error_of(input_appends(&teach, &ChatInput::Next, &[])), "next input is a practice, study or homework session affordance");
		assert_eq!(error_of(input_appends(&teach, &ChatInput::Side { text: "q".into(), attachments: None }, &[])), "side input requires a waiting question");
	}

	#[test]
	fn an_idea_is_a_marker_the_teacher_reads_that_passes_a_check_the_learner_may_ignore_and_goes_around_one_they_must_answer_unless_it_asks() {
		let on = IdeaOn::Problem { number: Some("3".into()), warm_up: false };
		let idea = ChatInput::Idea { pick: IdeaPick::QuizMe, on: on.clone() };
		let appends = input_appends(&json!({ "kind": "study", "messages": [] }), &idea, &[]).unwrap();
		assert_eq!((appends.len(), appends[0]["role"].as_str(), appends[0]["customType"].as_str()), (1, Some("custom"), Some(IDEA)));
		assert_eq!(appends[0]["content"].as_str(), Some(idea_text(IdeaPick::QuizMe, &on).as_str()));
		let quiz = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": {} }] });
		let passed = input_appends(&json!({ "kind": "study", "messages": [quiz.clone()] }), &idea, &[]).unwrap();
		assert_eq!((passed.len(), passed[0]["details"]["dismissed"].as_bool(), passed[1]["customType"].as_str()), (2, Some(true), Some(IDEA)));
		let practice = json!({ "kind": "practice", "messages": [quiz.clone()] });
		let around = input_appends(&practice, &ChatInput::Idea { pick: IdeaPick::TeachMe, on: on.clone() }, &[]).unwrap();
		assert_eq!((around.len(), around[0]["customType"].as_str(), around[0]["side"].as_bool()), (1, Some(IDEA), Some(true)));
		assert!(is_side_turn(&[quiz.clone(), around[0].clone()]), "the question stays open around the pick, as around a typed side question");
		let asks = input_appends(&practice, &idea, &[]).unwrap();
		assert_eq!((asks.len(), asks[0]["toolCallId"].as_str(), asks[0]["details"]["dismissed"].as_bool()), (2, Some("q1"), Some(true)), "a pick that asks skips the question the learner must answer");
		assert_eq!((asks[1]["customType"].as_str(), asks[1].get("side")), (Some(IDEA), None), "and goes as the learner's next step, not beside it");
		assert!(!is_side_turn(&[quiz, asks[0].clone(), asks[1].clone()]), "its turn may ask");
	}

	#[test]
	fn open_picks_a_listed_problem_unless_it_is_already_open() {
		let pose = |number: &str| json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "number": number } }] });
		let posed = json!({ "role": "toolResult", "toolCallId": "p1", "isError": false });
		// A homework lesson's list is its deadline's.
		let lesson = |kind: &str, messages: &[Json]| json!({ "kind": kind, "deadlineId": if kind == "homework" { "ddl_1" } else { "" }, "messages": messages });
		let pick = |number: &str| ChatInput::Open { number: number.into() };
		let appends = input_appends(&lesson("homework", &[]), &pick("2b"), &[]).unwrap();
		assert_eq!((appends.len(), appends[0]["customType"].as_str(), appends[0]["details"].clone()), (1, Some("practice-next"), json!({ "number": "2b" })));
		assert_eq!(appends[0]["content"].as_str(), Some(open_problem_text("2b").as_str()));
		assert_eq!(input_appends(&lesson("homework", &[pose("1"), posed.clone()]), &pick("2b"), &[]).unwrap().len(), 1, "another one open: the teacher closes it");
		assert_eq!(error_of(input_appends(&lesson("homework", &[pose("2b"), posed.clone()]), &pick("2b"), &[])), "that problem is already open");
		assert_eq!(error_of(input_appends(&lesson("study", &[]), &pick("1"), &[])), "open input is for a lesson with a problem list");
		assert_eq!(input_appends(&json!({ "kind": "study", "fileIds": ["f_test"], "messages": [] }), &pick("1"), &[]).unwrap().len(), 1, "a lesson on files has one");
		assert_eq!(error_of(input_appends(&json!({ "kind": "homework", "messages": [] }), &pick("1"), &[])), "open input is for a lesson with a problem list", "a homework with no deadline has none");
		// A question the learner must answer first: the pick skips it and the problem opens.
		let question = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "question": "?" } }] });
		let homework = lesson("homework", &[pose("1"), posed.clone(), question.clone()]);
		assert!(must_answer_first(&homework));
		let skipped = input_appends(&homework, &pick("2b"), &[]).unwrap();
		assert_eq!(skipped.len(), 2);
		assert_eq!(skipped[0]["details"], json!({ "kind": "quiz", "questionText": "?", "dismissed": true, "dontKnow": false, "answers": [] }));
		assert_eq!((skipped[0]["toolCallId"].as_str(), skipped[1]["customType"].as_str(), skipped[1]["details"].clone()), (Some("q1"), Some("practice-next"), json!({ "number": "2b" })));
		assert_eq!(error_of(input_appends(&lesson("homework", &[pose("2b"), posed.clone(), question]), &pick("2b"), &[])), "that problem is already open", "its own problem keeps the question");
	}

	#[test]
	fn a_step_past_two_waiting_questions_skips_both() {
		let ask = |id: &str| json!({ "type": "toolCall", "id": id, "name": "quiz", "arguments": { "question": id } });
		let asked = json!({ "role": "assistant", "content": [ask("q1"), ask("q2")] });
		let homework = json!({ "kind": "homework", "deadlineId": "ddl_1", "messages": [asked.clone()] });
		let chat = json!({ "kind": "study", "messages": [asked.clone()] });
		let idea = |pick| ChatInput::Idea { pick, on: IdeaOn::Chat("Sets".into()) };
		let typed = ChatInput::Text { text: "Go on".into(), attachments: None, about: None };
		for (record, input) in [(&homework, ChatInput::Open { number: "2".into() }), (&homework, idea(IdeaPick::QuizMe)), (&chat, idea(IdeaPick::TeachMe)), (&chat, typed)] {
			let appends = input_appends(record, &input, &[]).unwrap();
			let skipped: Vec<_> = appends.iter().map(|m| (m["toolCallId"].as_str(), m["details"]["questionText"].as_str(), m["details"]["dismissed"].truthy())).collect();
			assert_eq!(skipped, [(Some("q1"), Some("q1"), true), (Some("q2"), Some("q2"), true), (None, None, false)], "{input:?}");
			assert_eq!(dangling_question_of(&[vec![asked.clone()], appends].concat()), None, "{input:?}");
		}
	}

	/// Regularization ends on a conclude and topic_done stores the next topic's opener.
	fn stored() -> Vec<Json> {
		vec![
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": {} }], "timestamp": 0 }),
			json!({ "role": "toolResult", "toolCallId": "c1", "toolName": "conclude", "details": { "stop": { "kind": "topic", "nodeId": "reg", "activeMinutes": 30, "at": "2026-11-18T21:48:00.000Z" } }, "isError": false, "timestamp": 0 }),
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "t1", "name": "topic_done", "arguments": { "nodeId": "reg", "opener": { "lead": "Next.", "quiz": { "question": "?", "type": "predict", "nodeId": "cv" } } } }], "timestamp": 0 }),
			json!({ "role": "toolResult", "toolCallId": "t1", "toolName": "topic_done", "details": { "part": "topic_done", "v": 1 }, "isError": false, "timestamp": 0 }),
		]
	}

	fn study(messages: Vec<Json>) -> Json {
		json!({ "kind": "study", "messages": messages, "tree": { "nodes": [{ "id": "reg", "title": "Regularization" }, { "id": "cv", "title": "Cross-validation" }], "edges": [] } })
	}

	/// The learner is never locked in: under a question they must answer first, no input is refused
	/// for it. Each one answers it, skips it, goes beside it, or leaves it waiting. The match names
	/// every input, so a new one must say which.
	#[test]
	fn no_input_is_refused_because_a_question_waits() {
		#[derive(Debug, PartialEq)]
		enum Under {
			Answers,
			Skips,
			Beside,
			LeavesIt,
		}
		let quiz = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "question": "?" } }] });
		// A homework lesson with a problem list and a shown opener, so each input's own needs are met.
		let (messages, tree) = ([stored(), vec![quiz]].concat(), study(vec![])["tree"].clone());
		let record = json!({ "kind": "homework", "deadlineId": "ddl_1", "messages": messages, "tree": tree });
		assert!(must_answer_first(&record));
		let on = IdeaOn::Chat("Sets".into());
		let text = |about| ChatInput::Text { text: "Why?".into(), attachments: None, about };
		let mut inputs = vec![
			text(None),
			text(Some(About::Opener("t1".into()))),
			text(Some(About::Review { of: json!({ "chatId": "c", "toolCallId": "t" }), picked: vec![] })),
			ChatInput::Answer { tool_call_id: "q1".into(), answer: json!({ "kind": "quiz", "correct": true }) },
			ChatInput::Continue,
			ChatInput::Side { text: "Why?".into(), attachments: None },
			ChatInput::Next,
			ChatInput::Open { number: "2".into() },
			ChatInput::OpenerAnswer { topic_done_call_id: "t1".into(), answer: None },
		];
		inputs.extend(IdeaPick::ALL.into_iter().map(|pick| ChatInput::Idea { pick, on: on.clone() }));
		for input in inputs {
			let expected = match &input {
				ChatInput::Answer { .. } => Under::Answers,
				ChatInput::Open { .. } => Under::Skips,
				ChatInput::Idea { pick, .. } if pick.asks_question() => Under::Skips,
				ChatInput::Idea { .. } | ChatInput::Text { .. } | ChatInput::Side { .. } => Under::Beside,
				ChatInput::Continue | ChatInput::Next | ChatInput::OpenerAnswer { .. } => Under::LeavesIt,
			};
			let appends = input_appends(&record, &input, &[]).unwrap_or_else(|err| panic!("{input:?} was refused while a question waits: {err}"));
			let got = match appends.iter().find(|m| m["toolCallId"].as_str() == Some("q1")) {
				Some(result) if result["details"]["dismissed"].truthy() => Under::Skips,
				Some(_) => Under::Answers,
				None if appends.iter().any(|m| m["side"].truthy()) => Under::Beside,
				None => Under::LeavesIt,
			};
			assert_eq!(got, expected, "{input:?}");
		}
	}

	#[test]
	fn an_opener_answer_writes_its_marker_stamped_with_the_server_clock() {
		let answer = json!({ "kind": "quiz", "dontKnow": false, "answers": [{ "index": 2, "label": "Barely", "value": "Barely" }], "confidence": 80, "answeredAt": "2020-01-01T00:00:00.000Z" });
		let input = ChatInput::OpenerAnswer { topic_done_call_id: "t1".into(), answer: Some(answer) };
		let appends = input_appends(&study(stored()), &input, &[]).unwrap();
		assert_eq!(appends.len(), 1);
		assert_eq!((appends[0]["customType"].as_str(), appends[0]["content"].as_str()), (Some("opener-answer"), Some("[Opener] Cross-validation: he picked B, Barely, sure 4 of 5.")));
		assert_eq!(appends[0]["details"]["topicDoneCallId"], json!("t1"));
		let stamped = appends[0]["details"]["answer"]["answeredAt"].as_str().and_then(time::parse_date).unwrap();
		assert!((clock::now_ms() - stamped).abs() < 60_000, "stamped with the server's clock");
		let skipped = input_appends(&study(stored()), &ChatInput::OpenerAnswer { topic_done_call_id: "t1".into(), answer: None }, &[]).unwrap();
		assert_eq!(skipped[0]["details"], json!({ "topicDoneCallId": "t1", "answer": null }));
	}

	#[test]
	fn the_opener_400s() {
		let skip = ChatInput::OpenerAnswer { topic_done_call_id: "t1".into(), answer: None };
		// The topic ended, but no topic_done stored its opener.
		let no_opener = stored()[..2].to_vec();
		assert_eq!(error_of(input_appends(&study(no_opener.clone()), &skip, &[])), "no opener is shown for that topic_done (none was stored)");
		let mut answered = stored();
		answered.push(json!({ "role": "custom", "customType": "opener-answer", "content": "x", "details": { "topicDoneCallId": "t1", "answer": null }, "timestamp": 0 }));
		assert_eq!(error_of(input_appends(&study(answered), &skip, &[])), "that opener was already answered");
		for answer in [json!({ "kind": "quiz", "dontKnow": false, "answers": [] }), json!({ "kind": "ask", "dontKnow": true })] {
			let input = ChatInput::OpenerAnswer { topic_done_call_id: "t1".into(), answer: Some(answer) };
			assert_eq!(error_of(input_appends(&study(stored()), &input, &[])), "an opener answer is a quiz answer with a pick, or I don't know");
		}
		let ask = ChatInput::Text { text: "What is a fold?".into(), attachments: None, about: Some(About::Opener("t1".into())) };
		assert_eq!(error_of(input_appends(&study(no_opener), &ask, &[])), "no opener is shown for that topic_done (none was stored)");
		let appends = input_appends(&study(stored()), &ask, &[]).unwrap();
		assert_eq!(appends[0]["role"], json!("user"));
		let asked = [stored(), appends].concat();
		assert!(input_appends(&study(asked), &skip, &[]).is_ok(), "the opener stays open after Ask Teacher");
	}

	#[test]
	fn wrong_quiz_answer_append_includes_picked_and_expected_labels() {
		let record = json!({
			"kind": "study",
			"messages": [{
				"role": "assistant",
				"content": [{
					"type": "toolCall",
					"id": "q1",
					"name": "quiz",
					"arguments": {
						"type": "check",
						"question": "Base rate 1%, false positive 10%. Roughly $P(D \\mid +)$?",
						"options": [
							{ "label": "About 50%", "value": "a" },
							{ "label": "About 9%", "value": "b" },
						],
						"correctAnswer": "b",
					},
				}],
			}],
		});
		let answer = ChatInput::Answer {
			tool_call_id: "q1".into(),
			answer: json!({ "kind": "quiz", "correct": false, "answers": [{ "index": 0, "label": "About 50%", "value": "a" }] }),
		};
		let appends = input_appends(&record, &answer, &[]).unwrap();
		assert_eq!(appends.len(), 1);
		let note = appends[0]["content"][1]["text"].str_or_empty();
		assert!(note.contains(r#"Learner picked: "About 50%"."#), "{note}");
		assert!(note.contains(r#"Expected: "About 9%"."#), "{note}");
		assert!(note.contains("Required first sentence"), "{note}");
	}

	#[test]
	fn text_auto_skips_ignorable_chat_checks_and_routes_plan_questions_as_side() {
		let plain_text = |text: &str| ChatInput::Text { text: text.into(), attachments: None, about: None };
		let file = json!({ "type": "image", "data": "x", "mimeType": "image/png" });

		// Plain chat with a dangling quiz: typing auto-skips it without grading and sends the user message.
		let chat_quiz = json!({
			"kind": "study",
			"messages": [{
				"role": "assistant",
				"content": [{
					"type": "toolCall",
					"id": "q1",
					"name": "quiz",
					"arguments": {
						"question": "Which holds?",
						"options": [{ "label": "A", "value": "a" }, { "label": "B", "value": "b" }],
						"correctAnswer": "a",
					},
				}],
			}],
		});
		let appends = input_appends(&chat_quiz, &plain_text("Actually, let's talk about eigenvalues."), std::slice::from_ref(&file)).unwrap();
		assert_eq!(appends.len(), 2);
		assert_eq!(appends[0]["role"], json!("toolResult"));
		assert_eq!(appends[0]["toolCallId"], json!("q1"));
		assert_eq!(appends[0]["toolName"], json!("quiz"));
		assert_eq!(appends[0]["details"], json!({ "kind": "quiz", "questionText": "Which holds?", "dismissed": true, "dontKnow": false, "answers": [] }));
		assert_eq!(appends[0]["details"].get("correct"), None, "plain text never grades an answer");
		assert_eq!(appends[0]["content"].items().len(), 1, "attachments ride on the user message, not the skipped check");
		assert_eq!(appends[1]["role"], json!("user"));
		assert!(appends[1].get("side").is_none());
		assert_eq!(appends[1]["content"].items().len(), 2);

		// Plain chat with a dangling ask_user_question: dismissed kind is "ask".
		let chat_ask = json!({
			"kind": "study",
			"messages": [{
				"role": "assistant",
				"content": [{ "type": "toolCall", "id": "a1", "name": "ask_user_question", "arguments": { "question": "Which level?" } }],
			}],
		});
		let ask_appends = input_appends(&chat_ask, &plain_text("Just show the formula."), &[]).unwrap();
		assert_eq!(ask_appends.len(), 2);
		assert_eq!(ask_appends[0]["toolName"], json!("ask_user_question"));
		assert_eq!(ask_appends[0]["details"], json!({ "kind": "ask", "questionText": "Which level?", "dismissed": true, "dontKnow": false, "answers": [] }));
		assert_eq!(ask_appends[1]["content"], json!("Just show the formula."));

		// Ask Teacher about a review question still routes as a side question even when the dangling check is ignorable.
		let about_review = ChatInput::Text { text: "Why?".into(), attachments: None, about: Some(About::Review { of: json!({ "chatId": "c", "toolCallId": "t" }), picked: vec![] }) };
		let review_appends = input_appends(&chat_quiz, &about_review, &[]).unwrap();
		assert_eq!(review_appends.len(), 1);
		assert_eq!(review_appends[0]["side"], json!(true));

		// Running plan with a dangling quiz: plain text routes to a side question so the quiz stays open and ungraded.
		let planned_quiz = json!({
			"kind": "study",
			"tree": { "nodes": [{ "id": "n1", "title": "Sets" }], "edges": [] },
			"messages": chat_quiz["messages"].clone(),
		});
		let side_appends = input_appends(&planned_quiz, &plain_text("A"), &[]).unwrap();
		assert_eq!(side_appends.len(), 1);
		assert_eq!(side_appends[0]["role"], json!("user"));
		assert_eq!(side_appends[0]["side"], json!(true));
		assert_eq!(side_appends[0]["content"], json!("A"));

		// Non-chat kinds (teach, practice) and non-ignorable tools (explain) also route plain text as a side question.
		let teach_quiz = json!({ "kind": "teach", "messages": chat_quiz["messages"].clone() });
		let teach_appends = input_appends(&teach_quiz, &plain_text("A"), &[]).unwrap();
		assert_eq!((teach_appends.len(), teach_appends[0]["side"].as_bool()), (1, Some(true)));
		let chat_explain = json!({
			"kind": "study",
			"messages": [{ "role": "assistant", "content": [{ "type": "toolCall", "id": "e1", "name": "explain", "arguments": { "question": "Why?" } }] }],
		});
		let explain_appends = input_appends(&chat_explain, &plain_text("Because."), &[]).unwrap();
		assert_eq!((explain_appends.len(), explain_appends[0]["side"].as_bool()), (1, Some(true)));

		// After plan-ended, a later quiz in the same chat is ignorable again.
		let after_end = json!({
			"kind": "study",
			"tree": { "nodes": [{ "id": "n1", "title": "Sets" }], "edges": [] },
			"messages": [
				{ "role": "custom", "customType": "plan-ended", "content": "[Plan ended]" },
				chat_quiz["messages"][0].clone(),
			],
		});
		let after_end_appends = input_appends(&after_end, &plain_text("Next question."), &[]).unwrap();
		assert_eq!(after_end_appends.len(), 2);
		assert_eq!(after_end_appends[0]["details"]["dismissed"], json!(true));
		assert_eq!(after_end_appends[1]["content"], json!("Next question."));
	}
}
