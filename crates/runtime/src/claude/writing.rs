//! The text Claude Code is writing, across a message that was cut off in it: by a lost connection,
//! a computer that went to sleep, or the output token limit. Claude Code asks for some cut messages
//! again and lets Claude go on with the others, so the words that came are either void or the first
//! part of the next text.

use crate::event::SessionEvent;

/// The last text of a message.
struct Text {
	/// Its words that came, or all of them once the whole text did.
	words: String,
	whole: bool,
	/// No thinking, text or tool call of the message was complete before it.
	first: bool,
}

#[derive(Default)]
pub(super) struct Writing {
	/// The text the message under way ends in so far.
	text: Option<Text>,
	/// The message under way has not ended, or ended at the output token limit, and called no tool.
	cut: bool,
	/// The words of the cut messages that Claude goes on from: the next text is their rest.
	kept: String,
	/// `kept` stands as a text of its own, or went with void words, so it comes again before its rest.
	reopens: bool,
	/// The words that came since the last whole text are void.
	restarts: bool,
}

impl Writing {
	/// A message begins, and with it what the one before it was cut off in is settled. Claude Code
	/// asks again for a message of which nothing was complete, not even its thinking. Of any other
	/// it keeps the words, and has Claude go on right where they stop.
	pub fn message_started(&mut self) {
		let cut = std::mem::replace(&mut self.cut, true);
		match self.text.take() {
			Some(text) if text.first && !text.whole => {
				self.restarts = true;
				self.reopens = !self.kept.is_empty();
			}
			Some(text) if cut && text.whole => {
				self.kept = text.words;
				self.reopens = true;
			}
			Some(text) if cut => self.kept.push_str(&text.words),
			_ => {}
		}
	}

	/// A message that was cut off by anything but the output token limit has no such end.
	pub fn message_ended(&mut self, stop_reason: Option<&str>) {
		self.cut = stop_reason == Some("max_tokens");
	}

	/// Thinking or a tool call begins.
	pub fn left_text(&mut self) {
		self.text = None;
	}

	/// The next text is one of its own, no rest of a cut one: a tool was called, or Claude Code
	/// dropped the words. Void words stay void, unless kept ones went with them.
	pub fn next_stands_alone(&mut self) {
		*self = Writing { restarts: self.restarts && !self.reopens, ..Writing::default() };
	}

	/// Words of the text in block `at` of the message.
	pub fn words_came(&mut self, at: Option<i64>, words: &str, events: &mut Vec<SessionEvent>) {
		if words.is_empty() {
			return;
		}
		self.settle(events);
		if let Some(text) = self.text.as_mut().filter(|text| !text.whole) {
			text.words.push_str(words);
		} else {
			self.text = Some(Text { words: words.to_owned(), whole: false, first: at.is_none_or(|at| at == 0) });
		}
	}

	/// A whole text came. Answers it as the lesson holds it, after the kept words when it is their
	/// rest. Nothing goes between the two, since a cut can fall inside a word. A text that says the
	/// kept words again stands alone.
	pub fn text_came(&mut self, text: &str, events: &mut Vec<SessionEvent>) -> String {
		self.settle(events);
		let kept = std::mem::take(&mut self.kept);
		let words = if text.starts_with(kept.trim_end()) { text.to_owned() } else { kept + text };
		self.text = Some(Text { words: words.clone(), whole: true, first: false });
		events.push(SessionEvent::TextDone(words.clone()));
		words
	}

	/// Takes back void words and brings kept ones again. Only with the first new words, not as
	/// their message begins: none may come, and then the learner keeps what they read.
	fn settle(&mut self, events: &mut Vec<SessionEvent>) {
		let restarts = std::mem::take(&mut self.restarts);
		if restarts {
			events.push(SessionEvent::TextRestart);
		}
		if std::mem::take(&mut self.reopens) {
			if !restarts {
				events.push(SessionEvent::TakenBack { texts: vec![self.kept.clone()], calls: Vec::new() });
			}
			events.push(SessionEvent::TextDelta(self.kept.clone()));
		}
	}
}

#[cfg(test)]
mod tests {
	use gs_json::{Json, json};

	use super::super::protocol::{Reading, read_sdk};
	use super::*;

	fn stream(event: Json) -> Json {
		json!({ "type": "stream_event", "parent_tool_use_id": null, "event": event })
	}

	fn start() -> Json {
		stream(json!({ "type": "message_start", "message": { "usage": { "input_tokens": 5 } } }))
	}

