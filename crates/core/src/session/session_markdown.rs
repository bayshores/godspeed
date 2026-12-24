//! A teaching session as readable markdown
//! (speaker headers, quiz and check-in blocks) for the markdown export and the teacher panel's
//! read_lesson tool. Blocks keep the order of the messages. A failed tool call renders nothing
//! (retry context, not learning evidence), and so does a tool with no block of its own: its name
//! means nothing to the learner, who reads the export. Custom markers are left out, a question from
//! earlier too, except what the agent was told: a shown opener's lead and
//! question follow its topic_done, and the answer to it is a learner line.
//!
//! Message-id anchors are not ported: every caller asked for the document without them.

use std::collections::{HashMap, HashSet};

use gs_json::{Json, Obj};
use markdown::ParseOptions;
use markdown::mdast::Node;

use crate::messages::attachments::pdf_note_of;
use crate::messages::citations::cites_in_words;
use crate::messages::pending::{answer_grades, is_open_graded_tool};
use crate::messages::role::{Role, is_custom};
use super::code_question::fenced_code;
use super::question_core::{is_prediction, lettered_options, posed_statement, resolve_choices};
use gs_json::js_text::{js_string, or_empty};
use crate::contracts::chat::TOPIC_DONE_TOOL;
use crate::messages::native_messages::{PRACTICE_CONCLUDE_TOOL, PRACTICE_PROBLEM_TOOL, SEND_TO_USER_TOOL, failed_output_call_ids, user_facing_text_of};
use super::practice_outcomes::{Outcome, conclusion_of};
use crate::messages::tool_calls;
use crate::study::topic_end::shown_openers;
use crate::vault::sections::is_closed;

/// Who reads the document.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MarkdownFor {
	Learner,
	Agent,
}

/// What the practice blocks join: practice tool results are acks, and the statement, outcome and
/// verdict all live in the assistant's call arguments. Calls are keyed by their id.
struct MarkdownContext<'a> {
	reader: MarkdownFor,
	messages: &'a [Json],
	calls: HashMap<&'a str, &'a Json>,
	/// The teacher's grades of written answers, by the question's call id.
	grades: HashMap<&'a str, &'a Json>,
	failed_output_calls: HashSet<String>,
	/// The shown openers, by topic_done call id.
	openers: Obj,
}

fn markdown_context(messages: &[Json], reader: MarkdownFor) -> MarkdownContext<'_> {
	let mut calls = HashMap::new();
	for message in messages.iter().filter(|m| Role::Assistant.is(m)) {
		for block in tool_calls(message) {
			if let Some(id) = block["id"].as_str() {
				calls.insert(id, block);
			}
		}
	}
	MarkdownContext { reader, messages, calls, grades: answer_grades(messages), failed_output_calls: failed_output_call_ids(messages), openers: shown_openers(messages) }
}

/// A string field, trimmed, when it holds anything but whitespace.
fn trimmed(v: &Json) -> Option<&str> {
	v.as_str().map(gs_base::text::trim).filter(|s| !s.is_empty())
}

/// `text` after its label. A code block opens only at the start of a line, so text that begins with
/// one goes below the label.
fn labeled(label: &str, text: &str) -> String {
	let code_first = ["```", "~~~"].iter().any(|fence| text.trim_start().starts_with(fence));
	format!("{label}{}{text}", if code_first { "\n\n" } else { " " })
}

/// `part` with the code block it ends in closed. A reply stopped in the middle of its code leaves it
/// open, and all that follows would read as code.
fn with_code_closed(mut part: String) -> String {
	if !part.contains("```") && !part.contains("~~~") {
		return part;
	}
	// Only MDX can fail to parse, and it is off.
	let Ok(tree) = markdown::to_mdast(&part, &ParseOptions::default()) else { return part };
	let Some(at) = tree.children().and_then(|nodes| nodes.last()).filter(|node| matches!(node, Node::Code(_))).and_then(Node::position) else { return part };
	let code = &part[at.start.offset..];
	let Some(sign) = code.chars().next().filter(|sign| matches!(sign, '`' | '~')) else { return part };
	if !is_closed(code) {
		let fence: String = code.chars().take_while(|c| *c == sign).collect();
		part = format!("{part}\n{fence}");
	}
	part
}

