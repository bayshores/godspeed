//! Questions from earlier in a Study lesson: the next one to show, his answer and his skip.
//! godspeed asks them by itself and the window grades them, so none wakes the agent. An answer is
//! written to the lesson at once, even while a turn runs, and reaches the agent as one
//! [From earlier] line with his next input. A skip stores nothing: skipped questions are kept in
//! memory until the sitting ends. The open question is the next pick, so a reload shows the same
//! one.

use std::collections::{HashMap, HashSet};

use gs_base::events::EventKind;
use gs_base::locks::LockKey;
use gs_base::{clock, time};
use gs_core::contracts::chat::ChatKind;
use gs_core::messages::role::is_custom;
use gs_core::messages::input_events::stamped_quiz_answer;
use gs_core::messages::lesson_markers::{QUICK_CHECK, new_review_marker};
use gs_core::session::plan::plan_running_now;
use gs_core::study::kept::kept_for;
use gs_core::study::progress::graph_topics_of;
use gs_core::study::review::{ReviewSitting, ReviewSpace, item_key, pick_reviews, review_window_open, teaching_topics};
use gs_core::study::topic_end::sitting_start;
use gs_json::{Json, json};
use gs_store::chats::ChatStore;

use super::active_turns::is_turn_running;
use crate::App;
use crate::app::agent_actions::record_answer;
use crate::graph::progress::{SpaceReviews, progress_for, space_order_for, space_reviews};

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

/// The questions skipped in a lesson and not forgotten yet.
fn skipped(app: &App, chat_id: &str) -> HashSet<String> {
	app.turns.review_skips.lock().get(chat_id).map(|s| s.keys.clone()).unwrap_or_default()
}

/// Forgets a lesson's skips once the sitting of the last one is over, also when he has written
/// again since.
fn forget_ended_skips(app: &App, chat_id: &str, record: &Json, now: i64) {
	let mut skips = app.turns.review_skips.lock();
	let ended = skips.get(chat_id).is_some_and(|s| {
		let skipped_at = s.at as f64;
		let mut events = times(record);
		events.push(skipped_at);
		sitting_start(&events, now as f64) > skipped_at
	});
	if ended {
		skips.remove(chat_id);
	}
}

/// The open question from earlier in a Study lesson of a space: the next pick for this sitting,
/// whether or not the window may show one now.
fn open_question(app: &App, chat_id: &str, record: &Json) -> Result<Option<Json>, String> {
	Ok(sitting_picks(app, chat_id, record)?.into_iter().next())
}

/// The question from earlier `of` names while it is still one this sitting may ask. The one on
/// screen may have moved down the picks since it was served (a topic stopped, midnight), and is
/// still his to answer, skip or ask about. The skips of an ended sitting are not forgotten here:
/// a skipped question that came back could take the place of the one on screen.
pub(crate) fn askable(app: &App, chat_id: &str, record: &Json, of: &Json) -> Result<Option<Json>, String> {
	Ok(sitting_picks(app, chat_id, record)?.into_iter().find(|q| item_key(&q["of"]) == item_key(of)))
}

/// Namespaces a No-space lesson's node id by its chat id so generic plan slugs (`n1`, `n2`) from
/// unrelated unspaced lessons never collide in review scheduling.
fn scoped_node(chat_id: &str, node_id: &str) -> String {
	format!("{chat_id}\u{0}{node_id}")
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
	if ChatKind::of(record) != ChatKind::Chat {
		return Ok(Vec::new());
	}
	let scope = record["spaceId"].as_str();
	let skipped = skipped(app, chat_id);
	let teaching = if scope.is_none() {
		teaching_topics(record).into_iter().map(|n| scoped_node(chat_id, &n)).collect()
	} else {
		teaching_topics(record)
	};
	scope_picks_with(app, scope, &teaching, record["deadlineId"].as_str(), &skipped).map(|(picks, _)| picks)
}

