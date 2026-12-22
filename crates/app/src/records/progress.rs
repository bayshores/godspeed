//! A space's progress as its Progress page shows it, from the services' progress payload,
//! with the space's note and notes pages read beside it.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_core::mocks::mock::MockState;
use gs_core::study::deadline_plan::status_of;
use gs_core::study::progress::TopicStatus;
use gs_json::Json;

use super::JsonExt;
use super::files::{SpaceFile, parse_space_file};
use super::graph::{GraphData, TopicGraph};
use crate::derive::space_sky::{GraphTopics, graph_topics};
use super::space_study::{Answered, Level, Note, NotePage, Path, SureButWrong};

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SpaceProgress {
	pub(crate) deadlines: Vec<DeadlineProgress>,
	pub(crate) counts: StatusCounts,
	/// How many study files the space has.
	pub(crate) files: usize,
	/// The path's next topic, when the space is on a path.
	pub(crate) next_up: Option<SharedString>,
	/// Earliest study file not yet studied (from `payload["nextUp"]`), for Study's "Next up".
	pub(crate) next_up_file: Option<NextUpFile>,
	/// Newest first.
	pub(crate) lessons: Vec<LessonRow>,
	/// The topics the space's Study page offers to work on next, over the whole space.
	pub(crate) work_on_next: Vec<WorkItem>,
	pub(crate) path: Option<Path>,
	/// The canonical merged topic and fact graph (path merged with Graph topics) used to seed the
	/// unified Space Sky and Knowledge Graph immediately on Frame 0.
	pub(crate) graph_topics: Arc<GraphTopics>,
	/// The five confidence levels, 1 first.
	pub(crate) levels: Vec<Level>,
	pub(crate) sure_but_wrong: Vec<SureButWrong>,
	/// Read from the space's record and its notes folder, not the payload.
	pub(crate) note: Option<Note>,
	pub(crate) notes: Vec<NotePage>,
	/// Number of spaced-repetition review questions currently due in this space (0-3).
	pub(crate) due_reviews: usize,
	/// Mock exams created for this space, newest first.
	pub(crate) made_mocks: Vec<MadeMock>,
	/// True when the learner's notes folder is an Obsidian vault.
	pub(crate) notes_is_obsidian: bool,
	/// Space files read from the space record for the One Window left Files column.
	pub(crate) space_files: Vec<SpaceFile>,
	/// The interview of an old prep saved with no day: its name, until the teacher adds its date.
	pub(crate) waiting_interview: Option<SharedString>,
}

/// Summary of one mock exam belonging to a space for the right-column `Made` list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MadeMock {
	pub(crate) id: SharedString,
	pub(crate) deadline_id: Option<SharedString>,
	pub(crate) n: u32,
	pub(crate) title: SharedString,
	pub(crate) solved: usize,
	pub(crate) total: usize,
	pub(crate) state: MockState,
	/// The teacher's last try at writing or grading it failed.
	pub(crate) failed: bool,
}

impl MadeMock {
	pub(crate) fn from_summaries(summaries: &[Json], deadline_names: &HashMap<&str, &str>, space_name: &str) -> Vec<Self> {
		summaries
			.iter()
			.filter_map(|item| {
				let id = item["id"].opt_shared()?;
				let deadline_id = item["deadlineId"].opt_shared();
				let n = item["n"].as_f64().map_or(1, |v| v.max(1.) as u32);
				let total = item["format"]["questions"].as_f64().map_or(0, |v| v.max(0.) as usize);
				let solved = item["solved"].as_f64().map_or(0, |v| v.max(0.) as usize);
				let state = MockState::parse(item["state"].str_or_empty()).unwrap_or(MockState::Ready);
				let base = deadline_id
					.as_deref()
					.and_then(|did| deadline_names.get(did).copied())
					.filter(|name| !name.is_empty())
					.unwrap_or(if space_name.is_empty() { "Practice" } else { space_name });
				let title = SharedString::from(format!("{base} mock {n}"));
				let failed = item["error"].non_empty().is_some();
				Some(Self { id, deadline_id, n, title, solved, total, state, failed })
			})
			.collect()
	}
}

