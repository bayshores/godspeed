//! The turn's instructions and tools, built from the record: practice, homework, study, or a
//! lesson's prober until its probe is done and its teacher after. Every kind shares the turn
//! composition; only the setup differs.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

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
use gs_core::records::teaching_areas::{DEFAULT_RULE_AREA, every_turn_rules, learner_rules_section};
use gs_core::session::folder_chat_note::folder_chat_note;
use gs_core::session::tool_switches::VISUAL_TOOL;
use gs_core::contracts::ideas::IdeaPick;
use gs_core::messages::native_messages::has_probe_done;
use gs_json::{Json, json};
use gs_store::graph::Ledger;

use super::folder_chats::{ChatFolder, chat_folder};
use super::lesson_problems::lesson_problem_list;
use super::job_host::run_job;
use super::problem_pages::problem_pages;
use super::reply_nudges::space_replies;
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
use crate::vault::{has_notes, lesson_vault_tool};
use crate::workspace::{Notes, workspace_fn_tools};

/// What one turn's setup is built from, besides the record.
pub(super) struct LessonTurn {
	pub chat_id: String,
	/// A successful probe_done is in the transcript: the teacher, not the prober.
	pub teaching: bool,
	pub side_turn: bool,
	/// The folder a folder chat works in.
	pub folder: Option<ChatFolder>,
	/// Only a look at what the turn would have, for Ideas: the record is not written.
	pub look: bool,
	/// The learner started the turn by asking (`learner_asks`), so a note the teacher marks
	/// `asked` counts.
	pub learner_asks: bool,
}

/// The learner's rules and his lesson's space rules, as both rule texts take them.
fn with_lesson_rules<T>(effective: &Json, space: Option<&Json>, text: impl FnOnce(&Json, Option<(&str, &[String])>) -> T) -> T {
	let space_rules = space.map(|cls| {
		let rules: Vec<String> = cls["rules"].items().iter().filter_map(|r| r.as_str().map(str::to_owned)).collect();
		(cls["name"].str_or_empty(), rules)
	});
	text(&effective["agent"]["rules"], space_rules.as_ref().map(|(name, rules)| (*name, rules.as_slice())))
}

/// Whether the turn's teacher has the figure tool.
pub(super) fn draws_figures(setup: &LessonSetup) -> bool {
	setup.host.tool_names().any(|name| name == VISUAL_TOOL)
}

/// The picks from Ideas the teacher of the chat `record` can carry out on its next turn, read
/// without writing the record. A pick whose tool the turn's own setup lacks is left out: switched
/// off in Settings, no notes folder, or a chat begun in a folder. A waiting question hides none:
/// a pick goes beside it or skips it (`input_appends`).
pub fn ideas_picks(app: &Arc<App>, record: &Json) -> Result<Vec<IdeaPick>, String> {
	let effective = app.stores.settings.effective_settings()?;
	let folder = chat_folder(record, &app.paths.home, Path::new(&agent_folder(app)));
	let turn = LessonTurn { chat_id: record["id"].str_or_empty().to_owned(), teaching: has_probe_done(record["messages"].items()), side_turn: false, folder, look: true, learner_asks: false };
	let setup = lesson_setup(app, record, &effective, turn);
	let has: HashSet<&str> = setup.host.tool_names().collect();
	Ok(IdeaPick::ALL.into_iter().filter(|pick| pick.tool().is_none_or(|tool| has.contains(tool))).collect())
}

/// The rules block a lesson's later turns end with (`every_turn_rules`). It names the figure
/// tool only with `figures`, which is whether the turn's teacher has it (`draws_figures`), and
/// sizes replies by the lesson's space.
pub fn every_turn_rules_for(app: &App, lesson: &Json, effective: &Json, figures: bool) -> String {
	let space = lesson["spaceId"].as_str().and_then(|id| app.stores.spaces.get_space(id));
	with_lesson_rules(effective, space.as_ref(), |rules, space_rules| every_turn_rules(rules, space_rules, figures, space_replies(space.as_ref())))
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
	let (graphs, scope) = (app.stores.graphs.clone(), scope.map(str::to_owned));
	Arc::new(move || graphs.read(scope.as_deref(), Ledger::Nodes).map(|n| (*n).clone()).unwrap_or_default())
}