/// Shared due-review picker for a space (`Some(id)`) or No-space (`None`), also returning the
/// `SpaceReviews` snapshot so callers avoid scanning lessons a second time.
fn scope_picks_with(
	app: &App,
	scope: Option<&str>,
	teaching: &HashSet<String>,
	deadline_id: Option<&str>,
	skipped: &HashSet<String>,
) -> Result<(Vec<Json>, SpaceReviews), String> {
	let Some(progress) = progress_for(app, scope, None)? else { return Ok((Vec::new(), SpaceReviews::default())) };
	let order = space_order_for(app, scope, &progress);
	let rank = |t: &Json| t["members"].items().iter().filter_map(|m| m.as_str().and_then(|id| order.get(id))).min().copied().unwrap_or(usize::MAX);
	let mut topics: Vec<Json> = progress["topics"].as_arr().cloned().unwrap_or_default();
	topics.sort_by_key(rank);
	let graph_topics = graph_topics_of(&progress["path"]);
	let mut seen: HashSet<String> = topics.iter().filter_map(|t| t["id"].as_str().map(str::to_owned)).collect();
	for path_topic in progress["path"]["topics"].items() {
		if let Some(id) = path_topic["id"].as_str().filter(|id| !graph_topics.contains_key(id))
			&& seen.insert(id.to_owned())
		{
			topics.push(json!({ "id": id, "name": path_topic["name"] }));
		}
	}
	let reviews = space_reviews(app, scope);
	// The schedule names a topic by one id; a pick keeps the one its lesson used, which its marker
	// and its kept sentences go by.
	let asked_under: HashMap<String, Json> = reviews.items.iter().map(|i| (item_key(&i["of"]), i["nodeId"].clone())).collect();
	let with_asked_node = |mut pick: Json| {
		if let Some(node) = asked_under.get(&item_key(&pick["of"]))
			&& let Some(obj) = pick.as_obj_mut()
		{
			obj.insert("nodeId", node.clone());
		}
		pick
	};
	let reviews = reviews.on_graph_topics(app, scope, &progress)?;
	let teaching = &reviews.with_topics_of(teaching, &progress);
	if scope.is_none() {
		let items: Vec<Json> = reviews.items.iter().map(|i| with_scoped_node(i, i["of"]["chatId"].str_or_empty())).collect();
		let answers: Vec<Json> = reviews.answers.iter().map(|a| with_scoped_node(a, a["chatId"].str_or_empty())).collect();
		let outcomes: Vec<Json> = reviews.outcomes.iter().map(|o| with_scoped_node(o, o["chatId"].str_or_empty())).collect();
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
		let picks = pick_reviews(&space, &ReviewSitting { teaching, deadline_id, skipped });
		return Ok((picks.into_iter().map(with_asked_node).collect(), reviews));
	}
	let space = ReviewSpace {
		today: progress["today"].str_or_empty(),
		topics: &topics,
		links: progress["topicLinks"].items(),
		deadlines: progress["deadlines"].items(),
		answers: &reviews.answers,
		outcomes: &reviews.outcomes,
		items: &reviews.items,
	};
	let picks = pick_reviews(&space, &ReviewSitting { teaching, deadline_id, skipped });
	Ok((picks.into_iter().map(with_asked_node).collect(), reviews))
}

/// Due spaced-repetition review questions (at most 3 per day) for a space or No-space, for inline
/// Quick check chips on Study and Progress.
pub fn due_reviews_for(app: &App, scope: Option<&str>) -> Result<Vec<Json>, String> {
	let empty = HashSet::new();
	scope_picks_with(app, scope, &empty, None, &empty).map(|(picks, _)| picks)
}

