//! What a space's Progress page reads beyond the feed: each answer's outcome, the path, the
//! confidence levels, the teacher's note and the notes pages.

use std::collections::HashSet;

use gpui_kit::SharedString;
use gs_core::study::deadline_plan::status_of;
use gs_core::study::progress::TopicStatus;
use gs_json::Json;

use super::JsonExt;

/// How a graded answer went, as the services write it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
	Right,
	/// A practice problem solved with hints.
	Hinted,
	Wrong,
	DontKnow,
}

impl Outcome {
	/// Anything else a record holds counts as "I don't know", as gs-core's tally counts it.
	pub(crate) fn of(answer: &Json) -> Outcome {
		match answer["outcome"].as_str() {
			Some("right") => Outcome::Right,
			Some("hinted") => Outcome::Hinted,
			Some("wrong") => Outcome::Wrong,
			_ => Outcome::DontKnow,
		}
	}
}

/// One answer in a lesson: when it was given, how it went and what it answered.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Answered {
	pub(crate) at: Option<i64>,
	pub(crate) outcome: Outcome,
	pub(crate) question: SharedString,
}

impl Answered {
	pub(crate) fn of(answer: &Json) -> Answered {
		Answered { at: answer["answeredAt"].date_ms(), outcome: Outcome::of(answer), question: answer["question"].shared() }
	}
}

/// The space's path toward its goal.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Path {
	pub(crate) goal: SharedString,
	pub(crate) topics: Vec<PathTopic>,
	pub(crate) next_id: Option<SharedString>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PathTopic {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	/// What the topic covers, in one line.
	pub(crate) covers: SharedString,
	pub(crate) status: TopicStatus,
	/// The share right of the answers given on it, None before the first.
	pub(crate) rate: Option<f64>,
	pub(crate) right: usize,
	pub(crate) hinted: usize,
	/// Those of `hinted` that are answers graded partly right.
	pub(crate) partial: usize,
	pub(crate) answered: usize,
	/// The ids of the path's topics it builds on.
	pub(crate) after: Vec<SharedString>,
	/// The Graph topic of the same name, whose answers count for it.
	pub(crate) graph_topic: Option<SharedString>,
}

impl Path {
	/// None with no saved path.
	pub(crate) fn of(path: &Json) -> Option<Path> {
		path.as_obj()?;
		let count = |topic: &Json, key: &str| topic[key].as_f64().map_or(0, |n| n.max(0.) as usize);
		let topics = path["topics"]
			.items()
			.iter()
			.map(|topic| {
				let rate = topic["rate"].as_f64();
				PathTopic {
					id: topic["id"].shared(),
					name: topic["name"].shared(),
					covers: topic["covers"].shared(),
					status: status_of(topic),
					rate,
					right: count(topic, "right"),
					hinted: count(topic, "hinted"),
					partial: count(topic, "partial"),
					answered: count(topic, "answered"),
					after: topic["after"].items().iter().filter_map(|id| Some(id.as_str()?.to_owned().into())).collect(),
					graph_topic: topic["graphTopicId"].as_str().map(|id| id.to_owned().into()),
				}
			})
			.collect();
		Some(Path { goal: path["goal"].shared(), topics, next_id: path["nextId"].as_str().map(|id| id.to_owned().into()) })
	}
}

/// One confidence level, 1 to 5: how often an answer given at it was right, against its target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Level {
	pub(crate) level: u8,
	/// The share right it claims, in percent: the level times 20.
	pub(crate) target: f64,
	pub(crate) answered: u32,
	pub(crate) right: u32,
	/// None before its first answer.
	pub(crate) rate: Option<f64>,
}

impl Level {
	pub(crate) fn of(level: &Json) -> Level {
		let count = |key: &str| level[key].as_f64().map_or(0, |n| n as u32);
		Level { level: level["level"].as_f64().map_or(0, |n| n as u8), target: level["target"].as_f64().unwrap_or(0.), answered: count("answered"), right: count("right"), rate: level["rate"].as_f64() }
	}
}

/// A question answered at a sure level, and wrong.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SureButWrong {
	pub(crate) chat_id: SharedString,
	pub(crate) tool_call_id: SharedString,
	pub(crate) question: SharedString,
	pub(crate) level: u8,
}