/// read_space, set_space_note and the space-file search: lessons in a space only.
fn space_tools(app: &Arc<App>, space_id: &str) -> SpaceToolContext {
	let (card_app, card_id) = (app.clone(), space_id.to_owned());
	let (today_app, today_id) = (app.clone(), space_id.to_owned());
	let (note_app, note_id) = (app.clone(), space_id.to_owned());
	let (lookup_app, lookup_id) = (app.clone(), space_id.to_owned());
	SpaceToolContext {
		space_card: Arc::new(move || card_app.stores.spaces.get_space(&card_id).map(|cls| space_card_for(&card_app, &cls)).transpose()),
		today_note: Some(Arc::new(move || current_today_note(&today_app, Some(&today_id)))),
		search: Some(Arc::new(space_search(app, space_id))),
		set_note: Some(Arc::new(move |note: &str| {
			if note_app.stores.spaces.get_space(&note_id).is_none() {
				return Err("This lesson's space no longer exists.".to_owned());
			}
			note_app.stores.spaces.update_space(&note_id, &json!({ "note": { "text": text::trim(note), "at": time::iso_now() } }))?;
			Ok("Saved. It shows on the space's cover.".to_owned())
		})),
		lookup_file: Some(Arc::new(move |path| space_file_for_path(&lookup_app, &lookup_id, path))),
	}
}

