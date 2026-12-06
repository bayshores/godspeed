//! Questions from earlier in a Study lesson: the next one to show, his answer and his skip.
//! godspeed asks them by itself and the window grades them, so none wakes the agent. An answer is
//! written to the lesson at once, even while a turn runs, and reaches the agent as one
//! [From earlier] line with his next input. A skip stores nothing: skipped questions are kept in
//! memory until the sitting ends. The open question is the next pick, so a reload shows the same
//! one.

use std::collections::HashSet;

use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_base::{clock, time};
use gs_core::contracts::chat::ChatKind;
use gs_core::messages::role::is_custom;
use gs_core::messages::input_events::stamped_quiz_answer;
use gs_core::messages::lesson_markers::new_review_marker;
use gs_core::study::kept::kept_for;
use gs_core::study::review::{ReviewSitting, ReviewSpace, item_key, pick_reviews, review_window_open, teaching_topics};
use gs_core::study::topic_end::{SITTING_GAP_MS, sitting_start};
use gs_json::{Json, json};

use super::turn_liveness::is_turn_running;
use crate::App;
use crate::app::agent_actions::record_answer;
use crate::graph::progress::{progress_for, space_order_for, space_reviews};

/// The questions from earlier skipped in a lesson's sitting, and when the last one was.
pub(crate) struct Skips {
	keys: HashSet<String>,
	at: i64,
}

/// What a request about a question from earlier got.
#[derive(Debug, PartialEq)]
pub enum ReviewReply {
	/// The question to show now (`{of, nodeId, topic, quiz}`), or none.
	Next(Option<Json>),
	/// The answer was written, or the skip noted.
	Done,
	UnknownLesson,
	/// The question named is not one this sitting may ask any more.
	NotOpen,
	/// The answer is not a graded quiz answer with a pick, or I don't know.
	NotAnAnswer,
}

fn times(record: &Json) -> Vec<f64> {
	record["messages"].items().iter().filter_map(|m| m["timestamp"].as_f64()).collect()
}

/// The questions skipped in this sitting; ones from an ended sitting are forgotten.
fn skipped(app: &App, chat_id: &str, record: &Json, now: i64) -> HashSet<String> {
	let mut skips = app.turns.review_skips.lock();
	let newest = times(record).into_iter().fold(f64::NEG_INFINITY, f64::max);
	let ended = skips.get(chat_id).is_some_and(|s| (now as f64) - newest.max(s.at as f64) >= SITTING_GAP_MS);
	if ended {
		skips.remove(chat_id);
	}
	skips.get(chat_id).map(|s| s.keys.clone()).unwrap_or_default()
}

/// The open question from earlier in a Study lesson of a space: the next pick for this sitting,
/// whether or not the window may show one now.
fn open_question(app: &App, chat_id: &str, record: &Json) -> Result<Option<Json>, String> {
	Ok(sitting_picks(app, chat_id, record)?.into_iter().next())
}

/// The question from earlier `of` names while it is still one this sitting may ask. The one on
/// screen may have moved down the picks since it was served (a skip forgotten, a topic stopped,
/// midnight), and is still his to answer, skip or ask about.
pub(crate) fn askable(app: &App, chat_id: &str, record: &Json, of: &Json) -> Result<Option<Json>, String> {
	Ok(sitting_picks(app, chat_id, record)?.into_iter().find(|q| item_key(&q["of"]) == item_key(of)))
}

/// Namespaces a No-space lesson's node id by its chat id so generic plan slugs (`n1`, `n2`) from
/// unrelated unspaced lessons never collide in review scheduling.
fn scoped_node(chat_id: &str, node_id: &str) -> String {
	format!("{chat_id}\u{0}{node_id}")
}

fn raw_node(scoped: &str) -> &str {
	scoped.split_once('\u{0}').map_or(scoped, |(_, raw)| raw)
}

fn with_scoped_node(item: &Json, chat_id: &str) -> Json {
	let mut copy = item.clone();
	if let Some(node) = item["nodeId"].as_str().filter(|id| !id.is_empty())
		&& let Some(obj) = copy.as_obj_mut()
	{
		obj.insert("nodeId", scoped_node(chat_id, node));
	}
	copy
}

