//! The trial's scripted teacher: no agent runs, and what it does is a fixed timeline. A key that
//! asks the teacher something while the learner stays and watches plays `watch` in Activity; a
//! lesson's turn plays `turn` on the lesson page. The words of its search and of its request to
//! search are the server's own.

use std::time::Duration;

use gpui_kit::{Context, SharedString, Task};
use gs_core::session::approval_card::approval_card;
use gs_core::session::teacher_steps::own_tool_input_step;
use gs_core::session::turn_cause::TurnCause;
use gs_json::{Json, json};

use super::recorded::{ASK_REPLY, STEP_FOUR, STEP_ONE, reply};
use crate::pages::activity::ActivityRow;

/// What the teacher seems to do after a stay-and-watch key, and when: what was asked, two steps
/// over two seconds, then its reply.
pub(crate) fn watch(asked: SharedString) -> [(Duration, ActivityRow); 4] {
	let ms = Duration::from_millis;
	let step = |words: &str| ActivityRow::Step(words.into());
	[(ms(0), ActivityRow::Asked(asked)), (ms(400), step("Read the files in your spaces")), (ms(1400), step("Looked for dates in them")), (ms(2400), ActivityRow::Replied)]
}

/// One thing the teacher does on a lesson turn.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Event {
	/// It starts working, for this reason.
	Live(TurnCause),
	/// A step, in its words; `reads` when the step opens the printed page.
	Step { words: SharedString, reads: bool },
	/// It asks to search the web, and waits for Allow or Deny.
	Allow,
	/// Its words begin: the wait's sentence goes, and the reply starts under it.
	Begin,
	/// A piece of the reply.
	Write(&'static str),
	/// The reply is finished.
	End,
	/// Your turn moves on to what comes next.
	Next,
}

/// Which turn the teacher plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Turn {
	/// The lesson's first step, after a typed topic.
	First,
	/// An answer to the first question or the second, right or not.
	Answer { second: bool, right: bool },
	/// A question asked in the box.
	Ask,
	/// "Continue" after the second question: the last step.
	Next,
}

pub(crate) type Timeline = Vec<(Duration, Event)>;

/// Plays `timeline` on a view from now: each event lands at its time through `land`. The playing
/// stops when the view is gone, which happens only once its window has closed.
pub(crate) fn play_timeline<V: 'static, E: 'static>(timeline: Vec<(Duration, E)>, cx: &mut Context<V>, land: impl Fn(&mut V, E, &mut Context<V>) + 'static) -> Task<()> {
	cx.spawn(async move |view, cx| {
		let mut played = Duration::ZERO;
		for (at, event) in timeline {
			cx.background_executor().timer(at.saturating_sub(played)).await;
			played = at;
			if view.update(cx, |view, cx| land(view, event, cx)).is_err() {
				return;
			}
		}
	})
}

/// How many pieces a reply streams in, and how far apart.
const PIECES: usize = 40;
const APART: Duration = Duration::from_millis(60);
/// How long Your turn keeps a verdict before it moves on.
const VERDICT_HELD: Duration = Duration::from_millis(1600);
/// What the second answer's turn asks to search for.
const SEARCH: &str = "base rate fallacy";

/// `turn`'s events, each with its time from the turn's start.
pub(crate) fn turn(turn: Turn) -> Timeline {
	let ms = Duration::from_millis;
	let step = |at: u64, words: &str, reads: bool| (ms(at), Event::Step { words: words.into(), reads });
	let (cause, mut events, begin, text) = match turn {
		Turn::First => (TurnCause::First, vec![step(500, "Read your topic", false), step(1300, "Opened Week 6 slides.pdf", true)], ms(2100), STEP_ONE),
		Turn::Answer { second, right } => {
			let mut steps = vec![step(500, "Read your answer", false), step(1300, "Opened Week 6 slides.pdf", true), step(2100, "Checked it against page 12", false)];
			if second {
				steps.insert(1, (ms(1000), Event::Allow));
			}
			(TurnCause::Answer, steps, ms(2900), reply(second, right))
		}
		Turn::Ask => (TurnCause::Ask, vec![step(500, "Read your question", false)], ms(1300), ASK_REPLY),
		Turn::Next => (TurnCause::Next, vec![step(500, "Looked at your answers", false)], ms(1300), STEP_FOUR),
	};
	events.insert(0, (Duration::ZERO, Event::Live(cause)));
	events.push((begin, Event::Begin));
	let written = pieces(text);
	let end = begin + APART * u32::try_from(written.len()).unwrap_or(0);
	events.extend(written.into_iter().enumerate().map(|(at, piece)| (begin + APART * u32::try_from(at).unwrap_or(0), Event::Write(piece))));
	events.push((end, Event::End));
	match turn {
		Turn::Answer { .. } => events.push((end + VERDICT_HELD, Event::Next)),
		Turn::First | Turn::Next => events.push((end, Event::Next)),
		Turn::Ask => {}
	}
	events
}