/// `**Q:** ...` for a question text, or its placeholder.
fn question_line(question: &Json) -> String {
	let text = if question.truthy() { js_string(Some(question)) } else { "(no question text)".to_owned() };
	labeled("**Q:**", &text)
}

/// A question's text and the details it came with, which `args` holds.
fn asked_lines(question: &Json, args: &Json) -> Vec<String> {
	[question_line(question)].into_iter().chain(trimmed(&args["details"]).map(str::to_owned)).collect()
}

/// The learner's thinking, `thinking ?? note` (`note` is the older key).
fn thinking_of(details: &Json) -> &Json {
	if details.get("thinking").is_some_and(|t| !t.is_null()) { &details["thinking"] } else { &details["note"] }
}

/// The thinking note line for the question cards, which print it only when it is text.
fn text_thinking_line(details: &Json) -> Option<String> {
	thinking_of(details).as_str().filter(|t| !t.is_empty()).map(|t| format!("*(their thinking: {t})*"))
}

/// What the learner picked: the chosen options' labels, then their own option's words.
fn chosen_labels(details: &Json) -> Vec<String> {
	let labels = details["answers"].items().iter().map(|a| or_empty(a.get("label")));
	labels.chain(trimmed(&details["other"]).map(str::to_owned)).collect()
}

/// The right answer to the question posed with `args`: the labels of its right options, or for a
/// question with no options the answer the teacher wrote down.
fn right_answer(args: &Json) -> Option<String> {
	let options = resolve_choices(args, None);
	if options.choices.is_empty() {
		return trimmed(&args["correctAnswer"]).map(str::to_owned);
	}
	let labels: Vec<&str> = options.right.iter().map(|&at| options.choices[at].label.as_str()).collect();
	(!labels.is_empty()).then(|| labels.join(", "))
}

/// The teacher's grade of a written answer, in words. Its note is for the agent: the learner reads
/// what the teacher wrote to them after it.
fn grade_line(grade: &Json, reader: MarkdownFor) -> Option<String> {
	let word = match grade["outcome"].as_str()? {
		"right" => "right",
		"partial" => "partly right",
		"wrong" => "wrong",
		_ => return None,
	};
	let note = trimmed(&grade["note"]).filter(|_| reader == MarkdownFor::Agent);
	Some(note.map_or_else(|| format!("The teacher graded it {word}."), |note| labeled(&format!("The teacher graded it {word}:"), note)))
}

/// How the learner answered the quiz posed with `args`: skipped, did not know, right or wrong, or
/// in their own words with the teacher's `grade`, with what they chose, then their thinking. An
/// answer that is not marked right is followed by the right one, unless the learner reads this and
/// `waits` for the grade. A prediction says only what they chose: it is not marked.
fn quiz_answer_lines(args: &Json, details: &Json, grade: Option<String>, waits: bool) -> Vec<String> {
	let mut lines = Vec::new();
	let (predicts, chosen) = (is_prediction(args, details), chosen_labels(details));
	let correct = if predicts { None } else { details["correct"].as_bool() };
	let chose = (!chosen.is_empty()).then(|| labeled("The learner chose:", &chosen.join(", ")));
	let right = if predicts { None } else { right_answer(args).map(|right| labeled("The right answer:", &right)) };
	if details["dismissed"] == Json::Bool(true) {
		lines.push("The learner skipped this check.".to_owned());
	} else if details["dontKnow"] == Json::Bool(true) {
		lines.push("The learner did not know.".to_owned());
		lines.extend(right);
	} else if correct == Some(true) {
		lines.push("The learner answered correctly.".to_owned());
		lines.extend(chose);
	} else if correct == Some(false) {
		lines.push("The learner answered incorrectly.".to_owned());
		lines.extend(chose.into_iter().chain(right));
	} else if let Some(text) = trimmed(&details["text"]) {
		lines.push(labeled("The learner answered in their own words:", text));
		lines.extend(grade);
		lines.extend(right.filter(|_| !waits));
	} else if predicts {
		lines.extend(chose);
	}
	lines.extend(text_thinking_line(details));
	lines
}