/// Shared save path for graded review answers from both in-lesson `answer_review` and inline
/// Study `answer_quick_review`. `save` is `save_messages` for an answer given in the lesson and
/// `save_messages_quietly` for one given outside it.
fn write_review_answer(
	app: &App,
	chat_id: &str,
	answer: &Json,
	save: fn(&ChatStore, &str, &[Json]) -> Result<(), String>,
	resolve: impl FnOnce(&Json) -> Result<Option<(Json, String, SpaceReviews)>, String>,
) -> Result<ReviewReply, String> {
	let graded = answer["dontKnow"].truthy() || answer["correct"].as_bool().is_some();
	let Some(stamped) = stamped_quiz_answer(answer).filter(|_| graded && !answer["dismissed"].truthy()) else { return Ok(ReviewReply::NotAnAnswer) };
	let record = {
		let _guard = app.locks.lock(LockKey::Chat(chat_id));
		let Some(record) = app.stores.chats.get_chat(chat_id) else { return Ok(ReviewReply::UnknownLesson) };
		let Some((mut details, sitting, reviews)) = resolve(&record)? else { return Ok(ReviewReply::NotOpen) };
		let kept = kept_for(details["nodeId"].str_or_empty(), &reviews.kept, &reviews.comebacks).cloned();
		if let Some(d) = details.as_obj_mut() {
			d.insert("answer", stamped);
			d.insert("sitting", sitting);
			if let Some(kept) = kept {
				d.insert("kept", kept);
			}
		}
		let mut messages = record["messages"].as_arr().cloned().unwrap_or_default();
		messages.push(new_review_marker(details));
		save(&app.stores.chats, chat_id, &messages)?;
		record
	};
	record_answer(app, &record, answer);
	if let Some(space_id) = record["spaceId"].as_str() {
		crate::vault::refresh_keys_again(app, space_id);
	}
	app.events.emit(EventKind::RecordChanged, json!({ "chatId": chat_id }));
	Ok(ReviewReply::Done)
}

/// Saves a graded answer from an inline Quick check card onto the review item's source lesson,
/// updating FSRS memory stability, activity, and vault notes with one source of truth.
pub fn answer_quick_review(app: &App, scope: Option<&str>, of: &Json, answer: &Json) -> Result<ReviewReply, String> {
	let target_chat_id = of["chatId"].str_or_empty();
	if target_chat_id.is_empty() {
		return Ok(ReviewReply::UnknownLesson);
	}
	write_review_answer(app, target_chat_id, answer, ChatStore::save_messages_quietly, |record| {
		if record["spaceId"].as_str() != scope {
			return Ok(None);
		}
		let empty = HashSet::new();
		let (picks, reviews) = scope_picks_with(app, scope, &empty, None, &empty)?;
		let Some(mut question) = picks.into_iter().find(|q| item_key(&q["of"]) == item_key(of)) else {
			return Ok(None);
		};
		if let Some(details) = question.as_obj_mut() {
			details.insert(QUICK_CHECK, true);
		}
		Ok(Some((question, time::iso(clock::now_ms()), reviews)))
	})
}

/// The question from earlier to show now: the one he asked the teacher about in this sitting
/// while it is still askable, since the agent was told it stays open; otherwise one only in the
/// sitting's first wait while the teacher reads or writes or no agent is picked, with nothing
/// else open.
pub fn next_review(app: &App, chat_id: &str) -> Result<ReviewReply, String> {
	let Some(record) = app.stores.chats.get_chat(chat_id) else { return Ok(ReviewReply::UnknownLesson) };
	let now = clock::now_ms();
	forget_ended_skips(app, chat_id, &record, now);
	if !plan_running_now(&record) && !skipped(app, chat_id).is_empty() {
		return Ok(ReviewReply::Next(None));
	}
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
	write_review_answer(app, chat_id, answer, ChatStore::save_messages, |record| {
		let Some(question) = askable(app, chat_id, record, of)? else { return Ok(None) };
		let reviews = space_reviews(app, record["spaceId"].as_str());
		let sitting = time::iso(sitting_start(&times(record), clock::now_ms() as f64) as i64);
		Ok(Some((question, sitting, reviews)))
	})
}

/// Skip question on a question from earlier still askable: nothing is stored, and the next pick
/// passes it by until the sitting ends.
pub fn skip_review(app: &App, chat_id: &str, of: &Json) -> Result<ReviewReply, String> {
	let Some(record) = app.stores.chats.get_chat(chat_id) else { return Ok(ReviewReply::UnknownLesson) };
	if askable(app, chat_id, &record, of)?.is_none() {
		return Ok(ReviewReply::NotOpen);
	}
	let now = clock::now_ms();
	// A new skip would otherwise carry the skips of an ended sitting into this one.
	forget_ended_skips(app, chat_id, &record, now);
	let mut skips = app.turns.review_skips.lock();
	let entry = skips.entry(chat_id.to_owned()).or_insert_with(|| Skips { keys: HashSet::new(), at: now });
	entry.keys.insert(item_key(of));
	entry.at = now;
	Ok(ReviewReply::Done)
}