/// save_rule: the rule joins the learner's rules, and the window shows a notice with Undo.
fn save_rule(app: &Arc<App>, lesson_scope: Option<&str>) -> SaveRule {
	let (app, lesson_scope) = (app.clone(), lesson_scope.map(str::to_owned));
	Arc::new(move |rule, scope, area| {
		let this_space = scope == "this_space";
		let place = match (this_space, &lesson_scope) {
			(true, None) => return Err("This lesson isn't in a space. Save the rule for every lesson instead.".to_owned()),
			(true, Some(space_id)) => json!({ "spaceId": space_id }),
			(false, _) => json!({ "area": area.unwrap_or(DEFAULT_RULE_AREA) }),
		};
		let saved = save_rule_by_agent(&app, rule, &place)?;
		Ok(json!({ "saved": true, "rule": saved["rule"], "for": saved["for"], "where": place, "note": "Saved. The learner sees a notice and can undo it there, or change it later in Settings, Teacher (one space's rule: in Edit space)." }))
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
	let LessonTurn { chat_id, teaching, side_turn, folder, look, learner_asks } = turn;
	let lesson_scope = record["spaceId"].as_str();
	let toggles = Some(&effective["agent"]["tools"]).filter(|t| !t.is_null()).cloned();
	let folder_file = folder.clone().map(|folder| -> FolderFile { Arc::new(move |raw| folder.holds_file(raw)) });
	let opts = AgentBuildOptions {
		tool_toggles: toggles,
		folder_chat_note: folder.map(|folder| folder_chat_note(&folder.path.to_string_lossy(), &agent_folder(app), folder.free_writes)),
		learner_rules: Some(with_lesson_rules(effective, lesson_scope.and_then(|id| app.stores.spaces.get_space(id)).as_ref(), learner_rules_section)),
		side_turn,
		..AgentBuildOptions::new(&app.stores.prompt_overrides)
	};

	// Decided at the turn's start from the chat's stamp, so no tool changes under a turn.
	let notes = has_notes(app, &chat_id, record, look);
	let chats: Arc<dyn ChatPort> = app.stores.chats.clone();
	let spawn: Spawn = {
		let app = app.clone();
		Arc::new(move |job: &Json, input: &Json| run_job(&app, job["id"].str_or_empty(), Some(input.clone())))
	};
	let jobs = JobToolContext { chat_id: chat_id.clone(), job_store: app.stores.jobs.clone(), spawn };
	let side = LessonSide {
		space: lesson_scope.map(|id| space_tools(app, id)),
		search_graph: effective["graph"]["enabled"].truthy().then(|| lesson_graph_search(app, lesson_scope)),
		save_rule: Some(save_rule(app, lesson_scope)),
		deadlines: Some(LessonDeadlines::Any(agent_space_actions(app, Mark::Started))),
		open_page: Some(agent_open_page(app)),
		write_vault_note: notes.then(|| lesson_vault_tool(app, &chat_id, record, learner_asks)).flatten(),
		visual: Some(get_headless(&app.pdf, app.shell.as_ref())),
	};
	let teacher = || TeacherToolContext { plan: PlanContext::new(chat_id.clone(), chats.clone()), jobs: jobs.clone(), side: side.clone(), protected: app.protected.clone() };

	let pages = problem_pages(app, lesson_scope, None);
	match (ChatKind::of(record), lesson_problem_list(app, record)) {
		(ChatKind::Practice, _) => {
			let ctx = PracticeToolContext { chat_id, chat_store: chats, graph_nodes: Some(graph_nodes(app, lesson_scope)), jobs: Some(jobs), side, pages, protected: app.protected.clone() };
			practice_setup(&ctx, opts)
		}
		(ChatKind::Homework, Some(homework)) => {
			let ctx = HomeworkToolContext { chat_id, chat_store: chats, homework, jobs: Some(jobs), side, pages: problem_pages(app, lesson_scope, record["deadlineId"].as_str()), protected: app.protected.clone() };
			homework_setup(&ctx, opts)
		}
		(ChatKind::Chat, problems) => {
			let marks_app = app.clone();
			let check_marks = Arc::new(move |text: &str| check_cites(&marks_app, text));
			let teacher = TeacherToolContext {
				side: LessonSide { space: None, search_graph: None, save_rule: None, deadlines: None, open_page: None, write_vault_note: None, visual: side.visual.clone() },
				..teacher()
			};
			let notes = match (notes, learner_asks) {
				(false, _) => Notes::Off,
				(true, false) => Notes::On,
				(true, true) => Notes::Asked,
			};
			let workspace_tools = workspace_fn_tools(app, folder_agent(app), &chat_id, effective, notes);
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
			prober_setup(&ProberToolContext { probe, jobs, side: LessonSide { visual: None, ..side }, protected: app.protected.clone() }, opts)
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
		let turn = LessonTurn { chat_id: "chat_a".to_owned(), teaching, side_turn: false, folder: None, look: false, learner_asks: false };
		lesson_setup(app, record, effective, turn)
	}

	/// The full instructions list what the sessions started today read, so an edit there always
	/// reaches the teacher. The other parts are listed only while they have a saved version.
	#[test]
	fn the_full_instructions_list_the_parts_new_sessions_read() {
		use std::collections::BTreeSet;

		use gs_agent::teacher::prompt_segments::all_segment_paths;

		use crate::app::prompt_segments::{prompt_segments, reset_prompt_segment, save_prompt_segment};
		use crate::turns::homework::create_homework;
		use crate::turns::lessons::{CreateLessonInput, LessonStart, create_chat, create_lesson};

		let root = scratch_dir("lesson-instruction-parts");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Calculus" })).unwrap()["id"].str_or_empty().to_owned();
		let file = json!({ "id": "f_test", "origin": "copied", "name": "Practice.pdf", "path": "Practice.pdf", "kind": "info", "contentFp": "x", "status": "ready", "addedAt": "t" });
		app.stores.spaces.save_files(&space_id, vec![file], &[]).unwrap();
		let deadline_id = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "HW6", "kind": "homework", "date": "2099-01-15" })).unwrap()["id"].str_or_empty().to_owned();
		let on_files = CreateLessonInput { space_id: Some(space_id.clone()), start: LessonStart::Files { file_ids: vec!["f_test".to_owned()], title: None }, for_deadline: None };
		let started = [create_chat(&app, "What is a limit?", Some(&space_id)).unwrap().unwrap(), create_lesson(&app, on_files).unwrap().unwrap().chat, create_homework(&app, &space_id, &deadline_id).unwrap().unwrap().chat];

		let all = all_segment_paths();
		let mark = |path: &str| format!("My version of {path}.");
		for path in &all {
			save_prompt_segment(&app, path, &mark(path)).unwrap();
		}
		let effective = app.stores.settings.effective_settings().unwrap();
		let prompts = started.map(|record| setup_of(&app, &record, &effective, false).prompt);
		let read: BTreeSet<String> = all.iter().filter(|path| prompts.iter().any(|prompt| prompt.contains(&mark(path)))).map(|path| (*path).to_owned()).collect();
		let listed = || -> BTreeSet<String> { prompt_segments(&app)["segments"].items().iter().map(|s| s["path"].str_or_empty().to_owned()).collect() };

		assert_eq!(listed().len(), all.len(), "every part with a saved version is listed");
		for path in &all {
			reset_prompt_segment(&app, path).unwrap();
		}
		assert_eq!(listed(), read);
		assert!(read.contains("study/10-study.md") && !read.contains("teacher/10-planning.md"), "{read:?}");
	}

	/// A new lesson tool fails here until lesson_steps.rs says what it is on the lesson's desk: a
	/// step or nothing.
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
		for tool in ["post_problems", "part", "read", "pdf", "read_passage", "demo", "visual"] {
			assert!(names.iter().any(|n| n == tool), "{tool} is among the lesson tools: {names:?}");
		}
		for name in &names {
			assert!(lesson_call(name, &json!({}), Some(&space_id), &AppStepNames(&app)).is_some(), "{name}");
			assert!(gs_core::session::tool_activity::classify_godspeed_tool(name).is_some(), "{name} must be classified in tool_activity");
		}
	}

	/// A refusal is a failed call, so its row in the lesson never says that something was saved.
	#[tokio::test]
	async fn a_rule_or_a_space_note_that_is_not_saved_is_a_failed_call() {
		use gs_core::records::teaching_areas::RULES_MAX;
		use gs_engine::turn::abort::Abort;

		let root = scratch_dir("lesson-refused-rule");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();
		let deadline_id = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "PA4", "kind": "homework", "date": "2099-01-15" })).unwrap()["id"].str_or_empty().to_owned();
		let homework = app.stores.chats.create_chat("PA4", Some("homework"), Some(&space_id), Some(&deadline_id), &[]).unwrap();
		for n in 0..RULES_MAX {
			save_rule_by_agent(&app, &format!("Rule {n}"), &json!({ "area": "teaching" })).unwrap();
		}
		let setup = setup_of(&app, &homework, &app.stores.settings.effective_settings().unwrap(), false);
		for (area, is_error, words) in [("teaching", true, "already has 20 rules"), ("voice", false, "\"saved\":true")] {
			let call = json!({ "id": "c1", "name": "save_rule", "arguments": { "rule": "Use Python.", "for": "every_lesson", "area": area } });
			let reply = setup.host.call(&call, &Abort::new()).await;
			assert_eq!(reply.is_error, is_error, "{area}: {reply:?}");
			assert!(reply.result["content"][0]["text"].str_or_empty().contains(words), "{area}: {reply:?}");
		}
		let rules = app.stores.settings.read_settings().unwrap().unwrap()["agent"]["rules"].clone();
		assert_eq!((rules["teaching"].items().len(), rules["voice"].clone()), (RULES_MAX, json!(["Use Python."])));

		let set_note = space_tools(&app, "spc_gone").set_note.unwrap();
		assert_eq!(set_note("Well done."), Err("This lesson's space no longer exists.".to_owned()));
	}

	#[test]
	fn a_space_with_longer_replies_drops_the_four_line_shape_from_its_lessons() {
		let root = scratch_dir("lesson-replies");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Constitutional law" })).unwrap()["id"].as_str().unwrap().to_owned();
		app.stores.spaces.update_space(&space_id, &json!({ "rules": ["Cite the case."] })).unwrap();
		let effective = app.stores.settings.effective_settings().unwrap();
		let lesson = json!({ "id": "chat_a", "kind": "study", "spaceId": space_id, "messages": [] });
		let short = every_turn_rules_for(&app, &lesson, &effective, false);
		assert!(short.contains("at most four short lines") && short.contains("- Cite the case."), "{short}");
		app.stores.spaces.update_space(&space_id, &json!({ "replies": "longer" })).unwrap();
		let longer = every_turn_rules_for(&app, &lesson, &effective, false);
		assert!(!longer.contains("four short lines") && longer.contains("- Cite the case.") && longer.contains("Never narrate setup"), "{longer}");
		let loose = every_turn_rules_for(&app, &json!({ "id": "chat_b", "kind": "study", "messages": [] }), &effective, false);
		assert!(loose.contains("at most four short lines"), "a chat in no space keeps Short");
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
			let turn = LessonTurn { chat_id: "chat_a".to_owned(), teaching, side_turn: false, folder: None, look: false, learner_asks: false };
			let figures = draws_figures(&lesson_setup(&app, &record, effective, turn));
			every_turn_rules_for(&app, &record, effective, figures).contains("`visual`")
		};
		assert!(named("study", false, &effective) && named("practice", false, &effective) && named("lesson", true, &effective));
		assert!(!named("lesson", false, &effective), "a prober has no figure tool");
		assert!(!named("homework", false, &effective), "homework with no problem list starts on the prober");
		assert!(named("homework", true, &effective), "and goes on with the teacher");
	}

	#[test]
	fn ideas_lists_only_the_picks_whose_tool_the_teacher_has() {
		let root = scratch_dir("lesson-setup-ideas-picks");
		let app = test_app(&root);
		let chat = app.stores.chats.create_chat("Sets", Some("study"), None, None, &[]).unwrap();
		let picks = |chat: &Json| ideas_picks(&app, chat).unwrap();
		let all = picks(&chat);
		assert!([IdeaPick::DrawIt, IdeaPick::ShowDemo, IdeaPick::LookItUp].iter().all(|pick| all.contains(pick)), "{all:?}");
		assert!(!all.contains(&IdeaPick::NoteThis), "no notes folder is set");
		crate::app::patch_settings_section(&app, "agent", &json!({ "tools": { "research": false } })).unwrap();
		assert!(!picks(&chat).contains(&IdeaPick::LookItUp), "switched off in Settings");
		std::fs::create_dir_all(root.join("code")).unwrap();
		let space = app.stores.spaces.create_space(&json!({ "name": "Code" })).unwrap();
		let in_folder = super::super::folder_chats::create_folder_chat(&app, "Linked lists", space["id"].as_str(), &root.join("code").to_string_lossy()).unwrap().unwrap();
		assert!(!picks(&in_folder).contains(&IdeaPick::DrawIt), "a chat begun in a folder draws nothing");
	}

	#[test]
	fn ideas_reads_without_writing_lists_note_this_with_a_notes_folder_and_keeps_quiz_me_under_a_question_to_answer() {
		let fx = crate::vault::test_support::Fixture::new(&[]);
		let chat_id = fx.app.stores.chats.create_chat("Sets", Some("study"), Some(&fx.space_id), None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		let file = fx.app.paths.chats.join(format!("{chat_id}.json"));
		let before = std::fs::read(&file).unwrap();
		let picks = |fx: &crate::vault::test_support::Fixture| ideas_picks(&fx.app, &fx.app.stores.chats.get_chat(&chat_id).unwrap()).unwrap();
		let open = picks(&fx);
		assert!(open.contains(&IdeaPick::NoteThis) && open.contains(&IdeaPick::QuizMe), "{open:?}");
		assert_eq!(std::fs::read(&file).unwrap(), before, "reading the picks wrote the chat");
		// Its first turn stamped it with the folder picked then.
		fx.app.stores.chats.set_vault_picked(&chat_id, true).unwrap();
		// `explain` is never a question the learner may pass; Quiz me skips it rather than waiting.
		let asked = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "explain", "arguments": {} }] });
		fx.app.stores.chats.save_messages(&chat_id, &[asked]).unwrap();
		let waiting = picks(&fx);
		assert!([IdeaPick::QuizMe, IdeaPick::TeachMe, IdeaPick::NoteThis].iter().all(|pick| waiting.contains(pick)), "a waiting question hides no pick: {waiting:?}");
	}

	#[test]
	fn a_plain_chat_gains_the_notes_tools_once_a_folder_is_picked_and_never_loses_them() {
		use crate::vault::change_vault;
		use crate::vault::test_support::Fixture;
		const BOTH: [&str; 2] = ["search_vault", "write_vault_note"];
		let fx = Fixture::new(&[]);
		let effective = fx.app.stores.settings.effective_settings().unwrap();
		let chat = |space: Option<&str>| fx.app.stores.chats.create_chat("Sets", Some("study"), space, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
		let said = json!({ "role": "assistant", "content": [{ "type": "text", "text": "Hello." }] });
		// An old chat: teacher messages and no stamp.
		let old = |space: Option<&str>| {
			let id = chat(space);
			fx.app.stores.chats.save_messages(&id, std::slice::from_ref(&said)).unwrap();
			id
		};
		let notes_tools = |chat_id: &str| {
			let record = fx.app.stores.chats.get_chat(chat_id).unwrap();
			let turn = LessonTurn { chat_id: chat_id.to_owned(), teaching: false, side_turn: false, folder: None, look: false, learner_asks: false };
			let setup = lesson_setup(&fx.app, &record, &effective, turn);
			setup.host.tool_names().filter(|name| matches!(*name, "search_vault" | "write_vault_note")).map(str::to_owned).collect::<Vec<_>>()
		};
		let stamp = |chat_id: &str| fx.app.stores.chats.get_chat(chat_id).unwrap()["vaultPicked"].clone();
		let space = Some(fx.space_id.as_str());

		let begun_with = chat(space);
		assert_eq!(notes_tools(&begun_with), BOTH, "begun while a folder is picked");
		let old_with = old(space);
		assert_eq!((notes_tools(&old_with), stamp(&old_with)), (BOTH.map(str::to_owned).to_vec(), json!(true)), "an old chat with a folder picked");
		let loose = chat(None);
		assert_eq!((notes_tools(&loose), stamp(&loose)), (vec!["search_vault".to_owned()], json!(true)), "a chat in no space searches and writes nothing");

		change_vault(&fx.app, &json!({ "path": null })).unwrap();
		assert_eq!(notes_tools(&begun_with), BOTH, "a cleared folder took the tools");
		assert_eq!(notes_tools(&old_with), BOTH, "a cleared folder took an old chat's tools");
		let begun_without = chat(space);
		assert!(notes_tools(&begun_without).is_empty(), "begun with no folder picked");
		let old_without = old(space);
		assert!(notes_tools(&old_without).is_empty(), "an old chat with no folder picked");
		assert_eq!((stamp(&begun_without), stamp(&old_without)), (json!(false), json!(false)), "stamped as none");

		change_vault(&fx.app, &json!({ "path": fx.vault.to_string_lossy() })).unwrap();
		for chat_id in [&begun_without, &old_without] {
			assert_eq!(notes_tools(chat_id), BOTH, "a chat stamped no did not gain the tools when a folder was picked");
			assert_eq!(stamp(chat_id), json!(true));
		}
		change_vault(&fx.app, &json!({ "path": null })).unwrap();
		assert_eq!(notes_tools(&begun_without), BOTH, "the tools it gained went again");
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
		let setup = lesson_setup(&app, &chat, &effective, LessonTurn { chat_id: chat_id.clone(), teaching: false, side_turn: false, folder: None, look: false, learner_asks: false });

		// Before moving into the space, the chat has no spaceId so read returns the generic pdf-job hint.
		let before = setup.host.call(&json!({ "id": "c1", "name": "read", "arguments": { "path": pdf_path } }), &Abort::new()).await;
		assert!(before.result["content"][0]["text"].str_or_empty().contains("dispatch a pdf job"), "{before:?}");

		// After moving the chat into the space mid-session, live lookup redirects read and grep directly to read_passage.
		app.stores.chats.set_chat_space(&chat_id, Some(&space_id), &[]).unwrap();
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
		let setup = |folder: Option<ChatFolder>| lesson_setup(&app, &chat, &effective, LessonTurn { chat_id: chat["id"].str_or_empty().to_owned(), teaching: false, side_turn: false, folder, look: false, learner_asks: false });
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

	#[tokio::test]
	async fn custom_app_data_folder_secrets_created_after_startup_are_blocked_by_all_file_tools() {
		use gs_base::config::Paths;
		use gs_base::fsx;
		use gs_engine::turn::abort::Abort;

		let root = scratch_dir("lesson-setup-custom-data-protected");
		let custom_data = root.join("Application Support/godspeed/data");
		let home = root.join("home");
		let tmp = root.join("tmp");
		let res = root.join("res");
		for dir in [&custom_data, &home, &tmp, &res] {
			std::fs::create_dir_all(dir).unwrap();
		}
		// Packaged-app layout: custom OS data folder that is not `<cwd>/data` and needs no `LH_DATA_DIR`.
		assert_ne!(custom_data, std::env::current_dir().unwrap().join("data"));
		assert_ne!(std::env::var_os("LH_DATA_DIR").as_deref(), Some(custom_data.as_os_str()));
		let app = App::new(Paths::new(custom_data.clone(), home, tmp, res), None);
		assert!(!custom_data.join("search-key").exists());

		// Write both secret files AFTER `App::new` (alongside an ordinary readable file and a home note).
		fsx::write_text_atomic(&custom_data.join("search-key"), "tvly-secret-token").unwrap();
		fsx::write_text_atomic(&custom_data.join("settings.json"), r#"{"secret":"tvly-secret-token"}"#).unwrap();
		fsx::write_text_atomic(&custom_data.join("visible.txt"), "tvly-secret-token").unwrap();
		fsx::write_text_atomic(&app.paths.home.join("note.txt"), "home-note").unwrap();
		fsx::write_text_atomic(&app.paths.home.join(".ssh/id_rsa"), "ssh-secret").unwrap();

		let chat = app.stores.chats.create_chat("Check", Some("study"), None, None, &[]).unwrap();
		let chat_id = chat["id"].str_or_empty().to_owned();
		let effective = app.stores.settings.effective_settings().unwrap();
		let setup = lesson_setup(&app, &chat, &effective, LessonTurn { chat_id, teaching: false, side_turn: false, folder: None, look: false, learner_asks: false });

		let tilde_read = setup.host.call(&json!({ "id": "c-tilde-ok", "name": "read", "arguments": { "path": "~/note.txt" } }), &Abort::new()).await;
		assert!(!tilde_read.is_error && tilde_read.result["content"][0]["text"] == Json::from("home-note"), "{tilde_read:?}");
		let tilde_ssh = setup.host.call(&json!({ "id": "c-tilde-ssh", "name": "read", "arguments": { "path": "~/.ssh/id_rsa" } }), &Abort::new()).await;
		assert!(tilde_ssh.is_error && tilde_ssh.result["content"][0]["text"] == Json::from("Access denied: ~/.ssh/id_rsa is a protected location."), "{tilde_ssh:?}");

		let data_dir = custom_data.to_string_lossy().into_owned();
		for secret in ["search-key", "settings.json"] {
			let secret_path = custom_data.join(secret).to_string_lossy().into_owned();
			let expected = format!("Access denied: {secret_path} is a protected location.");
			for (tool, args) in [
				("read", json!({ "path": secret_path })),
				("grep", json!({ "pattern": "tvly-secret-token", "path": secret_path })),
				("find", json!({ "pattern": "*", "path": secret_path })),
				("ls", json!({ "path": secret_path })),
			] {
				let res = setup.host.call(&json!({ "id": format!("c-{tool}-{secret}"), "name": tool, "arguments": args }), &Abort::new()).await;
				assert!(res.is_error, "{tool} on {secret}: {res:?}");
				assert_eq!(res.result["content"][0]["text"].str_or_empty(), expected, "{tool} on {secret}");
			}
		}

		let ls_out = setup.host.call(&json!({ "id": "c-ls-dir", "name": "ls", "arguments": { "path": data_dir } }), &Abort::new()).await;
		let ls_text = ls_out.result["content"][0]["text"].str_or_empty();
		assert!(ls_text.contains("visible.txt") && !ls_text.contains("search-key") && !ls_text.contains("settings.json"), "{ls_text}");

		let find_out = setup.host.call(&json!({ "id": "c-find-dir", "name": "find", "arguments": { "pattern": "*", "path": data_dir } }), &Abort::new()).await;
		let find_text = find_out.result["content"][0]["text"].str_or_empty();
		assert!(find_text.contains("visible.txt") && !find_text.contains("search-key") && !find_text.contains("settings.json"), "{find_text}");

		let grep_out = setup.host.call(&json!({ "id": "c-grep-dir", "name": "grep", "arguments": { "pattern": "tvly-secret-token", "path": data_dir } }), &Abort::new()).await;
		let grep_text = grep_out.result["content"][0]["text"].str_or_empty();
		assert!(grep_text.contains("visible.txt") && !grep_text.contains("search-key") && !grep_text.contains("settings.json"), "{grep_text}");
	}
}
