//! A space's progress as Home shows it, from the services' progress payload.

use gpui_kit::SharedString;
use gs_base::time;
use gs_json::Json;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SpaceProgress {
	pub(crate) deadlines: Vec<DeadlineProgress>,
	pub(crate) counts: StatusCounts,
	/// How many study files the space has.
	pub(crate) files: usize,
	/// The path's next topic, when the space is on a path.
	pub(crate) next_up: Option<SharedString>,
}

/// How many of a space's topics are in each status.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct StatusCounts {
	pub(crate) strong: u32,
	pub(crate) shaky: u32,
	pub(crate) weak: u32,
	pub(crate) untested: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DeadlineProgress {
	pub(crate) id: SharedString,
	/// Its due day, YYYY-MM-DD.
	pub(crate) date: String,
	/// Its topics as gs-core's day plan reads them.
	pub(crate) topics: Vec<Json>,
	/// An unfinished Study session, and when it stopped if it did.
	pub(crate) continue_study: Option<Option<i64>>,
	/// Its Study session reached its end today.
	pub(crate) study_ended_today: bool,
}

impl SpaceProgress {
	pub(crate) fn from_payload(payload: &Json) -> SpaceProgress {
		let counts = &payload["overall"]["counts"];
		let count = |key: &str| counts[key].as_f64().map_or(0, |n| n as u32);
		let path = &payload["path"];
		let next_id = path["nextId"].as_str();
		let next_up = path["topics"].items().iter().find(|topic| next_id.is_some() && topic["id"].as_str() == next_id).map(|topic| SharedString::from(topic["name"].str_or_empty().to_owned()));
		SpaceProgress {
			deadlines: payload["deadlines"].items().iter().map(DeadlineProgress::from_payload).collect(),
			counts: StatusCounts { strong: count("strong"), shaky: count("shaky"), weak: count("weak"), untested: count("untested") },
			files: payload["files"].items().len(),
			next_up,
		}
	}
}

impl DeadlineProgress {
	fn from_payload(deadline: &Json) -> DeadlineProgress {
		let study = &deadline["continueStudy"];
		DeadlineProgress {
			id: deadline["id"].str_or_empty().to_owned().into(),
			date: deadline["date"].str_or_empty().to_owned(),
			topics: deadline["topics"].items().to_vec(),
			continue_study: study.as_obj().map(|_| study["stop"]["at"].as_str().and_then(time::parse_date)),
			study_ended_today: deadline["studyEndedToday"].as_bool() == Some(true),
		}
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn a_payload_keeps_its_counts_files_next_topic_and_each_deadlines_session() {
		let payload = json!({
			"overall": { "counts": { "strong": 9, "shaky": 3, "weak": 0, "untested": 6 } },
			"files": [{ "id": "f1" }, { "id": "f2" }],
			"path": { "goal": "Vectors first", "nextId": "t2", "topics": [{ "id": "t1", "name": "Sets" }, { "id": "t2", "name": "Vectors" }] },
			"deadlines": [
				{ "id": "dl_1", "date": "2026-12-01", "topics": [{ "id": "a", "rate": 0.2 }], "continueStudy": { "chatId": "c", "stop": { "at": "2026-11-26T12:00:00.000Z", "next": "Bayes" } } },
				{ "id": "dl_2", "date": "2026-12-03", "studyEndedToday": true }
			]
		});
		let progress = SpaceProgress::from_payload(&payload);
		assert_eq!(progress.counts, StatusCounts { strong: 9, shaky: 3, weak: 0, untested: 6 });
		assert_eq!((progress.files, progress.next_up.as_deref()), (2, Some("Vectors")));
		assert_eq!(progress.deadlines[0].continue_study, Some(time::parse_date("2026-11-26T12:00:00.000Z")));
		assert_eq!((progress.deadlines[0].topics.len(), progress.deadlines[1].continue_study, progress.deadlines[1].study_ended_today), (1, None, true));
	}

	#[test]
	fn an_empty_payload_reads_as_nothing_yet() {
		assert_eq!(SpaceProgress::from_payload(&json!({})), SpaceProgress::default());
	}
}