/// A shown opener's blocks after its topic_done: the lead as the teacher's words, then its question.
/// Never its right answer: the question may still be waiting.
fn opener_blocks(opener: &Json) -> Vec<String> {
	let mut blocks: Vec<String> = trimmed(&opener["lead"]).map(|lead| format!("### Teacher\n\n{}", cites_in_words(lead))).into_iter().collect();
	blocks.push(format!("### Quiz\n\n{}", asked_lines(&opener["quiz"]["question"], &opener["quiz"]).join("\n\n")));
	blocks
}

/// The learner's answer to an opener's quiz (a null answer is a skip), in the quiz's words.
fn opener_answer_block(quiz: &Json, details: &Json) -> Option<String> {
	let answer = &details["answer"];
	let lines = if answer.is_null() { vec!["The learner skipped this check.".to_owned()] } else { quiz_answer_lines(quiz, answer, None, false) };
	(!lines.is_empty()).then(|| format!("### Learner\n\n{}", lines.join("\n\n")))
}

/// One tool result's learner-visible outcome as a heading and body lines; None for a tool that has
/// no block of its own.
fn tool_result_body(result: &Json, ctx: &MarkdownContext) -> Option<(&'static str, Vec<String>)> {
	let details = &result["details"];
	let tool = result["toolName"].as_str();
	let call_id = result["toolCallId"].as_str();
	let call_args = call_id.and_then(|id| ctx.calls.get(id)).map_or(&Json::Null, |call| &call["arguments"]);
	let grade = call_id.and_then(|id| ctx.grades.get(id)).filter(|_| !is_prediction(call_args, details)).and_then(|grade| grade_line(grade, ctx.reader));

	if let Some(tool @ ("quiz" | "probe" | "explain" | "recall")) = tool {
		let heading = match tool {
			"quiz" => "Quiz",
			"probe" => "Warm-up",
			"recall" => "Recall",
			_ => "Recall check",
		};
		let question = if details["questionText"].as_str().is_some_and(|q| !q.is_empty()) { &details["questionText"] } else { &Json::Null };
		let mut body = asked_lines(question, call_args);
		let waits = ctx.reader == MarkdownFor::Learner && is_open_graded_tool(tool) && grade.is_none();
		body.extend(quiz_answer_lines(call_args, details, grade, waits));
		return Some((heading, body));
	}

	if tool == Some("write_code") {
		let mut body = asked_lines(&details["questionText"], call_args);
		if details["dismissed"] == Json::Bool(true) {
			body.push("The learner skipped this question.".to_owned());
		} else if details["dontKnow"] == Json::Bool(true) {
			body.push("The learner did not know.".to_owned());
		} else if let Some(code) = details["code"].as_str() {
			let language = or_empty(details.get("language"));
			body.push(format!("The learner wrote:\n\n{}", fenced_code(code, &language)));
			body.extend(grade);
		}
		let thinking = thinking_of(details);
		if thinking.truthy() {
			body.push(format!("*(their thinking: {})*", js_string(Some(thinking))));
		}
		return Some(("Code", body));
	}

	if tool == Some(PRACTICE_PROBLEM_TOOL) {
		let statement = gs_base::text::trim(posed_statement(call_args, details));
		let mut body = vec![if statement.is_empty() { "(no statement)" } else { statement }.to_owned()];
		// The learner's message names the choices they picked by letter alone.
		let options: Vec<String> = lettered_options(call_args, None).iter().map(|option| format!("- {option}")).collect();
		if !options.is_empty() {
			body.push(options.join("\n"));
		}
		return Some(("Problem", body));
	}

	if tool == Some(PRACTICE_CONCLUDE_TOOL) {
		let ended = conclusion_of(ctx.messages, call_id.unwrap_or_default(), call_args);
		if ended.outcome == Some(Outcome::Dismissed) {
			return Some(("Concluded", vec!["The learner skipped this problem.".to_owned()]));
		}
		let label = ended.outcome.map_or_else(|| "**Concluded.**".to_owned(), |outcome| format!("**{}.**", outcome.label()));
		let mut body = vec![ended.verdict.map_or_else(|| label.clone(), |v| labeled(&label, &v))];
		// The reveal: the solution committed at pose time, by the newest cleanly posed problem.
		if let Some(solution) = ended.solution {
			body.push(format!("> **Model solution**\n>\n> {}", solution.replace('\n', "\n> ")));
		}
		return Some(("Concluded", body));
	}

	if tool == Some("ask_user_question") {
		let question = if details["questionText"].as_str().is_some_and(|q| !q.is_empty()) { &details["questionText"] } else { &Json::Null };
		let mut body = asked_lines(question, call_args);
		let chosen = chosen_labels(details);
		if let Some(text) = trimmed(&details["text"]) {
			body.push(labeled("The learner answered:", text));
		} else if !chosen.is_empty() {
			body.push(labeled("The learner chose:", &chosen.join(", ")));
		} else if details["dismissed"] == Json::Bool(true) {
			body.push("The learner skipped this question.".to_owned());
		}
		body.extend(text_thinking_line(details));
		return Some(("Question", body));
	}

	None
}