#[cfg(test)]
mod tests {
	use gs_store::graph::Ledger;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	#[test]
	fn quick_review_reads_due_items_and_saves_answer_onto_source_lesson() {
		let root = scratch_dir("quick-review");
		let app = test_app(&root);
		let space_id = app
			.stores
			.spaces
			.create_space(&json!({
				"name": "Algorithms",
				"path": { "goal": "interviews", "topics": [{ "id": "pth_dp", "name": "Dynamic programming", "covers": "Memoization and tabulation." }] }
			}))
			.unwrap()["id"]
			.str_or_empty()
			.to_owned();
		let chat = app.stores.chats.create_chat("Study: DP", None, Some(&space_id), None, &[]).unwrap();
		let chat_id = chat["id"].str_or_empty().to_owned();
		let old_day = "2020-01-01T12:00:00.000Z";
		let messages = vec![
			json!({
				"role": "assistant", "id": "m1", "timestamp": 1,
				"content": [{
					"type": "toolCall", "id": "q1", "name": "quiz",
					"arguments": {
						"type": "check", "nodeId": "pth_dp", "standalone": true,
						"question": "What does memoization cache?",
						"options": [{ "label": "Subproblem results" }, { "label": "Loop counters" }],
						"correctAnswer": "Subproblem results",
						"explanation": "Memoization stores computed subproblem outputs."
					}
				}]
			}),
			json!({
				"role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "isError": false, "timestamp": 2,
				"details": { "kind": "quiz", "correct": true, "answeredAt": old_day, "answers": [{ "index": 1, "label": "Subproblem results" }] }
			}),
		];
		app.stores.chats.save_messages(&chat_id, &messages).unwrap();

		let due = due_reviews_for(&app, Some(&space_id)).unwrap();
		assert_eq!(due.len(), 1);
		assert_eq!(due[0]["nodeId"], json!("pth_dp"));
		assert_eq!(due[0]["topic"], json!("Dynamic programming"));

		let reply = answer_quick_review(
			&app,
			Some(&space_id),
			&due[0]["of"],
			&json!({ "kind": "quiz", "correct": true, "answers": [{ "index": 1, "label": "Subproblem results" }] }),
		)
		.unwrap();
		assert_eq!(reply, ReviewReply::Done);
		let after = due_reviews_for(&app, Some(&space_id)).unwrap();
		assert!(after.is_empty(), "answered topic is no longer due today");
		let saved = app.stores.chats.get_chat(&chat_id).unwrap();
		let marker = saved["messages"].items().last().unwrap();
		assert_eq!(marker["customType"], json!("review"));
		assert_eq!(marker["details"][QUICK_CHECK], json!(true), "the lesson's chat never asked, so it shows no card");
	}