/// `text` in `PIECES` pieces of about the same length, cut between characters.
fn pieces(text: &'static str) -> Vec<&'static str> {
	let size = text.len().div_ceil(PIECES).max(1);
	let mut pieces = Vec::with_capacity(PIECES);
	let mut start = 0;
	while start < text.len() {
		let mut end = (start + size).min(text.len());
		while !text.is_char_boundary(end) {
			end += 1;
		}
		pieces.push(&text[start..end]);
		start = end;
	}
	pieces
}

/// The request to search, as the server words its card: its sentence and what it is about.
pub(crate) fn allow_card(teacher: &str) -> (SharedString, SharedString) {
	let card = approval_card(&search(), teacher);
	(card["text"].str_or_empty().to_owned().into(), card["subject"]["text"].str_or_empty().to_owned().into())
}

/// The step the search adds once it is allowed, in the server's words.
pub(crate) fn search_step() -> SharedString {
	own_tool_input_step("WebSearch", &search()["input"]).map(|step| step.text).unwrap_or_default().into()
}

/// The step a denied search adds.
pub(crate) const DENIED: &str = "Went on without searching";

fn search() -> Json {
	json!({ "kind": "tool", "name": "WebSearch", "input": { "query": SEARCH } })
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_ask_comes_first_and_the_reply_last_within_three_seconds() {
		let timeline = watch("Find my deadlines".into());
		assert_eq!(timeline[0].1, ActivityRow::Asked("Find my deadlines".into()));
		assert!(timeline.windows(2).all(|pair| pair[0].0 < pair[1].0), "in order");
		assert_eq!(timeline.last().map(|(at, row)| (*at < Duration::from_secs(3), row.clone())), Some((true, ActivityRow::Replied)));
	}

	#[test]
	fn an_answer_turn_works_writes_its_reply_in_forty_pieces_ends_and_moves_on() {
		let timeline = turn(Turn::Answer { second: false, right: true });
		assert_eq!(timeline[0], (Duration::ZERO, Event::Live(TurnCause::Answer)));
		assert!(timeline.windows(2).all(|pair| pair[0].0 <= pair[1].0), "in order");
		let written: String = timeline.iter().filter_map(|(_, event)| if let Event::Write(piece) = event { Some(*piece) } else { None }).collect();
		assert_eq!(written, reply(false, true));
		let count = timeline.iter().filter(|(_, event)| matches!(event, Event::Write(_))).count();
		assert!((PIECES / 2..=PIECES).contains(&count), "{count} pieces");
		let at = |wanted: &Event| timeline.iter().find(|(_, event)| event == wanted).map(|(at, _)| *at);
		assert_eq!(at(&Event::End).map(|end| end > Duration::from_secs(5)), Some(true));
		assert_eq!(at(&Event::Next), at(&Event::End).map(|end| end + VERDICT_HELD));
		assert!(at(&Event::Allow).is_none(), "only the second answer asks to search");
		assert!(turn(Turn::Answer { second: true, right: false }).iter().any(|(_, event)| *event == Event::Allow));
	}

	#[test]
	fn a_question_is_answered_with_nothing_moved_on() {
		let timeline = turn(Turn::Ask);
		assert_eq!(timeline.last().map(|(_, event)| event.clone()), Some(Event::End));
	}

	#[test]
	fn the_search_is_worded_as_the_server_words_it() {
		let (sentence, subject) = allow_card("Quigley");
		assert_eq!((sentence.as_ref(), subject.as_ref()), ("Quigley wants to search the web for this.", "base rate fallacy"));
		assert_eq!(search_step().as_ref(), "Searching the web for \u{201c}base rate fallacy\u{201d}");
	}

	#[test]
	fn pieces_cut_between_characters_and_keep_the_whole_text() {
		let text = "条件付き確率 🎲 and more words to cut";
		assert_eq!(pieces(text).concat(), text);
	}
}
