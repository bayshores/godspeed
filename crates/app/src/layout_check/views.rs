//! The feeds the layout check draws, built from records shaped as the services send them, with
//! days counted from `now` so the week always holds them.

use std::collections::HashMap;

use gpui_kit::SharedString;
use gs_base::time::{DAY_MS, HOUR_MS, iso};
use gs_core::spaces::agent_folder::FolderAgent;
use gs_core::spaces::space_gaps::Gap;
use gs_core::spaces::today_note::local_day;
use gs_json::{Json, json};
use gs_services::app::agent_models::Model;

use crate::derive::search::LessonSummary;
use crate::records::Read;
use crate::records::agent_models::AgentModels;
use crate::records::deadlines::Deadlines;
use crate::records::feed::Snapshot;
use crate::records::progress::SpaceProgress;
use crate::records::spaces::Space;
use crate::sound::SoundSettings;

/// The name the owner gave the teacher.
const TEACHER: &str = "Quigley";

/// Claude Code's model list as fixtures show it in lessons and Ask: its own default row plus two
/// models, one with effort levels and one without.
pub(crate) fn sample_agent_models() -> AgentModels {
	AgentModels {
		agent: Some(FolderAgent::Claude),
		models: vec![
			Model { id: "default".into(), name: "Default (Opus 5.5)".into(), default: true, efforts: ["low", "medium", "high"].map(str::to_owned).to_vec(), default_effort: None },
			Model { id: "sonnet".into(), name: "Sonnet".into(), default: false, efforts: ["low", "medium", "high"].map(str::to_owned).to_vec(), default_effort: None },
			Model { id: "haiku".into(), name: "Haiku".into(), default: false, efforts: Vec::new(), default_effort: None },
		],
		default_model: None,
		default_effort: None,
	}
}

fn spaces(now: i64) -> Vec<Space> {
	let summaries = [
		json!({ "id": "spc_prob", "name": "Introduction to probability and statistical inference", "color": 3 }),
		json!({ "id": "spc_span", "name": "Spanish", "color": 6 }),
		json!({ "id": "spc_lin", "name": "Linear algebra", "color": 1 }),
	];
	let mut spaces: Vec<Space> = summaries.iter().map(Space::from_summary).collect();
	// The probability space's folder brought two files since yesterday.
	spaces[0].found = vec![iso(now - DAY_MS), iso(now - HOUR_MS)];
	spaces
}

/// A lesson with `answers` answers given `days` days ago and the step it is on, if unfinished.
fn lesson(id: &str, title: &str, now: i64, days: &[i64], step: Option<(u32, u32)>) -> Json {
	let answers: Vec<Json> = days.iter().map(|ago| json!({ "answeredAt": iso(now - ago * DAY_MS) })).collect();
	let mut lesson = json!({ "chatId": id, "title": title, "kind": "study", "updatedAt": iso(now - HOUR_MS), "answers": answers });
	if let (Some((done, total)), Some(fields)) = (step, lesson.as_obj_mut()) {
		fields.insert("unfinished", true);
		fields.insert("step", json!({ "done": done, "total": total }));
	}
	lesson
}

fn progress(spaces: [(&str, Read<SpaceProgress>); 3], no_space: Read<SpaceProgress>) -> (HashMap<SharedString, Read<SpaceProgress>>, Read<SpaceProgress>) {
	(spaces.into_iter().map(|(id, read)| (id.into(), read)).collect(), no_space)
}