/// Record extras bundled with `SpaceProgress` from the concurrent space read.
#[derive(Default)]
pub(crate) struct SpaceProgressExtras {
	pub(crate) due_reviews: usize,
	pub(crate) made_mocks: Vec<MadeMock>,
	pub(crate) notes_is_obsidian: bool,
	pub(crate) vault_root: Option<String>,
	pub(crate) space_files: Vec<SpaceFile>,
	pub(crate) waiting_interview: Option<SharedString>,
}

/// Earliest unstudied study file in the space (`payload["nextUp"]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NextUpFile {
	pub(crate) file_id: SharedString,
	pub(crate) display_name: SharedString,
	pub(crate) facts: u32,
}

impl NextUpFile {
	fn from_payload(raw: &Json) -> Option<Self> {
		let obj = raw.as_obj()?;
		let file_id = obj.get("fileId")?.non_empty()?;
		let display_name = obj.get("displayName").and_then(JsonExt::non_empty).unwrap_or(file_id);
		let facts = obj.get("facts").and_then(Json::as_f64).map_or(0, |n| n.max(0.) as u32);
		Some(Self { file_id: SharedString::from(file_id.to_owned()), display_name: SharedString::from(display_name.to_owned()), facts })
	}
}

/// How many of a space's topics are in each status.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct StatusCounts {
	pub(crate) strong: u32,
	pub(crate) shaky: u32,
	pub(crate) weak: u32,
	pub(crate) untested: u32,
}

/// So many of so many: a lesson's steps or problems, a deadline's problems.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Count {
	pub(crate) done: u32,
	pub(crate) total: u32,
}

