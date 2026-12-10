//! The turn's instructions and tools, built from the record: practice, homework, study, or a
//! lesson's prober until its probe is done and its teacher after. Every kind shares the turn
//! composition; only the setup differs.

use std::sync::Arc;

use gs_agent::extraction::ledgers;
use gs_agent::subagents::headless::get_headless;
use gs_agent::teacher::teacher_agent::{AgentBuildOptions, LessonSetup, chat_setup, homework_setup, practice_setup, prober_setup, teacher_setup};
use gs_agent::tools::space::SpaceToolContext;
use gs_agent::tools::graph::SearchGraph;
use gs_agent::tools::homework::HomeworkToolContext;
use gs_agent::tools::jobs::JobToolContext;
use gs_agent::tools::lesson::{ChatToolContext, ProberToolContext, TeacherToolContext};
use gs_agent::tools::plan::PlanContext;
use gs_agent::tools::ports::{ChatPort, FolderFile, Spawn};
use gs_agent::tools::practice::{GraphNodes, PracticeToolContext};
use gs_agent::tools::probe::ProbeDoneContext;
use gs_agent::tools::rules::SaveRule;
use gs_agent::tools::side::LessonSide;
use gs_agent::tools::space_actions::{LessonDeadlines, SpaceActions};
use gs_base::{text, time};
use gs_core::contracts::chat::ChatKind;
use gs_core::spaces::space_tools::ToolOutcome;
use gs_core::graph::ports::GraphStore;
use gs_core::records::settings_resolution::graph_tools_enabled;
use gs_core::records::teaching_areas::{every_turn_rules, learner_rules_section};
use gs_core::session::folder_chat_note::folder_chat_note;
use gs_core::session::tool_switches::{VISUAL_TOOL, switched_off};
use gs_json::{Json, json};

use super::folder_chats::ChatFolder;
use super::lesson_problems::lesson_problem_list;
use super::job_host::run_job;
use super::problem_pages::problem_pages;
use crate::App;
use crate::app::agent_folder::{agent_folder, folder_agent};
use crate::graph::graph::search_graph;
use crate::app::agent_rules::save_rule_by_agent;
use crate::app::open_page::agent_open_page;
use crate::app::today_note::current_today_note;
use crate::spaces::space_actions::{Mark, space_actions};
use crate::spaces::citations::check_cites;
use crate::spaces::space_card::{space_card_for, space_file_for_path};
use crate::spaces::space_search::space_search;
use crate::jobs::deliver_job_result;
use crate::vault::lesson_vault_tool;
use crate::workspace::workspace_fn_tools;

/// What one turn's setup is built from, besides the record.
pub(super) struct LessonTurn {
	pub chat_id: String,
	/// A successful probe_done is in the transcript: the teacher, not the prober.
	pub teaching: bool,
	pub side_turn: bool,
	/// The folder a folder chat works in.
	pub folder: Option<ChatFolder>,
}

/// The lesson's space name and rules, for the learner's-rules section.
fn lesson_space_rules(app: &App, space_id: Option<&str>) -> Option<(String, Vec<String>)> {
	let cls = app.stores.spaces.get_space(space_id?)?;
	let rules = cls["rules"].items().iter().filter_map(|r| r.as_str().map(str::to_owned)).collect();
	Some((cls["name"].str_or_empty().to_owned(), rules))
}

/// The learner's rules and his lesson's space rules, as both rule texts take them.
fn with_lesson_rules<T>(app: &App, effective: &Json, space_id: Option<&str>, text: impl FnOnce(&Json, Option<(&str, &[String])>) -> T) -> T {
	let space_rules = lesson_space_rules(app, space_id);
	text(&effective["agent"]["rules"], space_rules.as_ref().map(|(name, rules)| (name.as_str(), rules.as_slice())))
}

/// Whether the turn's teacher has the figure tool.
pub(super) fn draws_figures(setup: &LessonSetup) -> bool {
	setup.host.tool_names().any(|name| name == VISUAL_TOOL)
}

/// The rules block a lesson's later turns end with (`every_turn_rules`). It names the figure
/// tool only with `figures`, which is whether the turn's teacher has it (`draws_figures`).
pub fn every_turn_rules_for(app: &App, lesson: &Json, effective: &Json, figures: bool) -> String {
	with_lesson_rules(app, effective, lesson["spaceId"].as_str(), |rules, space| every_turn_rules(rules, space, figures))
}