	/// A lesson of the space last worked in at `at`, with one standalone question on `node`
	/// answered right then; its id.
	fn lesson_with_question(app: &App, space_id: &str, node: &str, at: &str) -> String {
		let messages = json!([
			{ "role": "assistant", "id": "m1", "timestamp": 1, "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": {
				"type": "check", "nodeId": node, "standalone": true, "question": "What is a commit?",
				"options": [{ "label": "A snapshot" }, { "label": "A folder" }], "correctAnswer": "A snapshot", "explanation": "It records every file."
			} }] },
			{ "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "isError": false, "timestamp": 2,
				"details": { "kind": "quiz", "correct": true, "answeredAt": at, "answers": [{ "index": 1, "label": "A snapshot" }] } },
		]);
		app.stores.chats.import_talk_chat("Git", at, &json!({ "spaceId": space_id, "messages": messages })).unwrap()["id"].str_or_empty().to_owned()
	}

	fn space_with_git_path(app: &App) -> String {
		let path = json!({ "goal": "backend", "topics": [{ "id": "pth_git", "name": "Git", "covers": "Commits." }] });
		app.stores.spaces.create_space(&json!({ "name": "Backend", "path": path })).unwrap()["id"].str_or_empty().to_owned()
	}

	fn right_answer() -> Json {
		json!({ "kind": "quiz", "correct": true, "answers": [{ "index": 1, "label": "A snapshot" }] })
	}

	#[test]
	fn a_path_topic_and_the_graph_topic_of_its_name_share_one_schedule() {
		let root = scratch_dir("review-path-and-graph");
		let app = test_app(&root);
		let space_id = space_with_git_path(&app);
		let scope = Some(space_id.as_str());
		let fact = json!({ "id": "n_git", "name": "Commits", "statement": "A commit is a snapshot.", "aliases": [], "createdAt": "t", "provenance": [] });
		app.stores.graphs.append(scope, Ledger::Nodes, &fact).unwrap();
		app.stores.graphs.append(scope, Ledger::Topics, &json!({ "at": "t", "topics": [{ "id": "tpc_git", "name": "git", "members": ["n_git"] }] })).unwrap();
		let on_path = lesson_with_question(&app, &space_id, "pth_git", "2020-01-01T12:00:00.000Z");
		lesson_with_question(&app, &space_id, "tpc_git", "2020-01-05T12:00:00.000Z");

		let due = due_reviews_for(&app, scope).unwrap();
		assert_eq!(due.len(), 1, "one topic is asked once: {due:?}");
		assert_eq!(due[0]["of"]["chatId"].as_str(), Some(on_path.as_str()), "the question shown longest ago");
		assert_eq!(due[0]["nodeId"], json!("pth_git"), "under the id its lesson used");

		assert_eq!(answer_quick_review(&app, scope, &due[0]["of"], &right_answer()).unwrap(), ReviewReply::Done);
		assert_eq!(due_reviews_for(&app, scope).unwrap(), Vec::<Json>::new(), "the other id is not due either");
	}

	/// Adds one fact for each of `ids`, all made at the quiz of `lesson_with_question`.
	fn add_facts(app: &App, scope: Option<&str>, chat_id: &str, ids: &[&str]) {
		for id in ids {
			let fact = json!({ "id": id, "name": id, "statement": id, "aliases": [], "createdAt": "t", "provenance": [{ "chatId": chat_id, "messageId": "m1" }] });
			app.stores.graphs.append(scope, Ledger::Nodes, &fact).unwrap();
		}
	}

	/// Saves a grouping of the space's facts, which replaces the one before: `(id, name, facts)`.
	fn group_facts(app: &App, scope: Option<&str>, topics: &[(&str, &str, &[&str])]) {
		let topics: Json = topics.iter().map(|(id, name, members)| json!({ "id": id, "name": name, "members": members.iter().copied().collect::<Json>() })).collect();
		app.stores.graphs.append(scope, Ledger::Topics, &json!({ "at": "t", "topics": topics })).unwrap();
	}

	#[test]
	fn a_topic_merged_into_another_comes_back_under_the_one_with_most_of_its_facts() {
		let root = scratch_dir("review-merged-topic");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Statistics" })).unwrap()["id"].str_or_empty().to_owned();
		let scope = Some(space_id.as_str());
		let lesson = lesson_with_question(&app, &space_id, "tpc_a", "2020-01-01T12:00:00.000Z");
		add_facts(&app, scope, &lesson, &["n_1", "n_2", "n_3"]);
		group_facts(&app, scope, &[("tpc_a", "Ridge penalty", &["n_1", "n_2", "n_3"])]);
		assert_eq!(due_reviews_for(&app, scope).unwrap()[0]["topic"], json!("Ridge penalty"));

		group_facts(&app, scope, &[("tpc_c", "Norms", &["n_1"]), ("tpc_b", "Regularization", &["n_2", "n_3"])]);
		let due = due_reviews_for(&app, scope).unwrap();
		assert_eq!(due.len(), 1, "{due:?}");
		assert_eq!((&due[0]["topic"], &due[0]["nodeId"]), (&json!("Regularization"), &json!("tpc_a")), "the pick keeps the id its lesson used");

		// A lesson whose plan still holds the lost id teaches the topic that took its facts.
		let teaching = HashSet::from(["tpc_a".to_owned()]);
		assert_eq!(scope_picks_with(&app, scope, &teaching, None, &HashSet::new()).unwrap().0, Vec::<Json>::new());

		assert_eq!(answer_quick_review(&app, scope, &due[0]["of"], &right_answer()).unwrap(), ReviewReply::Done);
		assert_eq!(due_reviews_for(&app, scope).unwrap(), Vec::<Json>::new(), "answered, so it rests");
	}

	#[tokio::test]
	async fn a_question_of_a_moved_lesson_comes_back_in_its_new_space() {
		let root = scratch_dir("review-moved-lesson");
		let app = test_app(&root);
		let space = |name: &str| app.stores.spaces.create_space(&json!({ "name": name })).unwrap()["id"].str_or_empty().to_owned();
		let (from, to) = (space("Inbox"), space("Statistics"));
		let lesson = lesson_with_question(&app, &from, "tpc_a", "2020-01-01T12:00:00.000Z");
		add_facts(&app, Some(&from), &lesson, &["n_1"]);
		group_facts(&app, Some(&from), &[("tpc_a", "Ridge penalty", &["n_1"])]);

		crate::spaces::move_chat_to_space(&app, &lesson, &to).await.unwrap();
		assert_eq!(due_reviews_for(&app, Some(&to)).unwrap(), Vec::<Json>::new(), "its facts are not read there yet");
		add_facts(&app, Some(&to), &lesson, &["n_2"]);
		group_facts(&app, Some(&to), &[("tpc_b", "Regularization", &["n_2"])]);
		let due = due_reviews_for(&app, Some(&to)).unwrap();
		assert_eq!(due.len(), 1, "{due:?}");
		assert_eq!(due[0]["topic"], json!("Regularization"));
		assert_eq!(due_reviews_for(&app, Some(&from)).unwrap(), Vec::<Json>::new());
	}

	#[test]
	fn a_question_on_a_plan_the_teacher_wrote_never_comes_back_in_a_space() {
		let root = scratch_dir("review-own-plan");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Statistics" })).unwrap()["id"].str_or_empty().to_owned();
		let scope = Some(space_id.as_str());
		let lesson = lesson_with_question(&app, &space_id, "n1", "2020-01-01T12:00:00.000Z");
		add_facts(&app, scope, &lesson, &["n_1"]);
		group_facts(&app, scope, &[("tpc_b", "Regularization", &["n_1"])]);
		assert_eq!(due_reviews_for(&app, scope).unwrap(), Vec::<Json>::new());
	}

	#[test]
	fn a_quick_review_answer_leaves_the_deadlines_last_worked_lesson() {
		let root = scratch_dir("quick-review-deadline");
		let app = test_app(&root);
		let space_id = space_with_git_path(&app);
		let deadline = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "Final", "kind": "exam", "date": "2099-01-15" })).unwrap();
		let deadline_id = deadline["id"].str_or_empty();
		let chats = &app.stores.chats;

		let finished = lesson_with_question(&app, &space_id, "pth_git", "2020-01-01T12:00:00.000Z");
		chats.set_chat_deadline(&finished, deadline_id).unwrap();
		chats.save_tree(&finished, &json!({ "nodes": [{ "id": "pth_git", "title": "Git" }], "edges": [] })).unwrap();
		let mut messages = chats.get_chat(&finished).unwrap()["messages"].items().to_vec();
		messages.push(json!({ "role": "custom", "customType": "plan-ended", "content": "[Plan ended]", "display": false, "details": {} }));
		chats.save_messages_quietly(&finished, &messages).unwrap();
		let tree = json!({ "nodes": [{ "id": "a", "title": "Branches" }, { "id": "b", "title": "Merges" }], "edges": [] });
		let unfinished = chats.import_talk_chat("Branches", "2020-02-01T12:00:00.000Z", &json!({ "spaceId": space_id, "deadlineId": deadline_id, "tree": tree })).unwrap();

		let continued = || progress_for(&app, space_id.as_str(), None).unwrap().unwrap()["deadlines"][0]["continueStudy"]["chatId"].clone();
		assert_eq!(continued(), unfinished["id"]);
		let due = due_reviews_for(&app, Some(&space_id)).unwrap();
		assert_eq!(due[0]["of"]["chatId"].as_str(), Some(finished.as_str()));
		assert_eq!(answer_quick_review(&app, Some(&space_id), &due[0]["of"], &right_answer()).unwrap(), ReviewReply::Done);
		assert_eq!(continued(), unfinished["id"], "Study still reopens the unfinished lesson");
	}
}
