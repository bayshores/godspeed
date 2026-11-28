//! The feeds the layout check draws, built from records shaped as the services send them, with
//! days counted from `now` so the week always holds them.

use gpui_kit::SharedString;
use gs_base::time::DAY_MS;
use gs_core::spaces::today_note::local_day;
use gs_json::json;

use crate::records::Read;
use crate::records::deadlines::Deadlines;
use crate::records::feed::Snapshot;
use crate::records::progress::SpaceProgress;
use crate::records::spaces::Space;

/// The name the owner gave the teacher.
const TEACHER: &str = "Quigley";

/// Home with data: three spaces (one with a name too long for its row, one with no files on a
/// path, one whose progress failed), a late deadline, one due today, one stopped yesterday, and
/// one with no day.
pub(crate) fn with_data(now: i64) -> Snapshot {
	let day = |offset: i64| local_day(now + offset * DAY_MS);
	let spaces = [
		json!({ "id": "spc_prob", "name": "Introduction to probability and statistical inference", "color": 3 }),
		json!({ "id": "spc_span", "name": "Spanish", "color": 6 }),
		json!({ "id": "spc_lin", "name": "Linear algebra", "color": 1 }),
	];
	let open = [
		json!({ "id": "dl_ps4", "spaceId": "spc_prob", "name": "Problem set 4", "kind": "homework", "date": day(-2) }),
		json!({ "id": "dl_quiz", "spaceId": "spc_span", "name": "Quiz 3", "kind": "quiz", "date": day(0) }),
		json!({ "id": "dl_mid", "spaceId": "spc_prob", "name": "Midterm 2 on conditional probability and Bayes' rule", "kind": "exam", "date": day(3) }),
		json!({ "id": "dl_final", "spaceId": "spc_lin", "name": "Final project", "kind": "project" }),
	];
	let probability = json!({
		"overall": { "counts": { "strong": 9, "shaky": 3, "weak": 2, "untested": 4 } },
		"files": [{}, {}, {}],
		"deadlines": [{ "id": "dl_mid", "date": day(3), "topics": [], "continueStudy": { "stop": { "at": format!("{}T18:00", day(-1)) } } }],
	});
	let spanish = json!({ "overall": { "counts": {} }, "files": [], "path": { "nextId": "t_pret", "topics": [{ "id": "t_pret", "name": "Preterite verbs" }] } });
	Snapshot {
		spaces: Read::Ready(spaces.iter().map(Space::from_summary).collect()),
		deadlines: Read::Ready(Deadlines::from_open(&open)),
		progress: [
			("spc_prob", Read::Ready(SpaceProgress::from_payload(&probability))),
			("spc_span", Read::Ready(SpaceProgress::from_payload(&spanish))),
			("spc_lin", Read::Failed("the record could not be read".to_owned())),
		]
		.into_iter()
		.map(|(id, read)| (id.into(), read))
		.collect(),
		teacher: Read::Ready(TEACHER.into()),
	}
}

/// The spaces and the deadlines could not be read.
pub(crate) fn failed() -> Snapshot {
	let why = || "the folder could not be read".to_owned();
	Snapshot { spaces: Read::Failed(why()), deadlines: Read::Failed(why()), progress: Default::default(), teacher: Read::Ready(TEACHER.into()) }
}

/// Every record above is one the services could send.
#[test]
fn the_records_read_as_home_needs_them() {
	let data = with_data(gs_base::clock::now_ms());
	let deadlines = data.deadlines.ready().map(|deadlines| deadlines.open.iter().map(|deadline| deadline.due_ms.is_some()).collect::<Vec<_>>());
	assert_eq!(deadlines, Some(vec![true, true, true, false]));
	let stopped = data.progress.get(&SharedString::from("spc_prob")).and_then(Read::ready).map(|progress| progress.deadlines.iter().map(|deadline| deadline.continue_study).collect::<Vec<_>>());
	assert!(stopped.is_some_and(|stops| matches!(stops.as_slice(), [Some(Some(_))])));
}
