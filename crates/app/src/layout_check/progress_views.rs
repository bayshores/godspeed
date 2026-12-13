//! The feeds the layout check draws a space's Progress page from: the shared feed with the
//! probability space given a full record (deadlines, lessons over many days, facts, confidence, a
//! path, the teacher's note, notes pages and a lecture file), and the sparse forms of the linear
//! algebra space: no fact studied, no topic yet, and a new space with nothing in it.

use gpui_kit::SharedString;
use gs_base::time::{DAY_MS, HOUR_MS, iso};
use gs_core::spaces::today_note::local_day;
use gs_json::{Json, json};

use super::views::with_data;
use crate::records::Read;
use crate::records::deadlines::Deadline;
use crate::records::feed::Snapshot;
use crate::records::files::parse_space_file;
use crate::records::progress::{SpaceProgress, SpaceProgressExtras};

/// The probability space, with everything its Progress page shows.
pub(super) const FULL: &str = "spc_prob";
/// The space the sparse forms are drawn in, which has one deadline in the shared feed.
pub(super) const SPARSE: &str = "spc_lin";
/// The space on a path, with no files, in the feed with no deadlines.
pub(super) const ON_A_PATH: &str = "spc_span";

/// Steps back by `offset_ms` without crossing local midnight into the previous calendar day.
fn same_day_earlier(ts: i64, offset_ms: i64) -> i64 {
	let earlier = ts - offset_ms;
	if local_day(earlier) == local_day(ts) { earlier } else { ts }
}

/// A finished lesson worked in `ago` days back, with an answer for each letter of `outcomes`:
/// right, hinted, wrong, or "I don't know".
fn finished(id: &str, title: &str, now: i64, ago: i64, outcomes: &str) -> Json {
	let at = now - ago * DAY_MS;
	let answers: Vec<Json> = outcomes
		.chars()
		.enumerate()
		.map(|(at_idx, letter)| {
			let outcome = match letter {
				'r' => "right",
				'h' => "hinted",
				'w' => "wrong",
				_ => "dontKnow",
			};
			json!({ "answeredAt": iso(at), "outcome": outcome, "question": format!("Question {} of {title}: what does $P(A \\mid B)$ mean here?", at_idx + 1) })
		})
		.collect();
	json!({ "chatId": id, "title": title, "kind": "study", "updatedAt": iso(same_day_earlier(at, HOUR_MS)), "answers": answers })
}

fn unfinished(id: &str, title: &str, now: i64, kind: &str, blocks: (&str, u32, u32)) -> Json {
	let (key, done, total) = blocks;
	let mut lesson = json!({ "chatId": id, "title": title, "kind": kind, "updatedAt": iso(same_day_earlier(now, 2 * HOUR_MS)), "unfinished": true, "answers": [] });
	if let Some(fields) = lesson.as_obj_mut() {
		fields.insert(key, json!({ "done": done, "total": total }));
	}
	lesson
}

/// 140 facts: some answered with each kind of record, some studied and not answered, the rest
/// not studied.
fn facts() -> Vec<Json> {
	let runs = ["w", "wr", "rw", "rrw", "rrr", "rh", "rrrr", "wwr"];
	(0..140)
		.map(|at| {
			let answers: Vec<Json> = if at < 70 { runs[at % runs.len()].chars().map(|letter| json!({ "outcome": if letter == 'r' { "right" } else if letter == 'h' { "hinted" } else { "wrong" } })).collect() } else { Vec::new() };
			json!({ "id": format!("f{at}"), "name": format!("Fact {at}: the probability of an event given another"), "inLessons": at < 100, "answers": answers })
		})
		.collect()
}