impl SureButWrong {
	pub(crate) fn of(answer: &Json) -> SureButWrong {
		SureButWrong { chat_id: answer["chatId"].shared(), tool_call_id: answer["toolCallId"].shared(), question: answer["question"].shared(), level: answer["level"].as_f64().map_or(0, |n| n as u8) }
	}
}

/// What the teacher wrote about the space after a lesson, and when.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Note {
	pub(crate) text: SharedString,
	pub(crate) at: Option<i64>,
}

impl Note {
	/// The space record's note; none without one or with no words in it.
	pub(crate) fn of(record: &Json) -> Option<Note> {
		let note = &record["note"];
		let words = note["text"].as_str().filter(|words| !words.trim().is_empty())?;
		Some(Note { text: words.to_owned().into(), at: note["at"].date_ms() })
	}
}

/// A notes page of the space, by its name and optional disk path, weakest topic first.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NotePage {
	pub(crate) name: SharedString,
	pub(crate) path: Option<SharedString>,
}

impl NotePage {
	/// The services list a page for each topic, and one note may cover several, so a note already
	/// listed under a weaker topic is not listed again.
	pub(crate) fn list(notes: &Json) -> Vec<NotePage> {
		let mut seen = HashSet::new();
		notes["notes"]
			.items()
			.iter()
			.map(|page| NotePage { name: page["name"].shared(), path: page["path"].opt_shared() })
			.filter(|page| page.path.as_ref().is_none_or(|path| seen.insert(path.clone())))
			.collect()
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn the_parts_read_from_records_shaped_as_the_services_send_them() {
		let path = Path::of(&json!({
			"goal": "backend developer",
			"nextId": "t2",
			"topics": [
				{ "id": "t1", "name": "Git", "covers": "Commits.", "rate": 1.0, "status": "shaky", "answered": 1, "right": 1, "hinted": 0 },
				{ "id": "t2", "name": "HTTP", "rate": null }
			]
		}))
		.unwrap();
		assert_eq!(
			(path.goal.as_ref(), path.next_id.as_deref(), path.topics[0].status, path.topics[0].answered, path.topics[0].right, path.topics[1].status),
			("backend developer", Some("t2"), TopicStatus::Shaky, 1, 1, TopicStatus::Untested)
		);
		assert_eq!(Path::of(&Json::Null), None);
		let level = Level::of(&json!({ "level": 4, "target": 80, "answered": 9, "right": 6, "rate": 0.6667 }));
		assert_eq!((level.level, level.target, level.answered, level.right), (4, 80., 9, 6));
		assert_eq!(Note::of(&json!({ "note": { "text": "Solid on induction.", "at": "2026-11-24T12:00:00.000Z" } })).map(|note| note.text), Some("Solid on induction.".into()));
		assert_eq!(Note::of(&json!({ "note": { "text": "  " } })), None);
		assert_eq!(NotePage::list(&json!({ "notes": [{ "name": "Binary search", "path": "/vault/Binary search.md" }] })), vec![NotePage { name: "Binary search".into(), path: Some("/vault/Binary search.md".into()) }]);
		let answered = Answered::of(&json!({ "answeredAt": "2026-11-24T12:00:00.000Z", "outcome": "wrong", "question": "What is $P(A|B)$?" }));
		assert_eq!((answered.outcome, answered.question.as_ref(), answered.at.is_some()), (Outcome::Wrong, "What is $P(A|B)$?", true));
	}

	#[test]
	fn a_note_that_covers_two_topics_is_one_page() {
		let page = |name: &str, path: Option<&str>| NotePage { name: name.to_owned().into(), path: path.map(|path| path.to_owned().into()) };
		let listed = NotePage::list(&json!({ "notes": [
			{ "name": "Trees", "path": "/vault/Trees.md" },
			{ "name": "Heaps" },
			{ "name": "Trees", "path": "/vault/Trees.md" },
			{ "name": "Trees", "path": "/vault/Biology/Trees.md" },
			{ "name": "Graphs" }
		] }));
		assert_eq!(listed, [page("Trees", Some("/vault/Trees.md")), page("Heaps", None), page("Trees", Some("/vault/Biology/Trees.md")), page("Graphs", None)]);
	}
}