	fn thinking() -> Json {
		stream(json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "thinking" } }))
	}

	fn delta(block: i64, words: &str) -> Json {
		stream(json!({ "type": "content_block_delta", "index": block, "delta": { "type": "text_delta", "text": words } }))
	}

	/// The end Claude Code gives a message whose stream broke, as it gives any other.
	fn stop() -> Json {
		stream(json!({ "type": "message_stop" }))
	}

	fn ended(reason: &str) -> Json {
		stream(json!({ "type": "message_delta", "delta": { "stop_reason": reason }, "usage": { "output_tokens": 7 } }))
	}

	fn assistant(block: Json) -> Json {
		json!({ "type": "assistant", "parent_tool_use_id": null, "message": { "content": [block] } })
	}

	fn whole(words: &str) -> Json {
		assistant(json!({ "type": "text", "text": words }))
	}

	fn call() -> Json {
		assistant(json!({ "type": "tool_use", "id": "c1", "name": "mcp__godspeed__quiz", "input": {} }))
	}

	/// What the messages say of the reply's texts: "+" words that came, "=" a whole text, "void" a
	/// restart, "-" a text taken back, "call" a call.
	fn told(messages: &[Json]) -> Vec<String> {
		let mut reading = Reading::default();
		let events = messages.iter().flat_map(|message| read_sdk(message, &mut reading).0);
		events
			.filter_map(|event| match event {
				SessionEvent::TextDelta(words) => Some(format!("+{words}")),
				SessionEvent::TextDone(words) => Some(format!("={words}")),
				SessionEvent::TextRestart => Some("void".to_owned()),
				SessionEvent::TakenBack { texts, .. } => Some(format!("-{}", texts.join("|"))),
				SessionEvent::Calls(_) => Some("call".to_owned()),
				_ => None,
			})
			.collect()
	}

	#[test]
	fn a_message_asked_for_again_voids_its_cut_words_with_the_first_new_ones() {
		let cut = [start(), delta(0, "Slopes tell you h"), stop(), start()];
		assert_eq!(told(&cut), ["+Slopes tell you h"], "a Stop before the new words come keeps the old ones");
		let again = |rest: &[Json]| told(&[&cut[..], rest].concat());
		assert_eq!(again(&[delta(0, "Slopes"), delta(0, " say"), whole("Slopes say.")]), ["+Slopes tell you h", "void", "+Slopes", "+ say", "=Slopes say."]);
		assert_eq!(again(&[whole("Slopes say.")]), ["+Slopes tell you h", "void", "=Slopes say."], "no words of it streamed");
		assert_eq!(again(&[delta(0, "Slo"), stop(), start(), delta(0, "Slopes")]), ["+Slopes tell you h", "void", "+Slo", "void", "+Slopes"], "cut twice");
	}

	#[test]
	fn messages_that_came_to_their_end_stay_texts_of_their_own() {
		let first = [start(), delta(0, "One."), whole("One."), ended("end_turn"), stop()];
		let second = [start(), delta(0, "Two."), whole("Two.")];
		assert_eq!(told(&[&first[..], &second].concat()), ["+One.", "=One.", "+Two.", "=Two."]);
		// The connection broke after a call, so the next text is the answer to its result.
		let called = [start(), delta(0, "One."), whole("One."), call(), stop()];
		assert_eq!(told(&[&called[..], &second].concat()), ["+One.", "=One.", "call", "+Two.", "=Two."]);
	}

	#[test]
	fn a_cut_message_and_the_one_that_goes_on_from_it_are_one_text() {
		let (half, rest, all) = ("The derivative tells you how f", "ast it changes.", "=The derivative tells you how fast it changes.");
		let cut = [start(), thinking(), delta(1, half)];
		let next = [start(), delta(0, "ast"), delta(0, " it changes."), whole(rest), ended("end_turn"), stop()];
		let (came, done, back) = (format!("+{half}"), format!("={half}"), format!("-{half}"));
		let (came, done, back) = (came.as_str(), done.as_str(), back.as_str());

		// Claude Code told the half as a whole text of its own, before the message's end or after it.
		let reopened = [came, done, back, came, "+ast", "+ it changes.", all];
		assert_eq!(told(&[&cut[..], &[whole(half), stop()], &next].concat()), reopened);
		assert_eq!(told(&[&cut[..], &[stop(), whole(half)], &next].concat()), reopened);
		assert_eq!(told(&[&cut[..], &[whole(half), ended("max_tokens"), stop()], &next].concat()), reopened, "at the output token limit");

		// It told only the words as they came.
		assert_eq!(told(&[&cut[..], &[stop()], &next].concat()), [came, "+ast", "+ it changes.", all]);
	}

	#[test]
	fn kept_words_outlast_a_second_cut_and_are_never_said_twice() {
		let cut = [start(), thinking(), delta(1, "How f"), whole("How f"), stop()];
		let then = |rest: &[Json]| told(&[&cut[..], rest].concat())[2..].to_vec();
		let goes_on = [start(), thinking(), delta(1, "ast it "), stop(), start(), delta(0, "goes."), whole("goes.")];
		assert_eq!(then(&goes_on), ["-How f", "+How f", "+ast it ", "+goes.", "=How fast it goes."]);
		let asked_again = [start(), delta(0, "as"), stop(), start(), delta(0, "ast."), whole("ast.")];
		assert_eq!(then(&asked_again), ["-How f", "+How f", "+as", "void", "+How f", "+ast.", "=How fast."]);
		let from_the_start = [start(), whole("How fast.")];
		assert_eq!(then(&from_the_start), ["-How f", "+How f", "=How fast."], "Claude wrote the kept words again");
		let calls = [start(), call(), ended("tool_use"), stop(), start(), delta(0, "Done."), whole("Done.")];
		assert_eq!(then(&calls), ["call", "+Done.", "=Done."], "a call goes on from them, not a text");
		let (mut half, mut dropping) = (whole("How f"), whole("Slopes."));
		half.try_set("uuid", "m1").unwrap();
		dropping.try_set("supersedes", json!(["m1"])).unwrap();
		assert_eq!(told(&[start(), half, stop(), start(), dropping]), ["=How f", "-How f", "=Slopes."], "Claude Code dropped them");
	}
}