fn full(now: i64) -> SpaceProgress {
	let day = |offset: i64| local_day(now + offset * DAY_MS);
	let topic = |id: &str, name: &str, rate: f64| json!({ "id": id, "name": name, "rate": rate });
	let mid_topics = [topic("t_bayes", "Bayes' rule", 0.3), topic("t_tree", "Probability trees", 0.5), topic("t_ind", "Independence", 0.65), topic("t_cond", "Conditional probability", 0.9), topic("t_var", "Variance", 0.2)];
	let mut lessons = vec![unfinished("chat_trees", "Recursion trees and the law of total probability", now, "study", ("step", 2, 5)), unfinished("chat_ps4", "Problem set 4", now, "homework", ("problems", 1, 4))];
	lessons.push(finished("chat_a", "Conditional probability warm-up", now, 0, "rrwrhrr"));
	lessons.push(finished("chat_b", "Bayes' rule with a medical test", now, 0, "rwd"));
	lessons.push(finished("chat_c", "Independence of two events", now, 1, "rrrrwrrrrrrwrrrrrrrr"));
	lessons.push(finished("chat_d", "Counting with trees", now, 3, "rr"));
	lessons.extend((0..11).map(|at| finished(&format!("chat_old{at}"), &format!("Review {}", at + 1), now, 20 + at, "rw")));
	let path = json!({ "goal": "the midterm", "nextId": "p3", "topics": [
		{ "id": "p1", "name": "Sample spaces", "rate": 0.9 }, { "id": "p2", "name": "Counting", "rate": 0.88 },
		{ "id": "p3", "name": "Conditional probability", "covers": "Probability of an event when another has happened.", "rate": 0.5 },
		{ "id": "p4", "name": "Bayes' rule", "rate": 0.3 }, { "id": "p5", "name": "Independence" }, { "id": "p6", "name": "Random variables" }, { "id": "p7", "name": "Variance" },
	] });
	let level = |level: u32, answered: u32, right: u32| json!({ "level": level, "target": level * 20, "answered": answered, "right": right, "rate": (answered > 0).then(|| f64::from(right) / f64::from(answered)) });
	let payload = json!({
		"overall": { "counts": { "strong": 9, "shaky": 3, "weak": 2, "untested": 4 }, "workOnNext": [{ "topicId": "t_bayes", "name": "Bayes' rule", "status": "weak" }] },
		"topics": [{ "id": "t_bayes", "rate": 0.3 }],
		"files": [{}, {}, {}],
		"deadlines": [
			{ "id": "dl_mid", "date": day(3), "daysUntil": 3, "canTakeMock": true, "ready": 0.4, "topics": mid_topics, "continueStudy": { "stop": { "at": format!("{}T18:00", day(-1)), "next": "Bayes' rule" } } },
			{ "id": "dl_quiz4", "date": day(6), "daysUntil": 6, "canTakeMock": true, "ready": 0.6, "topics": [topic("t_var", "Variance", 0.2), topic("t_ind", "Independence", 0.65)] },
			{ "id": "dl_ps4", "date": day(-2), "daysUntil": -2, "problems": { "done": 2, "total": 7 } },
		],
		"lessons": lessons,
		"facts": facts(),
		"calibration": { "levels": [level(1, 3, 1), level(2, 4, 2), level(3, 8, 5), level(4, 9, 6), level(5, 6, 4)], "sureButWrong": [
			{ "question": "Is $P(A \\mid B) = P(B \\mid A)$ in general?", "level": 5 },
			{ "question": "Two fair dice: is a sum of 7 independent of the first die showing 3?", "level": 4 },
		] },
		"path": path,
	});
	let record = json!({ "note": { "text": "You're solid on conditional probability. Bayes' rule still slips when the base rate is small, so we start there next time.", "at": iso(now - 2 * DAY_MS) } });
	let notes = json!({ "notes": [
		{ "name": "Bayes' rule" }, { "name": "Probability trees" }, { "name": "Independence" }, { "name": "Variance" },
		{ "name": "Counting" }, { "name": "Sample spaces" }, { "name": "Random variables" }, { "name": "Expectation" },
	] });
	let lecture = parse_space_file(&json!({
		"id": "f_l4", "name": "Lecture 04: Bayes' rule.pdf", "relPath": "Lecture 04: Bayes' rule.pdf",
		"kind": "lecture", "origin": "folder", "status": "ready", "addedAt": iso(now - 3 * DAY_MS)
	}));
	SpaceProgress::from_payload(&payload).with_record(Some(&record), Some(&notes), SpaceProgressExtras { due_reviews: 2, space_files: vec![lecture], ..Default::default() })
}

