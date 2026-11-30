//! Typed views for installed plugins shown in lessons & spaces, lesson/space MCP Apps context
//! payloads, space snapshots for `read_space`, and teacher HTML demo steer extraction.

use gpui_kit::SharedString;
use gs_core::messages::role::is_custom;
use gs_core::session::jobs::JobKind;
use gs_json::{Json, json};

/// Where a plugin can appear (`manifest.lesson` vs `manifest.space`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PluginSlot {
	Lesson,
	Space,
}

impl PluginSlot {
	fn key(self) -> &'static str {
		match self {
			PluginSlot::Lesson => "lesson",
			PluginSlot::Space => "space",
		}
	}
}

/// An installed, enabled plugin visible in a lesson bar or space tab bar.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ShownPlugin {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) label: SharedString,
	pub(crate) summary: Option<SharedString>,
	pub(crate) uses: Vec<SharedString>,
	/// Raw `{ id, manifest, values, ... }` view handed to `PluginSession::open`.
	pub(crate) view: Json,
}

/// Filters `list_plugins`'s JSON array down to enabled, loadable plugins that declare `slot`.
pub(crate) fn plugins_at(listed: &Json, slot: PluginSlot) -> Vec<ShownPlugin> {
	let key = slot.key();
	listed
		.items()
		.iter()
		.filter_map(|view| {
			if view.get("error").is_some_and(|e| !e.is_null()) || view["enabled"].as_bool() != Some(true) {
				return None;
			}
			let manifest = &view["manifest"];
			let where_obj = manifest[key].as_obj()?;
			let id = view["id"].as_str().filter(|s| !s.is_empty())?;
			let name = manifest["name"].as_str().filter(|s| !s.is_empty()).unwrap_or(id);
			let label = where_obj.get("label").and_then(Json::as_str).filter(|s| !s.is_empty()).unwrap_or(name);
			let summary = manifest["summary"]
				.as_str()
				.or_else(|| manifest["description"].as_str())
				.map(str::trim)
				.filter(|s| !s.is_empty())
				.map(|s| SharedString::from(s.to_owned()));
			let uses = manifest["uses"]
				.items()
				.iter()
				.filter_map(|u| u.as_str().map(|s| SharedString::from(s.to_owned())))
				.collect();
			Some(ShownPlugin {
				id: SharedString::from(id.to_owned()),
				name: SharedString::from(name.to_owned()),
				label: SharedString::from(label.to_owned()),
				summary,
				uses,
				view: view.clone(),
			})
		})
		.collect()
}

/// Context passed to a space-tab plugin (`get_context`).
pub(crate) fn build_space_context(space_id: &str, space_name: &str) -> Json {
	json!({
		"space": { "id": space_id, "name": space_name },
		"topic": null,
		"question": null,
		"lastAnswered": null,
		"teacherMessage": null,
	})
}

/// Snapshot of the open question for `get_context` (never includes the right answer).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PluginQuestionInfo {
	pub(crate) id: String,
	pub(crate) text: String,
	pub(crate) options: Vec<String>,
}

/// Snapshot of the last answered question for `get_context`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PluginAnsweredInfo {
	pub(crate) id: String,
	pub(crate) text: String,
	pub(crate) options: Vec<String>,
	pub(crate) answer: Option<String>,
	pub(crate) correct: Option<bool>,
}

/// Context passed to a lesson plugin (`get_context`), matching `lesson-plugins-model.ts`.
pub(crate) fn build_lesson_context(
	space: Option<(&str, &str)>,
	topic: &str,
	question: Option<&PluginQuestionInfo>,
	last_answered: Option<&PluginAnsweredInfo>,
	teacher_message: Option<&str>,
) -> Json {
	let space_json = match space {
		Some((id, name)) => json!({ "id": id, "name": name }),
		None => Json::Null,
	};
	let question_json = match question {
		Some(q) => json!({ "id": q.id, "text": q.text, "options": q.options }),
		None => Json::Null,
	};
	let answered_json = match last_answered {
		Some(a) => {
			let mut obj = gs_json::Obj::new();
			obj.insert("id", a.id.as_str());
			obj.insert("text", a.text.as_str());
			obj.insert("options", a.options.clone());
			if let Some(ans) = &a.answer {
				obj.insert("answer", ans.as_str());
			}
			if let Some(ok) = a.correct {
				obj.insert("correct", ok);
			}
			Json::Obj(obj)
		}
		None => Json::Null,
	};
	json!({
		"space": space_json,
		"topic": topic,
		"question": question_json,
		"lastAnswered": answered_json,
		"teacherMessage": teacher_message,
	})
}

/// Reads the space's facts and lessons for the plugin `read_space` MCP tool (`plugin-host-api.ts`).
pub(crate) fn read_space_snapshot(app: &gs_services::App, space_id: &str) -> Result<Json, String> {
	let graph = gs_services::graph::graph::graph_view(app, Some(space_id))?;
	let facts: Vec<Json> = graph["propositions"]
		.items()
		.iter()
		.map(|p| json!({ "name": p["name"].str_or_empty(), "statement": p["statement"].str_or_empty() }))
		.collect();
	let lessons: Vec<Json> = app
		.stores
		.chats
		.list_space_chats(space_id)
		.into_iter()
		.map(|c| {
			json!({
				"id": c["id"].str_or_empty(),
				"title": c["title"].str_or_empty(),
				"kind": c["kind"].str_or_empty(),
				"updatedAt": c["updatedAt"].clone(),
			})
		})
		.collect();
	Ok(json!({ "facts": facts, "lessons": lessons }))
}