/// Home with data: three spaces (one with a name too long for its row and new files, one with no
/// files on a path, one whose progress failed), a late deadline, one due today, one done today,
/// one stopped yesterday, one with no day, a missing one's outline, and unfinished lessons.
pub(crate) fn with_data(now: i64) -> Snapshot {
	let day = |offset: i64| local_day(now + offset * DAY_MS);
	let open = [
		json!({ "id": "dl_ps4", "spaceId": "spc_prob", "spaceName": "Introduction to probability", "name": "Problem set 4", "kind": "homework", "date": day(-2) }),
		json!({ "id": "dl_quiz", "spaceId": "spc_span", "spaceName": "Spanish", "name": "Quiz 3", "kind": "quiz", "date": day(0), "time": "23:59" }),
		json!({ "id": "dl_mid", "spaceId": "spc_prob", "spaceName": "Introduction to probability", "name": "Midterm 2 on conditional probability and Bayes' rule", "kind": "exam", "date": day(3) }),
		json!({ "id": "dl_final", "spaceId": "spc_lin", "spaceName": "Linear algebra", "name": "Final project", "kind": "project", "date": day(12) }),
	];
	let done = [json!({ "id": "dl_lab", "spaceId": "spc_span", "spaceName": "Spanish", "name": "Lab 2", "kind": "homework", "date": day(1), "done": true, "doneAt": iso(now) })];
	let gap = Gap {
		space_id: "spc_prob".to_owned(),
		key: "spc_prob:dl_ps4:5".to_owned(),
		title: "Homework in probability this week?".to_owned(),
		line: "It came every week. None is on record after Problem set 4.".to_owned(),
		kind: Some("homework".to_owned()),
		day: Some(day(5)),
		name: Some("Problem set 5".to_owned()),
		label: Some("Problem set 5?".to_owned()),
		answer: "None this week".to_owned(),
		close: false,
		agent_line: String::new(),
	};
	let probability = json!({
		"overall": { "counts": { "strong": 9, "shaky": 3, "weak": 2, "untested": 4 }, "workOnNext": [{ "topicId": "t_bayes", "name": "Bayes' rule", "status": "weak" }] },
		"topics": [{ "id": "t_bayes", "rate": 0.3 }],
		"files": [{}, {}, {}],
		"deadlines": [{ "id": "dl_mid", "date": day(3), "daysUntil": 3, "canTakeMock": true, "ready": 0.4, "topics": [{ "id": "t_bayes", "name": "Bayes' rule", "rate": 0.3 }, { "id": "t_cond", "name": "Conditional probability", "rate": 0.9 }], "continueStudy": { "stop": { "at": format!("{}T18:00", day(-1)), "next": "Bayes' rule" } } }],
		"lessons": [lesson("chat_trees", "Recursion trees", now, &[0, 1, 3], Some((2, 5)))],
	});
	let spanish = json!({ "overall": { "counts": {} }, "files": [], "path": { "nextId": "t_pret", "topics": [{ "id": "t_pret", "name": "Preterite verbs" }] } });
	let no_space = json!({ "lessons": [lesson("chat_loose", "Logarithms", now, &[0, 5], None)] });
	let (progress, no_space) = progress(
		[
			("spc_prob", Read::Ready(SpaceProgress::from_payload(&probability))),
			("spc_span", Read::Ready(SpaceProgress::from_payload(&spanish))),
			("spc_lin", Read::Failed("the record could not be read".to_owned())),
		],
		Read::Ready(SpaceProgress::from_payload(&no_space)),
	);
	let lessons = vec![
		LessonSummary { id: "chat_trees".into(), title: "Recursion trees".into(), space_id: Some("spc_prob".into()), updated_at: iso(now - HOUR_MS).into(), folder: None },
		LessonSummary { id: "chat_bayes".into(), title: "Bayes' rule with a medical test".into(), space_id: Some("spc_prob".into()), updated_at: iso(now - DAY_MS).into(), folder: None },
		LessonSummary { id: "chat_pret".into(), title: "Preterite and imperfect verbs".into(), space_id: Some("spc_span".into()), updated_at: iso(now - 2 * DAY_MS).into(), folder: None },
		LessonSummary { id: "chat_eig".into(), title: "Eigenvalues and eigenvectors".into(), space_id: Some("spc_lin".into()), updated_at: iso(now - 3 * DAY_MS).into(), folder: None },
		LessonSummary { id: "chat_loose".into(), title: "Logarithms".into(), space_id: None, updated_at: iso(now - 5 * DAY_MS).into(), folder: None },
		LessonSummary { id: "talk_syllabus".into(), title: "Check Probability syllabus".into(), space_id: Some("spc_prob".into()), updated_at: iso(now - 6 * DAY_MS).into(), folder: None },
	];
	Snapshot {
		spaces: Read::Ready(spaces(now)),
		deadlines: Read::Ready(Deadlines::from_lists(&open, &done, &[gap])),
		progress,
		no_space,
		teacher: Read::Ready(TEACHER.into()),
		sounds: SoundSettings::default(),
		lessons: Read::Ready(lessons),
		models: sample_agent_models(),
	}
}

/// A new learner: no space, no deadline, nothing studied.
pub(crate) fn new_learner() -> Snapshot {
	let empty = || Read::Ready(SpaceProgress::default());
	Snapshot {
		spaces: Read::Ready(Vec::new()),
		deadlines: Read::Ready(Deadlines::default()),
		progress: HashMap::new(),
		no_space: empty(),
		teacher: Read::Ready(TEACHER.into()),
		sounds: SoundSettings::default(),
		lessons: Read::Ready(Vec::new()),
		models: AgentModels::default(),
	}
}

/// Spaces with files and lessons, and no deadline or outline in any of them.
pub(crate) fn no_deadlines(now: i64) -> Snapshot {
	let mut data = with_data(now);
	data.deadlines = Read::Ready(Deadlines::default());
	data.progress.insert("spc_lin".into(), Read::Ready(SpaceProgress::from_payload(&json!({ "overall": { "counts": { "strong": 2, "untested": 3 } }, "files": [{}] }))));
	data
}

/// The spaces and the deadlines could not be read.
pub(crate) fn failed() -> Snapshot {
	let why = || "the folder could not be read".to_owned();
	Snapshot {
		spaces: Read::Failed(why()),
		deadlines: Read::Failed(why()),
		progress: HashMap::new(),
		no_space: Read::Failed(why()),
		teacher: Read::Ready(TEACHER.into()),
		sounds: SoundSettings::default(),
		lessons: Read::Failed(why()),
		models: AgentModels::default(),
	}
}

/// Every record above is one the services could send.
#[test]
fn the_records_read_as_home_needs_them() {
	let data = with_data(gs_base::clock::now_ms());
	let deadlines = data.deadlines.ready().map(|deadlines| deadlines.open.iter().map(|deadline| deadline.due_ms.is_some()).collect::<Vec<_>>());
	assert_eq!(deadlines, Some(vec![true, true, true, true]));
	assert!(data.deadlines.ready().is_some_and(|lists| lists.done_today.len() == 1 && lists.outlines.len() == 1));
	let stopped = data.progress.get(&SharedString::from("spc_prob")).and_then(Read::ready).map(|progress| progress.deadlines.iter().map(|deadline| deadline.continue_study).collect::<Vec<_>>());
	assert!(stopped.is_some_and(|stops| matches!(stops.as_slice(), [Some(Some(_))])));
}