/// The shared feed with the probability space's full record, and a quiz after its midterm, so "Next"
/// has somewhere to go.
pub(super) fn progress_full(now: i64) -> Snapshot {
	let mut data = with_data(now);
	data.progress.insert(FULL.into(), Read::Ready(full(now)));
	if let Read::Ready(lists) = &mut data.deadlines {
		let quiz = json!({ "id": "dl_quiz4", "spaceId": FULL, "spaceName": "Introduction to probability", "name": "Quiz 4", "kind": "quiz", "date": local_day(now + 6 * DAY_MS), "time": "09:00" });
		lists.open.push(Deadline::from_record(&quiz));
	}
	data
}

/// The full feed with three more readings due in the probability space: six deadlines, so its page
/// shows three rows under the nearest and "2 more".
pub(super) fn many_deadlines(now: i64) -> Snapshot {
	let mut data = progress_full(now);
	if let Read::Ready(lists) = &mut data.deadlines {
		for (at, days) in [(1, 9), (2, 12), (3, 15)] {
			let reading = json!({ "id": format!("dl_reading{at}"), "spaceId": FULL, "spaceName": "Introduction to probability", "name": format!("Reading {at}"), "kind": "quiz", "date": local_day(now + days * DAY_MS) });
			lists.open.push(Deadline::from_record(&reading));
		}
	}
	data
}

/// The full feed with the linear algebra space holding the same record as the probability space,
/// so both pages are long and have confidence bars. The teacher's card stands in the probability
/// space's corner only, and no late deadline asks in either, so a switch changes the page's room.
pub(super) fn two_full_one_card(now: i64) -> Snapshot {
	let mut data = progress_full(now);
	data.progress.insert(SPARSE.into(), Read::Ready(full(now)));
	if let Read::Ready(lists) = &mut data.deadlines {
		lists.overdue_asked = lists.open.iter().map(|deadline| deadline.id.clone()).collect();
	}
	data
}

/// The two full spaces with no teacher's card in the corner, so both pages rest in the same room.
pub(super) fn two_full(now: i64) -> Snapshot {
	let mut data = two_full_one_card(now);
	if let Read::Ready(lists) = &mut data.deadlines {
		lists.gaps.clear();
	}
	data
}

/// The shared feed with the linear algebra space's `progress` and its deadline taken away.
fn sparse(now: i64, progress: SpaceProgress) -> Snapshot {
	let mut data = with_data(now);
	data.progress.insert(SharedString::from(SPARSE), Read::Ready(progress));
	if let Read::Ready(lists) = &mut data.deadlines {
		lists.open.retain(|deadline| deadline.space_id != SPARSE);
	}
	data
}

/// Files read into topics and facts, and not one fact studied: no lesson, no deadline, no path.
pub(super) fn no_facts_studied(now: i64) -> Snapshot {
	let facts: Vec<Json> = (0..36).map(|at| json!({ "id": format!("f{at}"), "name": format!("Fact {at}"), "inLessons": false, "answers": [] })).collect();
	let payload = json!({ "overall": { "counts": { "untested": 6 }, "workOnNext": [{ "topicId": "t_eig", "name": "Eigenvalues and eigenvectors", "status": "untested" }] }, "files": [{}, {}], "facts": facts });
	sparse(now, SpaceProgress::from_payload(&payload))
}

/// Files still being read: no topic, no fact, no lesson, no deadline, no path.
pub(super) fn no_topics(now: i64) -> Snapshot {
	sparse(now, SpaceProgress::from_payload(&json!({ "overall": { "counts": {} }, "files": [{}] })))
}

/// A space made a moment ago: no chat, file, lesson or deadline.
pub(super) fn new_space(now: i64) -> Snapshot {
	let mut data = sparse(now, SpaceProgress::default());
	if let Read::Ready(chats) = &mut data.lessons {
		chats.retain(|chat| chat.space_id.as_deref() != Some(SPARSE));
	}
	data
}

/// A space whose deadlines are all past, with no path.
pub(super) fn all_past(now: i64) -> Snapshot {
	let payload = json!({
		"overall": { "counts": { "strong": 4, "shaky": 2 } },
		"files": [{}],
		"deadlines": [{ "id": "dl_old", "date": local_day(now - 5 * DAY_MS), "daysUntil": -5 }],
	});
	sparse(now, SpaceProgress::from_payload(&payload))
}
