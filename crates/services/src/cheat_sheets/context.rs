//! Everything one request needs: the space, the deadline, its topics.

use std::cmp::Ordering;

use gs_base::time::iso_now;
use gs_core::spaces::file_state::FileKind;
use gs_core::study::cheat_sheet::{ParsedSheet, SPACE_SHEET_ID, mistake_counts, new_cheat_sheet, sheet_mistakes};
use gs_core::study::progress::{topic_facts, topic_status};
use gs_json::{Json, json};

use crate::outcome::{Outcome, refuse};
use crate::App;
use crate::graph::progress::{space_mistakes, space_order_for, progress_for};

/// Facts sent per topic, to keep the request short.
const FACTS_PER_TOPIC: usize = 5;

/// What is saved for the deadline.
pub(super) enum Saved {
	None,
	/// A newer build wrote it: shown, never changed.
	Newer,
	Sheet(Json),
}

pub(super) struct Deadline {
	pub id: String,
	pub name: String,
	pub date: String,
}

pub(super) struct Context {
	pub space_id: String,
	pub space_name: String,
	pub space_notes: String,
	pub info_files: Vec<String>,
	pub deadline: Deadline,
	/// The deadline's topics in space order.
	pub topics: Vec<Json>,
	pub mistakes: Vec<Json>,
	pub saved: Saved,
}

impl Saved {
	/// The saved sheet's working folder, when it has one.
	pub fn folder(&self) -> Option<&str> {
		match self {
			Saved::Sheet(sheet) => sheet["folder"].as_str().filter(|f| !f.is_empty()),
			_ => None,
		}
	}
}

pub(super) fn read_saved(app: &App, space_id: &str, deadline_id: &str) -> Result<Saved, String> {
	Ok(match app.stores.cheat_sheets.read_cheat_sheet(space_id, deadline_id)? {
		None => Saved::None,
		Some(ParsedSheet::Newer) => Saved::Newer,
		Some(ParsedSheet::Sheet(sheet)) => Saved::Sheet(sheet),
	})
}

/// The latest saved sheet, or a new one.
pub(super) fn sheet_now(app: &App, ctx: &Context) -> Result<Json, String> {
	Ok(match read_saved(app, &ctx.space_id, &ctx.deadline.id)? {
		Saved::Sheet(sheet) => sheet,
		_ => new_cheat_sheet(&ctx.deadline.id, &iso_now()),
	})
}

/// A topic's place in the space: its earliest fact (a topic nothing orders sorts last).
fn rank(topic: Option<&Json>, order: &std::collections::HashMap<String, usize>) -> f64 {
	let members = topic.and_then(|t| t["members"].as_arr());
	members.into_iter().flatten().filter_map(Json::as_str).map(|id| order.get(id).map_or(f64::INFINITY, |&n| n as f64)).fold(f64::INFINITY, f64::min)
}

pub(super) fn context_for(app: &App, space_id: &str, deadline_id: &str) -> Outcome<Context> {
	let Some(record) = app.stores.spaces.get_space(space_id) else {
		return refuse(if deadline_id == SPACE_SHEET_ID { "No such space" } else { "No such deadline" });
	};
	let is_space_sheet = deadline_id == SPACE_SHEET_ID;
	let deadline = (!is_space_sheet)
		.then(|| record["deadlines"].as_arr().and_then(|all| all.iter().find(|d| d["id"].as_str() == Some(deadline_id))))
		.flatten();
	if !is_space_sheet && deadline.is_none() {
		return refuse("No such deadline");
	}
	let Some(progress) = progress_for(app, space_id, None)? else {
		return refuse(if is_space_sheet { "No such space" } else { "No such deadline" });
	};
	let all_topics: &[Json] = progress["topics"].items();
	let topic_of = |id: &str| all_topics.iter().find(|t| t["id"].as_str() == Some(id));
	let order = space_order_for(app, space_id, &progress);
	let mut ids: Vec<String> = if is_space_sheet {
		all_topics
			.iter()
			.filter(|t| !t["ungrouped"].truthy())
			.filter_map(|t| t["id"].as_str().map(str::to_owned))
			.collect()
	} else {
		let Some(due) = progress["deadlines"].as_arr().and_then(|all| all.iter().find(|d| d["id"].as_str() == Some(deadline_id))) else {
			return refuse("No such deadline");
		};
		due["topicIds"].items().iter().filter_map(|id| id.as_str().map(str::to_owned)).collect()
	};
	// Infinity minus Infinity is NaN in JavaScript, which sorts as equal.
	ids.sort_by(|a, b| rank(topic_of(a), &order).partial_cmp(&rank(topic_of(b), &order)).unwrap_or(Ordering::Equal));
	let all = space_mistakes(app, space_id, &progress)?;
	let counts = mistake_counts(&all, &ids);
	let facts: &[Json] = progress["facts"].items();
	let mut topics = Vec::with_capacity(ids.len());
	for id in &ids {
		let Some(t) = topic_of(id) else { return Err("Cannot read properties of undefined (reading 'name')".to_owned().into()) };
		let shown: Vec<Json> = topic_facts(facts, t).into_iter().take(FACTS_PER_TOPIC).map(|f| json!({ "name": f["name"], "statement": f["statement"] })).collect();
		topics.push(json!({ "id": id, "name": t["name"], "status": topic_status(t["rate"].as_f64()).as_str(), "mistakes": counts.get(id).copied().unwrap_or(0), "facts": shown }));
	}
	if is_space_sheet && topics.is_empty() {
		// Include Path topics or ungrouped studied facts when no grouped topics exist yet.
		for pt in progress["path"]["topics"].items().iter().take(12) {
			let covers = pt["covers"].str_or_empty();
			let fact_list = if covers.is_empty() { Vec::new() } else { vec![json!({ "name": pt["name"], "statement": covers })] };
			topics.push(json!({
				"id": pt["id"],
				"name": pt["name"],
				"status": pt["status"].as_str().unwrap_or("untested"),
				"mistakes": 0,
				"facts": fact_list,
			}));
		}
		if topics.is_empty() {
			let studied_facts: Vec<Json> = facts
				.iter()
				.filter(|f| f["inLessons"].truthy() || !f["answers"].items().is_empty())
				.take(FACTS_PER_TOPIC * 2)
				.map(|f| json!({ "name": f["name"], "statement": f["statement"] }))
				.collect();
			if !studied_facts.is_empty() {
				topics.push(json!({ "id": "studied", "name": "Studied topics", "status": "shaky", "mistakes": 0, "facts": studied_facts }));
			}
		}
	}
	let info_files = record["files"].items().iter().filter(|f| FileKind::of(f) == Some(FileKind::Info)).filter_map(|f| f["name"].as_str().map(str::to_owned)).collect();
	let text = |v: &Json| v.str_or_empty().to_owned();
	let sheet_deadline = match deadline {
		Some(d) => Deadline { id: text(&d["id"]), name: text(&d["name"]), date: text(&d["date"]) },
		None => Deadline { id: SPACE_SHEET_ID.to_owned(), name: "Cheat sheet".to_owned(), date: String::new() },
	};
	Ok(Context {
		space_id: space_id.to_owned(),
		space_name: text(&record["name"]),
		space_notes: text(&record["description"]),
		info_files,
		deadline: sheet_deadline,
		topics,
		mistakes: sheet_mistakes(&all, &ids),
		saved: read_saved(app, space_id, deadline_id)?,
	})
}
