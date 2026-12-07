//! The [Today] note for a lesson, built from this computer's clock and the lesson's space as it
//! stands now (gs_core's today_note has the text and the append rule).

use gs_base::clock;
use gs_core::contracts::space::due_at;
use gs_core::spaces::today_note::{today_note_text, today_note_to_append, wall_clock, when_label};
use gs_json::{Json, json};

use crate::App;
use crate::graph::progress::{hinted_problems, progress_for};

/// Window within which a deadline with an unfinished session is surfaced in [Today].
const NEAR_DEADLINE_MS: i64 = 2 * 24 * 60 * 60 * 1000;

/// Non-done deadlines due within `NEAR_DEADLINE_MS` that have an unfinished study or homework
/// session, formatted for `gs_core::spaces::today_note::today_note_text`.
fn near_unfinished(app: &App, space_id: &str, now: i64) -> Vec<Json> {
	let Ok(Some(progress)) = progress_for(app, space_id, None) else { return Vec::new() };
	progress["deadlines"]
		.items()
		.iter()
		.filter_map(|d| {
			due_at(d).filter(|due| !d["done"].truthy() && (now..=now + NEAR_DEADLINE_MS).contains(due))?;
			let homework_unfinished = d["continueHomework"].as_str().filter(|_| !d["problems"].as_obj().is_some_and(|p| p.get("done").is_some() && p.get("done") == p.get("total")));
			let chat_id = d["continueStudy"]["chatId"].as_str().or(homework_unfinished)?;
			let title = app.stores.chats.get_chat(chat_id).map(|chat| chat["title"].str_or_empty().to_owned()).unwrap_or_default();
			Some(json!({
				"deadlineName": d["name"].str_or_empty(),
				"when": when_label(d),
				"lessonTitle": title,
			}))
		})
		.collect()
}

/// The space part of the note. Closed spaces show none.
fn note_space(app: &App, space_id: Option<&str>, now: i64) -> Option<Json> {
	let id = space_id.filter(|id| !id.is_empty())?;
	let space = app.stores.spaces.get_space(id)?;
	if space["closed"].truthy() {
		return None;
	}
	let hinted = hinted_problems(app, id);
	let near = near_unfinished(app, id, now);
	Some(json!({ "deadlines": space["deadlines"].as_arr().cloned().unwrap_or_default(), "files": space["files"], "hinted": hinted, "nearUnfinished": near }))
}

/// The note as it stands now, for read_space.
pub(crate) fn current_today_note(app: &App, space_id: Option<&str>) -> String {
	let now = clock::now_ms();
	today_note_text(now, note_space(app, space_id, now).as_ref())
}

/// The note to append before the learner's next message, or None.
pub(crate) fn today_note_for(app: &App, record: &Json) -> Option<Json> {
	let now = clock::now_ms();
	let text = today_note_text(now, note_space(app, record["spaceId"].as_str(), now).as_ref());
	today_note_to_append(record["messages"].items(), &text, &wall_clock(now).day)
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	#[test]
	fn a_lesson_without_a_space_gets_the_date_once_a_day() {
		let root = scratch_dir("today-note");
		let app = test_app(&root);
		let record = json!({ "id": "chat_a", "messages": [] });
		let note = today_note_for(&app, &record).unwrap();
		assert_eq!(note["customType"].as_str(), Some("today-context"));
		assert!(note["content"].as_str().unwrap().starts_with("[Today] "));
		let with_note = json!({ "id": "chat_a", "messages": [note] });
		assert_eq!(today_note_for(&app, &with_note), None);
	}

	#[test]
	fn a_missing_or_unknown_space_adds_nothing_to_the_note() {
		let root = scratch_dir("today-note-space");
		let app = test_app(&root);
		let now = clock::now_ms();
		assert_eq!(note_space(&app, None, now), None);
		assert_eq!(note_space(&app, Some(""), now), None);
		assert_eq!(note_space(&app, Some("cls_gone"), now), None);
		assert_eq!(hinted_problems(&app, "cls_gone"), Vec::<Json>::new());
	}

	#[test]
	fn near_unfinished_lists_non_done_deadlines_due_within_two_days_with_an_unfinished_session() {
		let root = scratch_dir("today-note-near-unfinished");
		let app = test_app(&root);
		let now = clock::now_ms();
		let tomorrow = wall_clock(now + 24 * 60 * 60 * 1000).day;
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Systems" })).unwrap()["id"].str_or_empty().to_owned();
		let near_id = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "Test 2", "kind": "exam", "date": tomorrow })).unwrap()["id"].str_or_empty().to_owned();
		let far_id = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "Final", "kind": "exam", "date": "2099-01-15" })).unwrap()["id"].str_or_empty().to_owned();
		let done_id = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "Quiz 1", "kind": "quiz", "date": tomorrow, "done": true })).unwrap()["id"].str_or_empty().to_owned();

		assert!(near_unfinished(&app, &space_id, now).is_empty(), "no session yet");
		app.stores.chats.create_chat("Study for Test 2", Some("study"), Some(&space_id), Some(&near_id), &[]).unwrap();
		app.stores.chats.create_chat("Study for Final", Some("study"), Some(&space_id), Some(&far_id), &[]).unwrap();
		app.stores.chats.create_chat("Study for Quiz 1", Some("study"), Some(&space_id), Some(&done_id), &[]).unwrap();

		let near = near_unfinished(&app, &space_id, now);
		assert_eq!(near.len(), 1, "{near:?}");
		assert_eq!(near[0]["deadlineName"], json!("Test 2"));
		assert_eq!(near[0]["lessonTitle"], json!("Study for Test 2"));
		let note = current_today_note(&app, Some(&space_id));
		assert!(note.contains("Near deadline with an unfinished session: Test 2"), "{note}");
		assert!(note.contains("\"Study for Test 2\""), "{note}");
	}
}