/// The questions from earlier this sitting may ask, the next one first. Works for grouped graph
/// topics, Path topics (`pth_...`), and "No space" Study lessons alike.
fn sitting_picks(app: &App, chat_id: &str, record: &Json) -> Result<Vec<Json>, String> {
	if ChatKind::of(record) != ChatKind::Study {
		return Ok(Vec::new());
	}
	let scope = record["spaceId"].as_str();
	let Some(progress) = progress_for(app, scope, None)? else { return Ok(Vec::new()) };
	let order = space_order_for(app, scope, &progress);
	let rank = |t: &Json| t["members"].items().iter().filter_map(|m| m.as_str().and_then(|id| order.get(id))).min().copied().unwrap_or(usize::MAX);
	let mut topics: Vec<Json> = progress["topics"].as_arr().cloned().unwrap_or_default();
	topics.sort_by_key(rank);
	let mut seen: HashSet<String> = topics.iter().filter_map(|t| t["id"].as_str().map(str::to_owned)).collect();
	for path_topic in progress["path"]["topics"].items() {
		if let Some(id) = path_topic["id"].as_str()
			&& seen.insert(id.to_owned())
		{
			topics.push(json!({ "id": id, "name": path_topic["name"] }));
		}
	}
	let reviews = space_reviews(app, scope);
	let skipped = skipped(app, chat_id, record, clock::now_ms());
	if scope.is_none() {
		let items: Vec<Json> = reviews.items.iter().map(|i| with_scoped_node(i, i["of"]["chatId"].str_or_empty())).collect();
		let answers: Vec<Json> = reviews.answers.iter().map(|a| with_scoped_node(a, a["chatId"].str_or_empty())).collect();
		let outcomes: Vec<Json> = reviews.outcomes.iter().map(|o| with_scoped_node(o, o["chatId"].str_or_empty())).collect();
		let teaching: HashSet<String> = teaching_topics(record).into_iter().map(|n| scoped_node(chat_id, &n)).collect();
		for item in &reviews.items {
			let Some(node_id) = item["nodeId"].as_str().filter(|id| !id.is_empty()) else { continue };
			let cid = item["of"]["chatId"].str_or_empty();
			let key = scoped_node(cid, node_id);
			if !seen.insert(key.clone()) {
				continue;
			}
			let title = app
				.stores
				.chats
				.get_chat(cid)
				.and_then(|c| c["tree"]["nodes"].items().iter().find(|n| n["id"].as_str() == Some(node_id)).and_then(|n| n["title"].as_str().map(str::to_owned)))
				.unwrap_or_else(|| node_id.to_owned());
			topics.push(json!({ "id": key, "name": title }));
		}
		let space = ReviewSpace {
			today: progress["today"].str_or_empty(),
			topics: &topics,
			links: progress["topicLinks"].items(),
			deadlines: progress["deadlines"].items(),
			answers: &answers,
			outcomes: &outcomes,
			items: &items,
		};
		let mut picks = pick_reviews(&space, &ReviewSitting { teaching: &teaching, deadline_id: record["deadlineId"].as_str(), skipped: &skipped });
		for pick in &mut picks {
			if let Some(node) = pick["nodeId"].as_str().map(|s| raw_node(s).to_owned())
				&& let Some(obj) = pick.as_obj_mut()
			{
				obj.insert("nodeId", node);
			}
		}
		return Ok(picks);
	}
	let teaching = teaching_topics(record);
	let space = ReviewSpace {
		today: progress["today"].str_or_empty(),
		topics: &topics,
		links: progress["topicLinks"].items(),
		deadlines: progress["deadlines"].items(),
		answers: &reviews.answers,
		outcomes: &reviews.outcomes,
		items: &reviews.items,
	};
	Ok(pick_reviews(&space, &ReviewSitting { teaching: &teaching, deadline_id: record["deadlineId"].as_str(), skipped: &skipped }))
}