/// One message as a markdown block, or None when it renders nothing (a failed tool call, a tool
/// with no block of its own, a bare marker, a message with no text).
fn message_markdown(message: &Json, ctx: &MarkdownContext) -> Option<String> {
	let mut parts: Vec<String> = Vec::new();
	match Role::of(message) {
		Some(Role::User) => {
			for text in user_facing_text_of(&message["content"], None) {
				// The note of a sent PDF tells the agent where the file is; the learner reads only its name.
				let words = match pdf_note_of(&text) {
					Some((name, _)) if ctx.reader == MarkdownFor::Learner => format!("PDF: {name}"),
					_ => gs_base::text::trim_message(&text).to_owned(),
				};
				parts.push(format!("### Learner\n\n{words}"));
			}
		}
		Some(Role::Assistant) => {
			for text in user_facing_text_of(&message["content"], Some(&ctx.failed_output_calls)) {
				parts.push(format!("### Teacher\n\n{}", gs_base::text::trim(&text)));
			}
		}
		Some(Role::ToolResult) => {
			if message["isError"].truthy() || message["toolName"].as_str() == Some(SEND_TO_USER_TOOL) {
				return None;
			}
			if let Some((heading, body)) = tool_result_body(message, ctx) {
				parts.push(format!("### {heading}\n\n{}", body.join("\n\n")));
			}
			if message["toolName"].as_str() == Some(TOPIC_DONE_TOOL)
				&& let Some(opener) = message["toolCallId"].as_str().and_then(|id| ctx.openers.get(id))
			{
				parts.extend(opener_blocks(opener));
			}
		}
		// Only answers to a shown opener; any other is refused when sent.
		Some(Role::Custom) if is_custom(message, "opener-answer") => {
			let opener = message["details"]["topicDoneCallId"].as_str().and_then(|id| ctx.openers.get(id));
			parts.extend(opener.and_then(|opener| opener_answer_block(&opener["quiz"], &message["details"])));
		}
		_ => {}
	}
	(!parts.is_empty()).then(|| parts.into_iter().map(with_code_closed).collect::<Vec<_>>().join("\n\n"))
}