/// An interactive HTML demo delivered into a lesson via a `subagent-steer` / `subagent-abort` message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DemoArtifact {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) html: SharedString,
	pub(crate) notes: Option<SharedString>,
	pub(crate) failed: bool,
}

/// Extracts a `DemoArtifact` from a lesson steer or abort message (`details.kind == "demo"`).
pub(crate) fn extract_demo_steer(msg: &Json) -> Option<DemoArtifact> {
	let details = &msg["details"];
	if details["kind"].as_str() != Some(JobKind::Demo.name()) {
		return None;
	}
	let id = msg["id"]
		.as_str()
		.or_else(|| details["jobId"].as_str())
		.or_else(|| details["toolCallId"].as_str())
		.filter(|s| !s.is_empty())
		.unwrap_or("demo")
		.to_owned();
	if is_custom(msg, "subagent-abort") {
		return Some(DemoArtifact {
			id: SharedString::from(id),
			title: SharedString::from("Interactive demo"),
			html: SharedString::default(),
			notes: Some(SharedString::from("Demo was cancelled.")),
			failed: true,
		});
	}
	if !is_custom(msg, "subagent-steer") {
		return None;
	}
	let result = &details["result"];
	let title = result["title"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or("Interactive demo").to_owned();
	let html = result["html"].str_or_empty().to_owned();
	let notes = result["notes"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
	let failed = html.is_empty();
	Some(DemoArtifact { id: SharedString::from(id), title: SharedString::from(title), html: SharedString::from(html), notes, failed })
}

#[cfg(test)]
mod tests {
	use gs_core::session::jobs::{build_abort_steer, build_subagent_steer};
	use gs_json::json;

	use super::*;

	#[test]
	fn plugins_at_splits_lesson_and_space_and_skips_disabled_or_broken() {
		let listed = json!([
			{
				"id": "flashcards",
				"enabled": true,
				"manifest": {
					"id": "flashcards",
					"name": "Flashcards",
					"summary": "Review terms from your space.",
					"uses": ["space", "agent"],
					"lesson": { "label": "Cards" },
					"space": { "label": "Flashcards" }
				},
				"values": {}
			},
			{
				"id": "disabled-one",
				"enabled": false,
				"manifest": { "id": "disabled-one", "name": "Off", "lesson": { "label": "Off" }, "space": { "label": "Off" } },
				"values": {}
			},
			{ "id": "broken", "folder": "/tmp/broken", "error": "bad manifest" }
		]);
		let in_lesson = plugins_at(&listed, PluginSlot::Lesson);
		assert_eq!(in_lesson.len(), 1);
		assert_eq!(in_lesson[0].label.as_ref(), "Cards");
		let in_space = plugins_at(&listed, PluginSlot::Space);
		assert_eq!(in_space.len(), 1);
		assert_eq!(in_space[0].label.as_ref(), "Flashcards");
		assert_eq!(in_space[0].uses.len(), 2);
	}

	#[test]
	fn extract_demo_steer_handles_ready_failed_and_aborted_demos() {
		let job = json!({ "id": "j_wave", "kind": "demo", "toolCallId": "c1" });
		let ok = build_subagent_steer(&job, &json!({ "title": "Wave interference", "html": "<h1>Waves</h1>", "notes": "Drag sliders." }));
		let demo = extract_demo_steer(&ok).expect("ready demo");
		assert!(!demo.failed);
		assert_eq!(demo.title.as_ref(), "Wave interference");
		assert_eq!(demo.html.as_ref(), "<h1>Waves</h1>");

		let fail = build_subagent_steer(&job, &json!({ "title": "Broken", "html": "", "notes": "Timed out." }));
		let failed_demo = extract_demo_steer(&fail).expect("failed demo");
		assert!(failed_demo.failed);
		assert_eq!(failed_demo.notes.as_deref(), Some("Timed out."));

		let abort = build_abort_steer(&job);
		let aborted_demo = extract_demo_steer(&abort).expect("aborted demo");
		assert!(aborted_demo.failed);
	}

	#[test]
	fn builds_lesson_and_space_context_payloads() {
		let space_ctx = build_space_context("spc_1", "Probability");
		assert_eq!(space_ctx["space"]["name"].as_str(), Some("Probability"));
		assert!(space_ctx["topic"].is_null());

		let q = PluginQuestionInfo { id: "q1".into(), text: "What is P(A)?".into(), options: vec!["1/2".into(), "1/4".into()] };
		let a = PluginAnsweredInfo { id: "q0".into(), text: "Prior?".into(), options: vec!["0.1".into()], answer: Some("0.1".into()), correct: Some(true) };
		let lesson_ctx = build_lesson_context(Some(("spc_1", "Probability")), "Bayes", Some(&q), Some(&a), Some("Look at the table."));
		assert_eq!(lesson_ctx["topic"].as_str(), Some("Bayes"));
		assert_eq!(lesson_ctx["question"]["id"].as_str(), Some("q1"));
		assert_eq!(lesson_ctx["lastAnswered"]["correct"].as_bool(), Some(true));
		assert_eq!(lesson_ctx["teacherMessage"].as_str(), Some("Look at the table."));
	}
}
