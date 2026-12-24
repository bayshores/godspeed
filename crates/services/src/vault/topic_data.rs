//! What the server knows about each topic of a space that a note holds: its standing, its answer
//! count, when it comes back from earlier, its facts and the deadlines that cover it.

use std::collections::HashMap;

use gs_core::study::progress::TopicStatus;
use gs_core::study::review::next_review_day;
use gs_json::Json;

use crate::App;
use crate::graph::progress::{progress_for, space_reviews};

pub(crate) struct TopicFacts {
	pub id: String,
	pub name: String,
	pub status: TopicStatus,
	/// The topic's own standing color, as Progress draws it.
	pub color: String,
	/// "2 of 3 right", or "none yet".
	pub answered: String,
	pub next_review: Option<String>,
	pub facts: Vec<String>,
	/// The names of the open deadlines that cover it.
	pub deadlines: Vec<String>,
}

/// The grouped topics of a space; None when the space does not exist.
pub(crate) fn space_topics(app: &App, space_id: &str) -> Result<Option<Vec<TopicFacts>>, String> {
	let Some(progress) = progress_for(app, space_id, None)? else { return Ok(None) };
	let reviews = space_reviews(app, space_id).on_graph_topics(app, Some(space_id), &progress)?;
	let open: Vec<&Json> = progress["deadlines"].items().iter().filter(|d| !d["done"].truthy()).collect();
	let topics = progress["topics"].items().iter().filter(|t| !t["ungrouped"].truthy()).map(|t| {
		let id = t["id"].str_or_empty();
		let covering: Vec<&&Json> = open.iter().filter(|d| d["topicIds"].items().iter().any(|x| x.as_str() == Some(id))).collect();
		let close = covering.iter().filter_map(|d| d["daysUntil"].as_i64()).filter(|n| *n >= 1).min();
		let (answered, right) = (t["answered"].as_i64().unwrap_or(0), t["right"].as_i64().unwrap_or(0));
		TopicFacts {
			id: id.to_owned(),
			name: t["name"].str_or_empty().to_owned(),
			status: TopicStatus::parse(t["status"].str_or_empty()).unwrap_or(TopicStatus::Untested),
			color: t["color"].str_or_empty().to_owned(),
			answered: if answered > 0 { format!("{right} of {answered} right") } else { "none yet".to_owned() },
			next_review: next_review_day(&reviews.answers, &reviews.outcomes, id, close),
			facts: progress["facts"].items().iter().filter(|f| f["topicId"].as_str() == Some(id)).map(|f| f["id"].str_or_empty().to_owned()).collect(),
			deadlines: covering.iter().map(|d| d["name"].str_or_empty().to_owned()).collect(),
		}
	});
	Ok(Some(topics.collect()))
}

/// The topic that took the facts of each topic a regrouping dropped, by the dropped id
/// (`SpaceReviews::regrouped`).
pub(super) fn regrouped_topics(app: &App, space_id: &str) -> Result<HashMap<String, String>, String> {
	let Some(progress) = progress_for(app, space_id, None)? else { return Ok(HashMap::new()) };
	Ok(space_reviews(app, space_id).on_graph_topics(app, Some(space_id), &progress)?.regrouped)
}

#[cfg(test)]
mod tests {
	use gs_json::json;
	use gs_store::graph::Ledger;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::vault::test_support::Fixture;

	#[test]
	fn an_unknown_space_has_no_topics() {
		let root = scratch_dir("vault-topics-none");
		let app = test_app(&root);
		assert!(space_topics(&app, "space_nope").unwrap().is_none());
	}

	#[test]
	fn a_space_without_answers_has_untested_topics_only() {
		let root = scratch_dir("vault-topics");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].as_str().unwrap().to_owned();
		assert!(space_topics(&app, &space_id).unwrap().unwrap().is_empty());
	}

	#[test]
	fn an_answer_on_the_path_topic_of_its_name_schedules_a_topics_next_review() {
		let fx = Fixture::new(&[("tpc_sets", "Sets")]);
		fx.add_path(&[("pth_sets", "sets")]);
		let at = "2020-01-01T12:00:00.000Z";
		let messages = json!([
			{ "role": "assistant", "id": "m1", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "type": "check", "nodeId": "pth_sets", "question": "?" } }] },
			{ "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "isError": false, "details": { "kind": "quiz", "correct": true, "answeredAt": at } },
		]);
		fx.app.stores.chats.import_talk_chat("Sets", at, &json!({ "spaceId": fx.space_id, "messages": messages })).unwrap();
		assert!(space_topics(&fx.app, &fx.space_id).unwrap().unwrap()[0].next_review.is_some());
	}

	#[test]
	fn an_answer_on_a_topic_merged_away_schedules_the_one_that_took_its_facts() {
		let fx = Fixture::new(&[("tpc_a", "Ridge penalty"), ("tpc_c", "Norms")]);
		let (app, scope, at) = (&fx.app, Some(fx.space_id.as_str()), "2020-01-01T12:00:00.000Z");
		let messages = json!([
			{ "role": "assistant", "id": "m1", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "type": "check", "nodeId": "tpc_a", "question": "?" } }] },
			{ "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "isError": false, "details": { "kind": "quiz", "correct": true, "answeredAt": at } },
		]);
		let lesson = app.stores.chats.import_talk_chat("Ridge", at, &json!({ "spaceId": fx.space_id, "messages": messages })).unwrap();
		let fact = json!({ "id": "n_1", "name": "Ridge", "statement": "Ridge", "aliases": [], "createdAt": at, "provenance": [{ "chatId": lesson["id"], "messageId": "m1" }] });
		app.stores.graphs.append(scope, Ledger::Nodes, &fact).unwrap();
		let merged = json!([{ "id": "tpc_c", "name": "Norms", "members": ["f_tpc_c"] }, { "id": "tpc_b", "name": "Regularization", "members": ["f_tpc_a", "n_1"] }]);
		app.stores.graphs.append(scope, Ledger::Topics, &json!({ "at": at, "topics": merged })).unwrap();
		let topics = space_topics(app, &fx.space_id).unwrap().unwrap();
		let scheduled: Vec<&str> = topics.iter().filter(|t| t.next_review.is_some()).map(|t| t.id.as_str()).collect();
		assert_eq!(scheduled, ["tpc_b"]);
	}
}