/// search_graph over the lesson's own graph only, a few facts and chains at a time.
fn lesson_graph_search(app: &Arc<App>, lesson_scope: Option<&str>) -> SearchGraph {
	let (app, lesson_scope) = (app.clone(), lesson_scope.map(str::to_owned));
	Arc::new(move |query| {
		let (app, lesson_scope) = (app.clone(), lesson_scope.clone());
		Box::pin(async move { search_graph(&app, lesson_scope.as_deref(), query.as_deref(), 8).await })
	})
}

/// The whole graph's nodes, read fresh per pose.
fn graph_nodes(app: &Arc<App>, scope: Option<&str>) -> GraphNodes {
	let graph: Arc<dyn GraphStore> = Arc::new(ledgers::ScopedGraph::new(&app.stores.graphs, scope));
	Arc::new(move || graph.read_nodes().unwrap_or_default())
}

/// read_space, set_space_note and the space-file search: lessons in a space only. The search's
/// broken-formula line names the pdf tool, so it comes only while that tool is on.
fn space_tools(app: &Arc<App>, space_id: &str, pdf_on: bool) -> SpaceToolContext {
	let (card_app, card_id) = (app.clone(), space_id.to_owned());
	let (today_app, today_id) = (app.clone(), space_id.to_owned());
	let (note_app, note_id) = (app.clone(), space_id.to_owned());
	let (lookup_app, lookup_id) = (app.clone(), space_id.to_owned());
	SpaceToolContext {
		space_card: Arc::new(move || card_app.stores.spaces.get_space(&card_id).map(|cls| space_card_for(&card_app, &cls)).transpose()),
		today_note: Some(Arc::new(move || current_today_note(&today_app, Some(&today_id)))),
		search: Some(Arc::new(space_search(app, space_id, pdf_on))),
		set_note: Some(Arc::new(move |note: &str| {
			if note_app.stores.spaces.get_space(&note_id).is_none() {
				return "This lesson's space no longer exists.".to_owned();
			}
			match note_app.stores.spaces.update_space(&note_id, &json!({ "note": { "text": text::trim(note), "at": time::iso_now() } })) {
				Ok(_) => "Saved. It shows on the space's cover.".to_owned(),
				Err(err) => err,
			}
		})),
		lookup_file: Some(Arc::new(move |path| space_file_for_path(&lookup_app, &lookup_id, path))),
	}
}

/// save_rule: the rule joins the learner's rules; the chat shows it with Undo and Edit.
fn save_rule(app: &Arc<App>, lesson_scope: Option<&str>) -> SaveRule {
	let (app, lesson_scope) = (app.clone(), lesson_scope.map(str::to_owned));
	Arc::new(move |rule, scope, area| {
		let this_space = scope == "this_space";
		let place = match (this_space, &lesson_scope) {
			(true, None) => return Json::from("This lesson isn't in a space. Save the rule for every lesson instead."),
			(true, Some(space_id)) => json!({ "spaceId": space_id }),
			(false, _) => json!({ "area": area.unwrap_or("teaching") }),
		};
		match save_rule_by_agent(&app, rule, &place, None) {
			Ok(saved) => json!({ "saved": true, "rule": saved["rule"], "for": saved["for"], "where": place, "note": "Saved. The learner sees it in the chat and can undo or edit it." }),
			Err(error) => Json::from(error),
		}
	})
}

/// The space actions a lesson's deadline changes run, named for the agent.
fn agent_space_actions(app: &Arc<App>, mark: Mark) -> SpaceActions {
	let actions = Arc::new(space_actions(app, Some(folder_agent(app).label()), mark));
	Arc::new(move |name: &str, args: Json| {
		let (actions, name) = (actions.clone(), name.to_owned());
		Box::pin(async move { actions.run(&name, &args).await.unwrap_or_else(|| ToolOutcome::Err(format!("{name} is not a space tool."))) })
	})
}