/// The question from earlier to show now: the one he asked the teacher about in this sitting
/// while it is still askable, since the agent was told it stays open; otherwise one only in the
/// sitting's first wait while the teacher reads or writes or no agent is picked, with nothing
/// else open.
pub fn next_review(app: &App, chat_id: &str) -> Result<ReviewReply, String> {
	let Some(record) = app.stores.chats.get_chat(chat_id) else { return Ok(ReviewReply::UnknownLesson) };
	let now = clock::now_ms();
	if let Some(of) = asked_this_sitting(&record, now)
		&& let Some(question) = askable(app, chat_id, &record, of)?
	{
		return Ok(ReviewReply::Next(Some(question)));
	}
	let busy = is_turn_running(app, chat_id);
	if !review_window_open(&record, now, busy) {
		return Ok(ReviewReply::Next(None));
	}
	Ok(ReviewReply::Next(open_question(app, chat_id, &record)?))
}

/// The question from earlier he last asked the teacher about in this sitting. Once answered or
/// skipped it is no longer askable.
fn asked_this_sitting(record: &Json, now: i64) -> Option<&Json> {
	let start = sitting_start(&times(record), now as f64);
	let sitting = record["messages"].items().iter().rev().take_while(|m| m["timestamp"].as_f64().is_some_and(|t| t >= start));
	sitting.filter(|m| is_custom(m, "app-note")).map(|m| &m["details"]["reviewOf"]).find(|of| of.as_obj().is_some())
}

/// His answer to a question from earlier still askable, as the window graded it: written as a
/// `review` marker with the server's clock, the start of his sitting and the sentence he kept on
/// its topic that was shown longest ago (`kept`, when there is one), and counted in the activity
/// feed like any quiz answer of the lesson. Err: the lesson could not be saved.
pub fn answer_review(app: &App, chat_id: &str, of: &Json, answer: &Json) -> Result<ReviewReply, String> {
	let graded = answer["dontKnow"].truthy() || answer["correct"].as_bool().is_some();
	let Some(stamped) = stamped_quiz_answer(answer).filter(|_| graded && !answer["dismissed"].truthy()) else { return Ok(ReviewReply::NotAnAnswer) };
	let record = {
		let _guard = app.locks.lock(LockKey::Chat(chat_id));
		let Some(record) = app.stores.chats.get_chat(chat_id) else { return Ok(ReviewReply::UnknownLesson) };
		let Some(question) = askable(app, chat_id, &record, of)? else { return Ok(ReviewReply::NotOpen) };
		let mut details = question;
		let space = space_reviews(app, record["spaceId"].as_str());
		let kept = kept_for(details["nodeId"].str_or_empty(), &space.kept, &space.comebacks).cloned();
		if let Some(d) = details.as_obj_mut() {
			d.insert("answer", stamped);
			d.insert("sitting", time::iso(sitting_start(&times(&record), clock::now_ms() as f64) as i64));
			if let Some(kept) = kept {
				d.insert("kept", kept);
			}
		}
		let mut messages = record["messages"].as_arr().cloned().unwrap_or_default();
		messages.push(new_review_marker(details));
		app.stores.chats.save_messages(chat_id, &messages)?;
		record
	};
	record_answer(app, &record, answer);
	if let Some(space_id) = record["spaceId"].as_str() {
		crate::vault::reviewed(app, space_id);
	}
	app.events.emit(EventKind::RecordChanged, json!({ "chatId": chat_id }));
	Ok(ReviewReply::Done)
}

/// Skip question on a question from earlier still askable: nothing is stored, and the next pick
/// passes it by until the sitting ends.
pub fn skip_review(app: &App, chat_id: &str, of: &Json) -> Result<ReviewReply, String> {
	let Some(record) = app.stores.chats.get_chat(chat_id) else { return Ok(ReviewReply::UnknownLesson) };
	if askable(app, chat_id, &record, of)?.is_none() {
		return Ok(ReviewReply::NotOpen);
	}
	let now = clock::now_ms();
	let mut skips = app.turns.review_skips.lock();
	let entry = skips.entry(chat_id.to_owned()).or_insert_with(|| Skips { keys: HashSet::new(), at: now });
	entry.keys.insert(item_key(of));
	entry.at = now;
	Ok(ReviewReply::Done)
}