/// A whole session (or one extraction batch) as one markdown document. Blocks render in message
/// order and messages that render nothing are skipped. A non-empty title heads the document.
pub fn session_markdown(messages: &[Json], title: Option<&str>, reader: MarkdownFor) -> String {
	let ctx = markdown_context(messages, reader);
	let mut blocks: Vec<String> = Vec::new();
	if let Some(title) = title.filter(|t| !t.is_empty()) {
		blocks.push(format!("# {title}"));
	}
	blocks.extend(messages.iter().filter_map(|m| message_markdown(m, &ctx)));
	blocks.join("\n\n")
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::messages::attachments::{PdfReader, pdf_note};

	fn assistant(blocks: Json) -> Json {
		json!({ "role": "assistant", "content": blocks })
	}

	fn result(tool: &str, call: &str, details: Json) -> Json {
		json!({ "role": "toolResult", "toolName": tool, "toolCallId": call, "details": details, "isError": false })
	}

	#[test]
	fn a_sent_pdf_is_its_name_for_the_learner_and_its_path_for_the_agent() {
		let note = pdf_note("Week 3.pdf", "/Users/me/godspeed/chats/x/Week 3.pdf", PdfReader::PdfTool);
		let messages = [
			json!({ "role": "user", "content": [{ "type": "text", "text": "Is this right?" }, note.clone()] }),
			json!({ "role": "user", "content": [note.clone()] }),
		];
		assert_eq!(session_markdown(&messages, None, MarkdownFor::Learner), "### Learner\n\nIs this right?\n\n### Learner\n\nPDF: Week 3.pdf\n\n### Learner\n\nPDF: Week 3.pdf");
		let read = session_markdown(&messages, None, MarkdownFor::Agent);
		assert_eq!(read.matches(note["text"].str_or_empty()).count(), 2, "{read}");
	}

	#[test]
	fn a_session_reads_in_order_and_skips_what_renders_nothing() {
		let messages = [
			json!({ "role": "user", "content": "  hello  " }),
			assistant(json!([{ "type": "text", "text": "Hi there" }, { "type": "toolCall", "id": "q1", "name": "quiz", "arguments": {} }])),
			result("quiz", "q1", json!({ "questionText": "Pick", "correct": false, "thinking": "hm" })),
			json!({ "role": "toolResult", "toolName": "quiz", "toolCallId": "q2", "isError": true }),
			result("send_to_user", "s1", json!({})),
			json!({ "role": "custom", "customType": "plan-block", "content": "x" }),
			result("web", "w", json!({})),
		];
		assert_eq!(
			session_markdown(&messages, Some("Lesson"), MarkdownFor::Agent),
			"# Lesson\n\n### Learner\n\nhello\n\n### Teacher\n\nHi there\n\n### Quiz\n\n**Q:** Pick\n\nThe learner answered incorrectly.\n\n*(their thinking: hm)*"
		);
		assert_eq!(session_markdown(&[], Some(""), MarkdownFor::Agent), "");
	}

	#[test]
	fn a_question_keeps_the_code_or_limits_it_came_with() {
		let call = |id: &str, tool: &str, details: &str| json!({ "type": "toolCall", "id": id, "name": tool, "arguments": { "details": details } });
		let messages = [
			assistant(json!([call("q1", "quiz", "`x = 3`"), call("q2", "write_code", "Return a double."), call("q3", "ask_user_question", " ")])),
			result("quiz", "q1", json!({ "questionText": "What prints?", "correct": true })),
			result("write_code", "q2", json!({ "questionText": "Write mean.", "dismissed": true })),
			result("ask_user_question", "q3", json!({ "questionText": "Which first?", "dismissed": true })),
		];
		let read = session_markdown(&messages, None, MarkdownFor::Agent);
		assert!(read.contains("**Q:** What prints?\n\n`x = 3`\n\n"), "{read}");
		assert!(read.contains("**Q:** Write mean.\n\nReturn a double.\n\nThe learner skipped"), "{read}");
		assert!(read.contains("**Q:** Which first?\n\nThe learner skipped"), "{read}");
		let opener = opener_blocks(&json!({ "quiz": { "question": "What prints?", "details": "`x = 3`" } }));
		assert_eq!(opener, ["### Quiz\n\n**Q:** What prints?\n\n`x = 3`"]);
	}

	#[test]
	fn an_opener_names_its_right_answer_only_after_the_learners() {
		let quiz = json!({ "question": "What prints?", "options": [{ "label": "3" }, { "label": "4" }], "correctAnswer": "4" });
		assert_eq!(opener_blocks(&json!({ "quiz": quiz })), ["### Quiz\n\n**Q:** What prints?"]);
		let missed = json!({ "answer": { "kind": "quiz", "answers": [{ "index": 1, "label": "3" }], "correct": false } });
		assert_eq!(opener_answer_block(&quiz, &missed).as_deref(), Some("### Learner\n\nThe learner answered incorrectly.\n\nThe learner chose: 3\n\nThe right answer: 4"));
	}

	#[test]
	fn a_code_block_left_open_ends_with_its_own_reply() {
		for (reply, end) in [
			("Try:\n\n```c\nint x;", "\n```"),
			("Try:\n\n```c", "\n```"),
			("Try:\n\n~~~~\n```\nint x;", "\n~~~~"),
			("Try:\n\n```c\nint x;\n```", ""),
			("- Try:\n  ```c\n  int x;", ""),
			("Try:\n\n    ```c", ""),
		] {
			let messages = [assistant(json!([{ "type": "text", "text": reply }])), json!({ "role": "user", "content": "go on" })];
			assert_eq!(session_markdown(&messages, None, MarkdownFor::Learner), format!("### Teacher\n\n{reply}{end}\n\n### Learner\n\ngo on"));
		}
	}

	#[test]
	fn text_that_begins_with_a_code_block_goes_below_its_label() {
		let code = "```c\nint x = 5;\n```\nWhat is x?";
		let messages = [
			result("quiz", "q1", json!({ "questionText": code, "text": code })),
			result("ask_user_question", "q2", json!({ "questionText": "Which?", "answers": [{ "label": code }] })),
		];
		let (quiz, ask) = (format!("**Q:**\n\n{code}\n\nThe learner answered in their own words:\n\n{code}"), format!("**Q:** Which?\n\nThe learner chose:\n\n{code}"));
		assert_eq!(session_markdown(&messages, None, MarkdownFor::Learner), format!("### Quiz\n\n{quiz}\n\n### Question\n\n{ask}"));
	}

	#[test]
	fn practice_blocks_join_the_call_arguments() {
		let messages = [
			assistant(json!([{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "statement": " Solve it ", "modelSolution": "a\nb" } }])),
			result("problem", "p1", json!({})),
			assistant(json!([{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "solvedWithHints", "verdict": "Nice." } }])),
			result("conclude", "c1", json!({})),
			assistant(json!([{ "type": "toolCall", "id": "c2", "name": "conclude", "arguments": { "outcome": "dismissed" } }])),
			result("conclude", "c2", json!({})),
		];
		let text = session_markdown(&messages, None, MarkdownFor::Agent);
		assert!(text.starts_with("### Problem\n\nSolve it\n\n### Concluded\n\n**Solved with hints.** Nice.\n\n> **Model solution**\n>\n> a\n> b"));
		assert!(text.ends_with("### Concluded\n\nThe learner skipped this problem."));
	}

	#[test]
	fn a_problem_from_a_page_shows_the_words_of_its_piece() {
		let messages = [assistant(json!([{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "source": {} } }])), result("problem", "p1", json!({ "piece": {}, "text": "1. First problem" }))];
		assert_eq!(session_markdown(&messages, None, MarkdownFor::Agent), "### Problem\n\n1. First problem");
	}

	/// Regularization's conclude carries the stop; topic_done stores Cross-validation's opener.
	fn opener_stored() -> Vec<Json> {
		vec![
			assistant(json!([{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "solved", "verdict": "Right." } }])),
			result("conclude", "c1", json!({ "stop": { "kind": "topic", "nodeId": "reg", "activeMinutes": 30, "at": "2026-11-18T21:48:00.000Z" } })),
			assistant(json!([{ "type": "toolCall", "id": "t1", "name": "topic_done", "arguments": { "nodeId": "reg", "opener": { "lead": "Now split.", "quiz": { "question": "How much can the score move?", "type": "predict", "nodeId": "cv" } } } }])),
			result("topic_done", "t1", json!({ "part": "topic_done", "v": 1, "lead": "Now split the data." })),
		]
	}

	fn custom(custom_type: &str, content: &str, details: Json) -> Json {
		json!({ "role": "custom", "customType": custom_type, "content": content, "details": details })
	}

	#[test]
	fn a_shown_opener_and_his_answer_read_like_a_quiz() {
		let kept = custom("keep-going", "", json!({ "stopOf": "c1", "at": "2026-11-18T21:50:00.000Z" }));
		let answer = json!({ "kind": "quiz", "dontKnow": false, "answers": [{ "index": 1, "label": "A lot" }], "correct": true, "thinking": "small folds" });
		let answered = custom("opener-answer", "[Opener] Cross-validation: he picked A, A lot.", json!({ "topicDoneCallId": "t1", "answer": answer }));
		let note = custom("app-note", "[Resumed] He came back to this session after a stop.", json!({}));
		let text = session_markdown(&[opener_stored(), vec![kept.clone(), note, answered]].concat(), None, MarkdownFor::Agent);
		assert!(
			text.ends_with("### Concluded\n\n**Solved.** Right.\n\n### Teacher\n\nNow split the data.\n\n### Quiz\n\n**Q:** How much can the score move?\n\n### Learner\n\nThe learner chose: A lot\n\n*(their thinking: small folds)*"),
			"{text}"
		);
		let skipped = custom("opener-answer", "[Opener] Cross-validation: he skipped it.", json!({ "topicDoneCallId": "t1", "answer": null }));
		assert!(session_markdown(&[opener_stored(), vec![kept, skipped]].concat(), None, MarkdownFor::Agent).ends_with("### Quiz\n\n**Q:** How much can the score move?\n\n### Learner\n\nThe learner skipped this check."));
		let waiting = session_markdown(&opener_stored(), None, MarkdownFor::Agent);
		assert!(waiting.ends_with("### Teacher\n\nNow split the data.\n\n### Quiz\n\n**Q:** How much can the score move?"), "the opener shows as soon as it is stored: {waiting}");
	}

	#[test]
	fn an_openers_lead_names_its_source_in_words() {
		let mut messages = opener_stored();
		messages[3] = result("topic_done", "t1", json!({ "part": "topic_done", "v": 1, "lead": "Now split the data. [[f_1a2b3c4d5e6f/p. 12/Week 6 slides.pdf]]" }));
		let text = session_markdown(&messages, None, MarkdownFor::Learner);
		assert!(text.contains("(Week 6 slides.pdf, p. 12)") && !text.contains("[["), "{text}");
	}

	#[test]
	fn a_tool_with_no_block_of_its_own_is_never_named() {
		let messages = [
			result("plan_init", "p", json!({})),
			result("quiz", "q", json!({ "questionText": "Why?", "text": "It bends", "thinking": "waves" })),
			result("topic_done", "t", json!({})),
		];
		assert_eq!(session_markdown(&messages, None, MarkdownFor::Agent), "### Quiz\n\n**Q:** Why?\n\nThe learner answered in their own words: It bends\n\n*(their thinking: waves)*");
	}

	#[test]
	fn a_prediction_says_what_the_learner_chose_and_never_right_or_wrong() {
		let options = json!([{ "label": "n^2" }, { "label": "2^n" }]);
		let call = |id: &str, kind: &str| assistant(json!([{ "type": "toolCall", "id": id, "name": "quiz", "arguments": { "type": kind, "options": options, "correctAnswer": "n^2" } }]));
		let missed = json!({ "questionText": "Which grows faster?", "answers": [{ "index": 1, "label": "2^n" }], "correct": false });
		let messages = [call("p", "predict"), result("quiz", "p", missed.clone()), call("c", "check"), result("quiz", "c", missed)];
		assert_eq!(
			session_markdown(&messages, None, MarkdownFor::Agent),
			"### Quiz\n\n**Q:** Which grows faster?\n\nThe learner chose: 2^n\n\n### Quiz\n\n**Q:** Which grows faster?\n\nThe learner answered incorrectly.\n\nThe learner chose: 2^n\n\nThe right answer: n^2"
		);
	}

	#[test]
	fn a_graded_answer_names_the_pick_and_the_right_answer_when_it_was_missed() {
		let choice = json!({ "options": [{ "label": "n^2", "value": "a" }, { "label": "2^n", "value": "b" }, { "label": "3^n", "value": "c" }], "correctAnswer": ["b", "c"] });
		let told = |args: &Json, details: Json| quiz_answer_lines(args, &details, None, false);
		let (pick, both) = (json!([{ "index": 1, "label": "n^2" }]), json!([{ "index": 2, "label": "2^n" }, { "index": 3, "label": "3^n" }]));
		assert_eq!(told(&choice, json!({ "answers": pick, "correct": false })), ["The learner answered incorrectly.", "The learner chose: n^2", "The right answer: 2^n, 3^n"]);
		assert_eq!(told(&choice, json!({ "answers": both, "correct": true })), ["The learner answered correctly.", "The learner chose: 2^n, 3^n"]);
		assert_eq!(told(&choice, json!({ "answers": [], "dontKnow": true, "correct": false })), ["The learner did not know.", "The right answer: 2^n, 3^n"]);
		assert_eq!(told(&choice, json!({ "dismissed": true })), ["The learner skipped this check."]);
		let recall = json!({ "correctAnswer": "It doubles each step." });
		assert_eq!(told(&recall, json!({ "text": "It grows." })), ["The learner answered in their own words: It grows.", "The right answer: It doubles each step."]);
		assert_eq!(told(&recall, json!({ "dontKnow": true })), ["The learner did not know.", "The right answer: It doubles each step."]);
		let predicted = json!({ "type": "predict", "options": choice["options"], "correctAnswer": "b" });
		assert_eq!(told(&predicted, json!({ "answers": [], "dontKnow": true, "correct": false })), ["The learner did not know."]);
	}

	#[test]
	fn a_written_answer_says_how_the_teacher_graded_it() {
		let ask = |id: &str, tool: &str, args: Json| assistant(json!([{ "type": "toolCall", "id": id, "name": tool, "arguments": args }]));
		let answered = |id: &str, tool: &str| result(tool, id, json!({ "questionText": "Why?", "text": "It halves.", "code": "f()" }));
		let graded = |id: &str, outcome: &str| result("grade_answer", "g", json!({ "targetCallId": id, "outcome": outcome, "note": "Misses the base case." }));
		let why = |kind: &str| json!({ "type": kind, "correctAnswer": "Each step halves it." });
		let said = "**Q:** Why?\n\nThe learner answered in their own words: It halves.";
		let read = |messages: &[Json], reader: MarkdownFor| session_markdown(messages, None, reader);

		let explain = [ask("e", "explain", why("check")), answered("e", "explain"), graded("e", "partial")];
		assert_eq!(read(&explain, MarkdownFor::Agent), format!("### Recall check\n\n{said}\n\nThe teacher graded it partly right: Misses the base case.\n\nThe right answer: Each step halves it."));
		assert_eq!(read(&explain, MarkdownFor::Learner), format!("### Recall check\n\n{said}\n\nThe teacher graded it partly right.\n\nThe right answer: Each step halves it."));
		assert_eq!(read(&explain[..2], MarkdownFor::Learner), format!("### Recall check\n\n{said}"), "the learner reads the right answer with the grade");
		assert_eq!(read(&explain[..2], MarkdownFor::Agent), format!("### Recall check\n\n{said}\n\nThe right answer: Each step halves it."));

		let predicted = [ask("p", "explain", why("predict")), answered("p", "explain"), graded("p", "wrong")];
		assert_eq!(read(&predicted, MarkdownFor::Agent), format!("### Recall check\n\n{said}"), "a prediction is never marked");
		let code = [ask("w", "write_code", json!({})), answered("w", "write_code"), graded("w", "right")];
		assert_eq!(read(&code, MarkdownFor::Learner), "### Code\n\n**Q:** Why?\n\nThe learner wrote:\n\n```\nf()\n```\n\nThe teacher graded it right.");
	}

	#[test]
	fn a_problems_choices_are_listed_by_the_letters_the_learner_answers_with() {
		let args = json!({ "statement": "Which is odd?", "options": [{ "label": "4" }, { "label": "7" }] });
		let messages = [
			assistant(json!([{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": args }])),
			result("problem", "p1", json!({})),
			json!({ "role": "user", "content": "I picked B." }),
		];
		assert_eq!(session_markdown(&messages, None, MarkdownFor::Agent), "### Problem\n\nWhich is odd?\n\n- A. 4\n- B. 7\n\n### Learner\n\nI picked B.");
	}

	#[test]
	fn code_and_ask_answers() {
		let messages = [
			result("write_code", "w", json!({ "questionText": "Write f", "code": "int f();", "language": "c", "note": "slow" })),
			result("ask_user_question", "a", json!({ "questionText": "Which?", "answers": [{ "label": "A" }, { "label": "B" }], "other": " C " })),
			result("ask_user_question", "b", json!({ "dismissed": true })),
		];
		assert_eq!(
			session_markdown(&messages, None, MarkdownFor::Agent),
			"### Code\n\n**Q:** Write f\n\nThe learner wrote:\n\n```c\nint f();\n```\n\n*(their thinking: slow)*\n\n### Question\n\n**Q:** Which?\n\nThe learner chose: A, B, C\n\n### Question\n\n**Q:** (no question text)\n\nThe learner skipped this question."
		);
	}
}