impl Count {
	fn from(value: &Json) -> Option<Count> {
		let number = |key: &str| value[key].as_f64().map(|n| n as u32);
		Some(Count { done: number("done")?, total: number("total")? })
	}
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LessonRow {
	pub(crate) chat_id: SharedString,
	pub(crate) title: SharedString,
	/// "study", "homework", "teach" and the like.
	pub(crate) kind: SharedString,
	/// When it was last worked in, as the record writes it, so rows sort as today's do.
	pub(crate) updated_at: String,
	pub(crate) unfinished: bool,
	pub(crate) step: Option<Count>,
	pub(crate) problems: Option<Count>,
	/// Where an unfinished lesson stopped, if it stopped on a topic boundary.
	pub(crate) stop_next: Option<SharedString>,
	/// The topic an unfinished lesson is in the middle of, if any.
	pub(crate) in_topic: Option<SharedString>,
	/// Its graded answers, oldest first.
	pub(crate) answers: Vec<Answered>,
	pub(crate) deadline_id: Option<SharedString>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WorkItem {
	pub(crate) topic_id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) status: TopicStatus,
	/// Its right rate, 0 to 1; none before its first answer.
	pub(crate) rate: Option<f64>,
	pub(crate) right: u32,
	pub(crate) hinted: u32,
	pub(crate) answered: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DeadlineProgress {
	pub(crate) id: SharedString,
	/// Its due day, YYYY-MM-DD.
	pub(crate) date: String,
	/// Whole days from today to its day; below 0 once the day has passed.
	pub(crate) days_until: i64,
	pub(crate) done: bool,
	/// It names study files.
	pub(crate) has_files: bool,
	/// How many facts those files gave, one that several of them teach counted once.
	pub(crate) file_facts: usize,
	/// A mock can be opened for it: its unfinished one goes on, or a new one can be written. The
	/// services decide; its page's mock key and Ideas' "Take a mock…" both read this.
	pub(crate) can_take_mock: bool,
	/// Its topics, weakest first, as gs-core's day plan reads them.
	pub(crate) topics: Vec<Json>,
	/// The mean right rate of its topics; none with no topics.
	pub(crate) ready: Option<f64>,
	pub(crate) problems: Option<Count>,
	/// An unfinished Study session, and when it stopped if it did.
	pub(crate) continue_study: Option<Option<i64>>,
	/// The chat id of that unfinished Study session, when present.
	pub(crate) continue_study_chat_id: Option<SharedString>,
	/// The chat id of the latest unfinished homework session for this deadline, when present.
	pub(crate) continue_homework: Option<SharedString>,
	/// Where that session is: the topic it goes on with, or the one it is in the middle of.
	pub(crate) continue_next: Option<SharedString>,
	pub(crate) continue_in: Option<SharedString>,
	/// Its Study session reached its end today.
	pub(crate) study_ended_today: bool,
	pub(crate) work_on_next: Vec<WorkItem>,
}

impl DeadlineProgress {
	/// Its topics' statuses, weakest first.
	pub(crate) fn statuses(&self) -> Vec<TopicStatus> {
		self.topics.iter().map(status_of).collect()
	}
}

/// Each "Work on next" item, with its rate and counts from the space's `topics`.
fn work_items(items: &Json, topics: &Json) -> Vec<WorkItem> {
	let topic_of = |id: &str| topics.items().iter().find(|topic| topic["id"].as_str() == Some(id));
	let count = |topic: Option<&Json>, key: &str| topic.and_then(|t| t[key].as_f64()).map_or(0, |n| n.max(0.) as u32);
	items
		.items()
		.iter()
		.map(|item| {
			let id = item["topicId"].str_or_empty();
			let found = topic_of(id);
			WorkItem {
				topic_id: id.to_owned().into(),
				name: item["name"].shared(),
				status: item["status"].as_str().and_then(TopicStatus::parse).unwrap_or(TopicStatus::Untested),
				rate: found.and_then(|t| t["rate"].as_f64()),
				right: count(found, "right"),
				hinted: count(found, "hinted"),
				answered: count(found, "answered"),
			}
		})
		.collect()
}

impl SpaceProgress {
	pub(crate) fn from_payload(payload: &Json) -> SpaceProgress {
		let counts = &payload["overall"]["counts"];
		let count = |key: &str| counts[key].as_f64().map_or(0, |n| n as u32);
		let raw_path = &payload["path"];
		let next_id = raw_path["nextId"].as_str();
		let next_up = raw_path["topics"].items().iter().find(|topic| next_id.is_some() && topic["id"].as_str() == next_id).map(|topic| topic["name"].shared());
		let path = Path::of(raw_path);
		let graph_topics = Arc::new(graph_topics(path.as_ref(), TopicGraph::of(payload)));
		let next_up_file = NextUpFile::from_payload(&payload["nextUp"]);
		let topics = &payload["topics"];
		let raw_files = payload["files"].items();
		let space_files = raw_files
			.iter()
			.filter(|f| f["id"].non_empty().is_some() && f["name"].non_empty().is_some())
			.map(parse_space_file)
			.collect();
		SpaceProgress {
			deadlines: payload["deadlines"].items().iter().map(|deadline| DeadlineProgress::from_payload(deadline, topics)).collect(),
			counts: StatusCounts { strong: count("strong"), shaky: count("shaky"), weak: count("weak"), untested: count("untested") },
			files: raw_files.len(),
			next_up,
			next_up_file,
			lessons: payload["lessons"].items().iter().map(LessonRow::from_payload).collect(),
			work_on_next: work_items(&payload["overall"]["workOnNext"], topics),
			path,
			graph_topics,
			levels: payload["calibration"]["levels"].items().iter().map(Level::of).collect(),
			sure_but_wrong: payload["calibration"]["sureButWrong"].items().iter().map(SureButWrong::of).collect(),
			note: None,
			notes: Vec::new(),
			due_reviews: 0,
			made_mocks: Vec::new(),
			notes_is_obsidian: false,
			space_files,
			waiting_interview: None,
		}
	}

	/// With the note of `record`, the space's line in the space list, the pages of its `notes`
	/// folder listing, and its concurrent `extras` (mocks, files, an interview with no date).
	pub(crate) fn with_record(self, record: Option<&Json>, notes: Option<&Json>, extras: SpaceProgressExtras) -> SpaceProgress {
		let space_files = if extras.space_files.is_empty() { self.space_files } else { extras.space_files };
		let mut notes = notes.map(NotePage::list).unwrap_or_default();
		if let Some(root) = extras.vault_root.as_deref() {
			for page in &mut notes {
				if let Some(rel) = page.path.as_deref() {
					page.path = crate::records::files_ops::resolve_vault_note_path(rel, Some(root));
				}
			}
		}
		SpaceProgress {
			note: record.and_then(Note::of),
			notes,
			due_reviews: extras.due_reviews,
			made_mocks: extras.made_mocks,
			notes_is_obsidian: extras.notes_is_obsidian,
			space_files,
			waiting_interview: extras.waiting_interview,
			..self
		}
	}
	/// Builds an immediate Frame-0 `GraphData` seed for `space_id` from the merged `graph_topics`.
	pub(crate) fn seed_graph_data(&self, space_id: SharedString) -> GraphData {
		GraphData {
			scope: Some(space_id),
			grouping: false,
			min_facts_for_topics: gs_core::graph::topics::MIN_FACTS_FOR_TOPICS,
			topics: self.graph_topics.graph.topics.clone(),
			topic_links: self.graph_topics.graph.links.clone(),
			facts: self.graph_topics.graph.facts.clone(),
			path_topics: self.graph_topics.path_topics.clone(),
			..GraphData::default()
		}
	}
}

impl LessonRow {
	/// Its blocks are its problems, else the steps of its plan; none with neither.
	pub(crate) fn blocks(&self) -> Option<Count> {
		self.problems.or(self.step).filter(|blocks| blocks.total > 0)
	}

	fn from_payload(lesson: &Json) -> LessonRow {
		LessonRow {
			chat_id: lesson["chatId"].shared(),
			title: lesson["title"].shared(),
			kind: lesson["kind"].shared(),
			updated_at: lesson["updatedAt"].str_or_empty().to_owned(),
			unfinished: lesson["unfinished"].as_bool() == Some(true),
			step: Count::from(&lesson["step"]),
			problems: Count::from(&lesson["problems"]),
			stop_next: lesson["stop"]["next"].opt_shared(),
			in_topic: lesson["inTopic"].opt_shared(),
			answers: lesson["answers"].items().iter().map(Answered::of).collect(),
			deadline_id: lesson["deadlineId"].as_str().map(|id| id.to_owned().into()),
		}
	}
}

impl DeadlineProgress {
	fn from_payload(deadline: &Json, topics: &Json) -> DeadlineProgress {
		let study = &deadline["continueStudy"];
		DeadlineProgress {
			id: deadline["id"].shared(),
			date: deadline["date"].str_or_empty().to_owned(),
			days_until: deadline["daysUntil"].as_f64().map_or(0, |n| n as i64),
			done: deadline["done"].as_bool() == Some(true),
			has_files: !deadline["files"].items().is_empty(),
			file_facts: deadline["fileFacts"].as_f64().map_or(0, |n| n as usize),
			can_take_mock: deadline["canTakeMock"].as_bool() == Some(true),
			topics: deadline["topics"].items().to_vec(),
			ready: deadline["ready"].as_f64(),
			problems: Count::from(&deadline["problems"]),
			continue_study: study.as_obj().map(|_| study["stop"]["at"].date_ms()),
			continue_study_chat_id: study["chatId"].opt_shared(),
			continue_homework: deadline["continueHomework"].opt_shared(),
			continue_next: study["stop"]["next"].opt_shared(),
			continue_in: study["inTopic"].opt_shared(),
			study_ended_today: deadline["studyEndedToday"].as_bool() == Some(true),
			work_on_next: work_items(&deadline["workOnNext"], topics),
		}
	}
}

#[cfg(test)]
mod tests {
	use gs_base::time;
	use gs_json::json;

	use super::*;

	#[test]
	fn a_payload_keeps_its_counts_files_next_topic_and_each_deadlines_session() {
		let payload = json!({
			"overall": { "counts": { "strong": 9, "shaky": 3, "weak": 0, "untested": 6 }, "workOnNext": [{ "topicId": "t1", "name": "Sets", "status": "weak", "reason": "weak" }] },
			"topics": [{ "id": "t1", "rate": 0.25 }],
			"files": [{ "id": "f1" }, { "id": "f2" }],
			"path": { "goal": "Vectors first", "nextId": "t2", "topics": [{ "id": "t1", "name": "Sets" }, { "id": "t2", "name": "Vectors" }] },
			"deadlines": [
				{ "id": "dl_1", "date": "2026-12-01", "daysUntil": 3, "files": [{ "id": "f1" }], "fileFacts": 12, "ready": 0.4, "topics": [{ "id": "a", "rate": 0.2, "status": "weak" }, { "id": "b", "rate": 1.0, "status": "shaky" }], "continueStudy": { "chatId": "c", "stop": { "at": "2026-11-26T12:00:00.000Z", "next": "Bayes" } } },
				{ "id": "dl_2", "date": "2026-12-03", "studyEndedToday": true, "problems": { "done": 2, "total": 7 }, "continueStudy": { "chatId": "d", "inTopic": "Trees" } }
			],
			"lessons": [{ "chatId": "c", "title": "Recursion", "kind": "study", "updatedAt": "2026-11-26T12:00:00.000Z", "unfinished": true, "step": { "done": 2, "total": 5 }, "answers": [{ "answeredAt": "2026-11-26T11:00:00.000Z" }], "deadlineId": "dl_1" }]
		});
		let progress = SpaceProgress::from_payload(&payload);
		assert_eq!(progress.counts, StatusCounts { strong: 9, shaky: 3, weak: 0, untested: 6 });
		assert_eq!((progress.files, progress.next_up.as_deref()), (2, Some("Vectors")));
		let [first, second] = progress.deadlines.as_slice() else { panic!("two deadlines") };
		assert_eq!((first.continue_study, first.continue_next.as_deref(), first.days_until, first.has_files, first.file_facts, first.ready), (Some(time::parse_date("2026-11-26T12:00:00.000Z")), Some("Bayes"), 3, true, 12, Some(0.4)));
		assert_eq!(first.statuses(), [TopicStatus::Weak, TopicStatus::Shaky], "a topic right only once is shaky, whatever its rate");
		assert_eq!((first.topics.len(), second.continue_study, second.continue_in.as_deref(), second.study_ended_today), (2, Some(None), Some("Trees"), true));
		assert_eq!(second.problems, Some(Count { done: 2, total: 7 }));
		assert_eq!(progress.work_on_next, vec![WorkItem { topic_id: "t1".into(), name: "Sets".into(), status: TopicStatus::Weak, rate: Some(0.25), right: 0, hinted: 0, answered: 0 }]);
		let lesson = &progress.lessons[0];
		assert_eq!((lesson.unfinished, lesson.step, lesson.answers.len(), lesson.deadline_id.as_deref()), (true, Some(Count { done: 2, total: 5 }), 1, Some("dl_1")));
	}

	#[test]
	fn an_empty_payload_reads_as_nothing_yet() {
		assert_eq!(SpaceProgress::from_payload(&json!({})), SpaceProgress::default());
	}

	#[test]
	fn made_mocks_parse_their_summaries() {
		let mut names = HashMap::new();
		names.insert("dl_mid", "Midterm 2");
		let mocks = MadeMock::from_summaries(
			&[
				json!({ "id": "m1", "deadlineId": "dl_mid", "n": 1, "state": "graded", "solved": 6, "format": { "questions": 8 } }),
				json!({ "id": "m2", "n": 2, "state": "running", "format": { "questions": 5 } }),
			],
			&names,
			"Probability",
		);
		assert_eq!(mocks.len(), 2);
		assert_eq!((mocks[0].title.as_ref(), mocks[0].solved, mocks[0].total, mocks[0].state), ("Midterm 2 mock 1", 6, 8, MockState::Graded));
		assert_eq!((mocks[1].title.as_ref(), mocks[1].deadline_id.as_deref(), mocks[1].state), ("Probability mock 2", None, MockState::Running));
	}
}