/// This turn's instructions and tools, from the record.
pub(super) fn lesson_setup(app: &Arc<App>, record: &Json, effective: &Json, turn: LessonTurn) -> LessonSetup {
	let LessonTurn { chat_id, teaching, side_turn, folder } = turn;
	let lesson_scope = record["spaceId"].as_str();
	let toggles = Some(&effective["agent"]["tools"]).filter(|t| !t.is_null()).cloned();
	let pdf_on = !switched_off(toggles.as_ref(), "pdf");
	let folder_file = folder.clone().map(|folder| -> FolderFile { Arc::new(move |raw| folder.holds_file(raw)) });
	let opts = AgentBuildOptions {
		tool_toggles: toggles,
		folder_chat_note: folder.map(|folder| folder_chat_note(&folder.path.to_string_lossy(), &agent_folder(app), folder.free_writes)),
		learner_rules: Some(with_lesson_rules(app, effective, lesson_scope, learner_rules_section)),
		side_turn,
		..AgentBuildOptions::new(&app.stores.prompt_overrides)
	};

	let chats: Arc<dyn ChatPort> = app.stores.chats.clone();
	let spawn: Spawn = {
		let app = app.clone();
		Arc::new(move |job: &Json, input: &Json| run_job(&app, job["id"].str_or_empty(), Some(input.clone())))
	};
	let jobs = JobToolContext { chat_id: chat_id.clone(), job_store: app.stores.jobs.clone(), spawn };
	let side = LessonSide {
		space: lesson_scope.map(|id| space_tools(app, id, pdf_on)),
		search_graph: graph_tools_enabled(effective).then(|| lesson_graph_search(app, lesson_scope)),
		save_rule: Some(save_rule(app, lesson_scope)),
		deadlines: Some(LessonDeadlines::Any(agent_space_actions(app, Mark::Started))),
		open_page: Some(agent_open_page(app)),
		write_vault_note: lesson_vault_tool(app, &chat_id, record),
		visual: Some(get_headless(&app.pdf, app.shell.as_ref())),
	};
	let teacher = || TeacherToolContext { plan: PlanContext::new(chat_id.clone(), chats.clone()), jobs: jobs.clone(), side: side.clone() };

	let pages = problem_pages(app, lesson_scope, None);
	match (ChatKind::of(record), lesson_problem_list(app, record)) {
		(ChatKind::Practice, _) => {
			let ctx = PracticeToolContext { chat_id, chat_store: chats, graph_nodes: Some(graph_nodes(app, lesson_scope)), jobs: Some(jobs), side, pages };
			practice_setup(&ctx, opts)
		}
		(ChatKind::Homework, Some(homework)) => {
			let ctx = HomeworkToolContext { chat_id, chat_store: chats, homework, jobs: Some(jobs), side, pages: problem_pages(app, lesson_scope, record["deadlineId"].as_str()) };
			homework_setup(&ctx, opts)
		}
		(ChatKind::Chat, problems) => {
			let marks_app = app.clone();
			let check_marks = Arc::new(move |text: &str| check_cites(&marks_app, text));
			let teacher = TeacherToolContext {
				side: LessonSide { space: None, search_graph: None, save_rule: None, deadlines: None, open_page: None, write_vault_note: None, visual: side.visual.clone() },
				..teacher()
			};
			let workspace_tools = workspace_fn_tools(app, folder_agent(app), &chat_id, effective);
			let (lookup_app, lookup_chat) = (app.clone(), chat_id.clone());
			let lookup_file = Some(Arc::new(move |path: &std::path::Path| {
				let space_id = lookup_app.stores.chats.get_chat(&lookup_chat).and_then(|chat| chat["spaceId"].as_str().filter(|id| !id.is_empty()).map(str::to_owned))?;
				space_file_for_path(&lookup_app, &space_id, path)
			}) as gs_agent::fs_tools::fs_shared::SpaceFileLookup);
			chat_setup(&ChatToolContext { teacher, graph_nodes: Some(graph_nodes(app, lesson_scope)), check_marks, pages, problems, workspace_tools, lookup_file, folder_file }, opts)
		}
		_ if teaching => teacher_setup(Some(&teacher()), opts),
		_ => {
			let deliver_app = app.clone();
			let probe = ProbeDoneContext { chat_id: chat_id.clone(), chat_store: chats.clone(), deliver: Arc::new(move |steer| deliver_job_result(&deliver_app, steer)) };
			prober_setup(&ProberToolContext { probe, jobs, side: LessonSide { visual: None, ..side } }, opts)
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	fn names_for(app: &Arc<App>, record: &Json, effective: &Json) -> Vec<String> {
		names_of(app, record, effective, false)
	}

	fn names_of(app: &Arc<App>, record: &Json, effective: &Json, teaching: bool) -> Vec<String> {
		setup_of(app, record, effective, teaching).host.tool_names().map(str::to_owned).collect()
	}

	fn setup_of(app: &Arc<App>, record: &Json, effective: &Json, teaching: bool) -> LessonSetup {
		let turn = LessonTurn { chat_id: "chat_a".to_owned(), teaching, side_turn: false, folder: None };
		lesson_setup(app, record, effective, turn)
	}

	/// A new lesson tool fails here until lesson_steps.rs says what it is on the lesson's desk: a
	/// step, the plan, or nothing.
	#[test]
	fn every_lesson_tool_is_decided_for_the_desk() {
		use gs_core::session::lesson_steps::lesson_call;

		use crate::turns::step_names::AppStepNames;

		let root = scratch_dir("lesson-agent-desk");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].as_str().unwrap().to_owned();
		let deadline_id = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "PA4", "kind": "homework", "date": "2099-01-15" })).unwrap()["id"].as_str().unwrap().to_owned();
		let homework = app.stores.chats.create_chat("PA4", Some("homework"), Some(&space_id), Some(&deadline_id), &[]).unwrap();
		let effective = app.stores.settings.effective_settings().unwrap();
		let lesson = |kind: &str| json!({ "id": "chat_a", "kind": kind, "spaceId": space_id, "messages": [] });
		let mut names: Vec<String> = ["study", "practice", "lesson"].iter().flat_map(|kind| names_for(&app, &lesson(kind), &effective)).collect();
		names.extend(names_of(&app, &lesson("lesson"), &effective, true));
		names.extend(names_for(&app, &homework, &effective));
		for tool in ["post_problems", "part", "read", "pdf", "work_plan", "read_passage", "demo", "visual"] {
			assert!(names.iter().any(|n| n == tool), "{tool} is among the lesson tools: {names:?}");
		}
		for name in &names {
			assert!(lesson_call(name, &json!({}), Some(&space_id), &AppStepNames(&app)).is_some(), "{name}");
		}
	}

	fn tool_names(app: &Arc<App>, kind: &str) -> Vec<String> {
		names_for(app, &json!({ "id": "chat_a", "kind": kind, "messages": [] }), &app.stores.settings.effective_settings().unwrap())
	}

	#[test]
	fn chat_carries_workspace_tools_and_legacy_lessons_keep_their_deadline_tools() {
		let root = scratch_dir("lesson-agent");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Math" })).unwrap()["id"].as_str().unwrap().to_owned();
		let effective = app.stores.settings.effective_settings().unwrap();
		for record in [
			json!({ "id": "chat_a", "kind": "study", "spaceId": space_id, "messages": [] }),
			json!({ "id": "chat_a", "kind": "talk", "spaceId": space_id, "messages": [] }),
			json!({ "id": "chat_a", "kind": "study", "messages": [] }),
		] {
			let names = names_for(&app, &record, &effective);
			for tool in ["topic_done", "plan_init", "list_spaces", "read_space", "set_space_note", "add_space_deadline", "update_space_deadline", "remove_space_deadline", "propose_plan"] {
				assert!(names.contains(&tool.to_owned()), "{tool} missing from {names:?}");
			}
			assert!(!names.contains(&"work_plan".to_owned()), "work_plan should not be in Chat: {names:?}");
		}
		for kind in ["practice", "lesson"] {
			let names = tool_names(&app, kind);
			for tool in ["list_spaces", "add_space_deadline", "update_space_deadline", "remove_space_deadline"] {
				assert!(names.contains(&tool.to_owned()), "{kind} {tool}");
			}
		}
		// A homework lesson with its deadline keeps update_space_deadline so it can attach an assignment file.
		let deadline_id = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "HW7", "kind": "homework", "date": "2099-01-20" })).unwrap()["id"].str_or_empty().to_owned();
		let homework = app.stores.chats.create_chat("Work on HW7", Some("homework"), Some(&space_id), Some(&deadline_id), &[]).unwrap();
		let homework_names = names_for(&app, &homework, &effective);
		for tool in ["post_problems", "read_space", "read_passage", "update_space_deadline"] {
			assert!(homework_names.contains(&tool.to_owned()), "homework missing {tool}: {homework_names:?}");
		}
	}

	#[test]
	fn every_lesson_opens_pages_chat_too() {
		let root = scratch_dir("lesson-agent-open-page");
		let app = test_app(&root);
		for kind in ["study", "talk", "practice", "lesson"] {
			assert!(tool_names(&app, kind).contains(&"open_page".to_owned()), "{kind}");
		}
	}

	#[test]
	fn every_lesson_searches_its_own_graph_while_the_graph_switch_is_on() {
		let root = scratch_dir("lesson-agent-graph");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Botany" })).unwrap()["id"].as_str().unwrap().to_owned();
		let effective = app.stores.settings.effective_settings().unwrap();
		let in_space = names_for(&app, &json!({ "id": "chat_a", "kind": "study", "spaceId": space_id, "messages": [] }), &effective);
		assert!(in_space.contains(&"search_graph".to_owned()) && in_space.contains(&"read_space".to_owned()), "{in_space:?}");
		let no_space = tool_names(&app, "study");
		assert!(no_space.contains(&"search_graph".to_owned()) && no_space.contains(&"read_space".to_owned()), "{no_space:?}");
		for kind in ["practice", "lesson"] {
			assert!(tool_names(&app, kind).contains(&"search_graph".to_owned()), "{kind}");
		}

		let mut off = effective.clone();
		off.get_mut("graph").and_then(Json::as_obj_mut).unwrap().insert("enabled", false);
		let study = names_for(&app, &json!({ "id": "chat_a", "kind": "study", "messages": [] }), &off);
		assert!(!study.contains(&"search_graph".to_owned()), "{study:?}");
	}

	#[test]
	fn the_rules_name_the_figure_tool_only_while_the_turn_s_teacher_has_it() {
		let root = scratch_dir("lesson-agent-figure-rules");
		let app = test_app(&root);
		let effective = app.stores.settings.effective_settings().unwrap();
		let named = |kind: &str, teaching: bool, effective: &Json| {
			let record = json!({ "id": "chat_a", "kind": kind, "messages": [] });
			let turn = LessonTurn { chat_id: "chat_a".to_owned(), teaching, side_turn: false, folder: None };
			let figures = draws_figures(&lesson_setup(&app, &record, effective, turn));
			every_turn_rules_for(&app, &record, effective, figures).contains("`visual`")
		};
		assert!(named("study", false, &effective) && named("practice", false, &effective) && named("lesson", true, &effective));
		assert!(!named("lesson", false, &effective), "a prober has no figure tool");
		assert!(!named("homework", false, &effective), "homework with no problem list starts on the prober");
		assert!(named("homework", true, &effective), "and goes on with the teacher");
		let mut off = effective.clone();
		off.get_mut("agent").and_then(Json::as_obj_mut).unwrap().insert("tools", json!({ "visual": false }));
		assert!(!named("study", false, &off), "switched off");
	}

	#[test]
	fn chat_always_has_plan_init() {
		let root = scratch_dir("lesson-agent-plan");
		let app = test_app(&root);
		let effective = app.stores.settings.effective_settings().unwrap();
		let tree = json!({ "nodes": [{ "id": "t1", "title": "Sums" }], "edges": [] });
		let has_plan_init = |record: Json| names_for(&app, &record, &effective).contains(&"plan_init".to_owned());
		assert!(has_plan_init(json!({ "id": "chat_a", "kind": "study", "messages": [] })), "plain chat");
		assert!(has_plan_init(json!({ "id": "chat_a", "kind": "talk", "messages": [] })), "legacy talk record");
		assert!(has_plan_init(json!({ "id": "chat_a", "kind": "study", "tree": tree, "messages": [] })), "record with app-made plan");
		let written = json!({ "role": "toolResult", "toolCallId": "p1", "toolName": "plan_init", "details": { "ok": true }, "timestamp": 1 });
		assert!(has_plan_init(json!({ "id": "chat_a", "kind": "study", "tree": tree, "messages": [written] })), "record with agent-made plan");
	}

	#[tokio::test]
	async fn chat_session_redirects_space_pdfs_to_read_passage_even_after_moving_into_a_space() {
		use gs_engine::turn::abort::Abort;

		use crate::spaces::add_copied_file;
		use crate::spaces::space_card::space_file_path;

		let root = scratch_dir("lesson-setup-chat-pdf-redirect");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		let added = add_copied_file(&app, &space_id, "HW7.pdf", b"%PDF-1.4\nbody").unwrap();
		let space = app.stores.spaces.get_space(&space_id).unwrap();
		let pdf_path = space_file_path(&app, &space, &added).unwrap();
		let file_id = added["id"].str_or_empty().to_owned();
		let chat = app.stores.chats.create_chat("Quick question", Some("study"), None, None, &[]).unwrap();
		let chat_id = chat["id"].str_or_empty().to_owned();
		let effective = app.stores.settings.effective_settings().unwrap();
		let setup = lesson_setup(&app, &chat, &effective, LessonTurn { chat_id: chat_id.clone(), teaching: false, side_turn: false, folder: None });

		// Before moving into the space, the chat has no spaceId so read returns the generic pdf-job hint.
		let before = setup.host.call(&json!({ "id": "c1", "name": "read", "arguments": { "path": pdf_path } }), &Abort::new()).await;
		assert!(before.result["content"][0]["text"].str_or_empty().contains("dispatch a pdf job"), "{before:?}");

		// After moving the chat into the space mid-session, live lookup redirects read and grep directly to read_passage.
		app.stores.chats.set_chat_space(&chat_id, Some(&space_id)).unwrap();
		let after_read = setup.host.call(&json!({ "id": "c2", "name": "read", "arguments": { "path": pdf_path } }), &Abort::new()).await;
		let read_text = after_read.result["content"][0]["text"].str_or_empty();
		assert!(read_text.contains(&format!("read_passage(file_id: \"{file_id}\", range: \"p. 1\")")), "{after_read:?}");
		let after_grep = setup.host.call(&json!({ "id": "c3", "name": "grep", "arguments": { "pattern": "body", "path": pdf_path } }), &Abort::new()).await;
		let grep_text = after_grep.result["content"][0]["text"].str_or_empty();
		assert!(grep_text.contains(&format!("read_passage(file_id: \"{file_id}\", range: \"p. 1\")")) && grep_text.contains("search_space_files"), "{after_grep:?}");
	}

	#[test]
	fn a_folder_chat_has_no_tool_only_the_window_can_show_and_is_told_so() {
		use gs_core::session::folder_chat_note::WINDOW_ONLY_TOOLS;

		let root = scratch_dir("lesson-setup-folder-chat");
		let app = test_app(&root);
		let chat = app.stores.chats.create_chat("Pointers", Some("study"), None, None, &[]).unwrap();
		let effective = app.stores.settings.effective_settings().unwrap();
		let setup = |folder: Option<ChatFolder>| lesson_setup(&app, &chat, &effective, LessonTurn { chat_id: chat["id"].str_or_empty().to_owned(), teaching: false, side_turn: false, folder });
		let (plain, in_folder) = (setup(None), setup(Some(ChatFolder { path: root.join("code"), free_writes: true })));
		for tool in WINDOW_ONLY_TOOLS {
			assert!(plain.host.tool_names().any(|name| name == tool), "a plain chat draws with {tool}");
			assert!(!in_folder.host.tool_names().any(|name| name == tool), "a folder chat has no {tool}");
		}
		assert!(!draws_figures(&in_folder), "so its every-turn rules name no figure tool");
		let takes_figure = |setup: &LessonSetup| setup.host.specs().iter().any(|tool| tool.name == "problem" && !tool.input_schema["properties"]["figure"].is_null());
		assert!(takes_figure(&plain) && !takes_figure(&in_folder), "and its problems carry no figure");
		let takes_test = |setup: &LessonSetup| setup.host.specs().iter().any(|tool| tool.name == "problem" && !tool.input_schema["properties"]["test"].is_null());
		assert!(takes_test(&in_folder) && !takes_test(&plain), "only its problems carry a test");
		assert!(in_folder.prompt.contains("# In the learner's terminal") && !plain.prompt.contains("# In the learner's terminal"));
	}
}
