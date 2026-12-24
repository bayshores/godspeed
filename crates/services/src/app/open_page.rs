//! open_page: the agent opens a page in the learner's window, even with Follow off. The open is
//! an activity entry marked `open`, which the window shows unless the learner has unsent lesson
//! text, a running mock or a dialog (then Follow's slip offers Go to), and the shell brings the window
//! forward, made again on that page when it was closed.

use std::sync::Arc;

use gs_agent::tools::open_page::OpenPage;
use gs_core::contracts::space::UNSORTED;
use gs_core::spaces::space_tools::{OPEN_PAGES, ToolOutcome};
use gs_json::{Json, json};

use super::agent_actions::note_agent_action;
use super::settings_record::teacher_name;
use super::window_page::{WindowPage, window_page};
use crate::App;
use crate::spaces::{deadline_with_space, update_space};
use crate::spaces::space_actions::{CLOSED_SPACE, no_space_text};

/// Where an open goes: the window's path, its space, the page's name for the activity entry, and
/// the item Follow lights there (the space's tab, always shown).
#[derive(Debug, PartialEq)]
struct PageTarget {
	path: String,
	space_id: Option<String>,
	name: String,
	target: Json,
}

/// The space page's path and name.
fn space_page(page: &str) -> Option<(&'static str, &'static str)> {
	Some(match page {
		"progress" => ("/space", "Progress"),
		"files" => ("/space/files", "Files"),
		"deadlines" => ("/space/deadlines", "Deadlines"),
		"graph" => ("/graph", "Graph"),
		_ => return None,
	})
}

fn space_target(space_id: Option<&str>) -> Json {
	space_id.map_or(Json::Null, |id| json!({ "kind": "space", "id": id }))
}

/// The page `args` asks for (`page`, and `space_id`, `deadline_id` or `lesson_id`), checked; Err
/// holds the refusal.
fn page_for(app: &App, args: &Json) -> Result<PageTarget, String> {
	let page = args["page"].str_or_empty();
	if let Some((path, name)) = space_page(page) {
		let space_id = args["space_id"].as_str().filter(|id| *id != "none");
		let Some(space_id) = space_id else {
			// The facts in no space have a graph of their own, and nothing else.
			if page != "graph" {
				return Err(format!("{name} needs a space_id."));
			}
			return Ok(PageTarget { path: path.to_owned(), space_id: None, name: format!("{UNSORTED}'s {name}"), target: Json::Null });
		};
		let space = app.stores.spaces.get_space(space_id).ok_or_else(|| no_space_text(space_id))?;
		if space["closed"].truthy() {
			return Err(CLOSED_SPACE.to_owned());
		}
		let name = format!("{}'s {name}", space["name"].str_or_empty());
		return Ok(PageTarget { path: path.to_owned(), space_id: Some(space_id.to_owned()), name, target: space_target(Some(space_id)) });
	}
	if page == "lesson" {
		let Some(lesson_id) = args["lesson_id"].as_str() else { return Err("lesson needs a lesson_id.".to_owned()) };
		let lesson = app.stores.chats.get_chat(lesson_id).ok_or_else(|| format!("No lesson \"{lesson_id}\". Use list_lessons."))?;
		let space_id = lesson["spaceId"].as_str().map(str::to_owned);
		let name = lesson["title"].str_or_empty().to_owned();
		return Ok(PageTarget { path: format!("/chat/{lesson_id}"), target: space_target(space_id.as_deref()), space_id, name });
	}
	if page != "deadline" {
		return Err(format!("There is no {page} page. Pick one of {}.", OPEN_PAGES.join(", ")));
	}
	let Some(deadline_id) = args["deadline_id"].as_str() else { return Err("deadline needs a deadline_id.".to_owned()) };
	let found = deadline_with_space(app, deadline_id).ok_or_else(|| format!("No deadline \"{deadline_id}\". Use read_space."))?;
	let space_id = found["spaceId"].str_or_empty().to_owned();
	if app.stores.spaces.get_space(&space_id).is_some_and(|s| s["closed"].truthy()) {
		return Err(CLOSED_SPACE.to_owned());
	}
	let name = found["deadline"]["name"].str_or_empty().to_owned();
	Ok(PageTarget { path: format!("/space/deadline/{deadline_id}"), target: space_target(Some(&space_id)), space_id: Some(space_id), name })
}

/// The pages that show the window's own space.
const SPACE_PAGES: [&str; 4] = ["/space", "/space/files", "/space/deadlines", "/graph"];

/// What the agent hears when the window shows this page already.
fn already_there(page: &PageTarget, here: Option<&WindowPage>) -> Option<&'static str> {
	let here = here?;
	let same_space = !SPACE_PAGES.contains(&page.path.as_str()) || here.space_id == page.space_id;
	(here.path == page.path && same_space).then_some("The learner is already on that page, so nothing moved.")
}

/// The page as the shell sends a window it made again there: with its space, so the window
/// switches to it first.
fn with_space(page: &PageTarget) -> String {
	format!("{}?space={}", page.path, page.space_id.as_deref().unwrap_or("none"))
}

/// Opens the page for `caller`; the answer says where it went.
pub(crate) fn open_page(app: &App, caller: Option<&str>, args: &Json) -> ToolOutcome {
	let page = match page_for(app, args) {
		Ok(page) => page,
		Err(refused) => return ToolOutcome::Err(refused),
	};
	let here = window_page(app);
	let there = already_there(&page, here.as_ref());
	let action = json!({ "label": format!("Opening {}", page.name), "spaceId": page.space_id, "target": page.target, "page": page.path, "open": true });
	note_agent_action(app, caller, &action);
	if let Some(shell) = &app.shell {
		shell.send(gs_shell_rpc::ToShell::ShowWindow { page: with_space(&page), learner_asked: false });
	}
	let said = there.unwrap_or("Sent to the godspeed window; it may offer Go to instead if the learner is typing.");
	ToolOutcome::Ok { value: json!({ "page": page.name, "note": said }), changes: Vec::new() }
}

/// Brings the window forward on chat `chat_id`, for the learner's `/open` in a terminal: no
/// activity entry, since the learner asked, and its space is reopened when it is closed. Err says
/// why not, for the log.
pub fn bring_chat_forward(app: &Arc<App>, chat_id: &str) -> Result<(), String> {
	let page = page_for(app, &json!({ "page": "lesson", "lesson_id": chat_id }))?;
	let shell = app.shell.as_ref().ok_or("this run has no window")?;
	if let Some(space_id) = &page.space_id
		&& app.stores.spaces.get_space(space_id).is_some_and(|space| space["closed"].truthy())
		&& let Err(failure) = update_space(app, space_id, &json!({ "closed": false }))
	{
		eprintln!("[open page] {chat_id}: its space {space_id} was not reopened: {}", failure.error);
	}
	shell.send(gs_shell_rpc::ToShell::ShowWindow { page: with_space(&page), learner_asked: true });
	Ok(())
}

/// open_page for a lesson's teacher, named as the teacher.
pub(crate) fn agent_open_page(app: &Arc<App>) -> OpenPage {
	let app = app.clone();
	Arc::new(move |args| match open_page(&app, Some(&teacher_name(&app)), args) {
		ToolOutcome::Ok { value, .. } => Ok(value["note"].str_or_empty().to_owned()),
		ToolOutcome::Err(refused) => Err(refused),
	})
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::app::agent_actions::recent_agent_actions;
	use crate::app::test_support::{scratch_dir, test_app, test_app_with_shell};

	fn note(outcome: ToolOutcome) -> String {
		match outcome {
			ToolOutcome::Ok { value, .. } => value["note"].str_or_empty().to_owned(),
			ToolOutcome::Err(error) => panic!("{error}"),
		}
	}

	fn refused(app: &App, args: Json) -> String {
		match open_page(app, None, &args) {
			ToolOutcome::Err(error) => error,
			ToolOutcome::Ok { value, .. } => panic!("opened {value:?}"),
		}
	}

	#[test]
	fn every_page_has_its_path_space_and_a_target_the_window_always_shows() {
		let root = scratch_dir("open-page-paths");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		let deadline_id = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "HW6", "kind": "homework", "date": "2099-01-15" })).unwrap()["id"].str_or_empty().to_owned();
		let lesson_id = app.stores.chats.create_chat("Sums", Some("study"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let tab = json!({ "kind": "space", "id": space_id });
		let cases = [
			(json!({ "page": "graph" }), "/graph", None, "Unsorted's Graph", Json::Null),
			(json!({ "page": "progress", "space_id": space_id }), "/space", Some(&space_id), "CSE 21's Progress", tab.clone()),
			(json!({ "page": "files", "space_id": space_id }), "/space/files", Some(&space_id), "CSE 21's Files", tab.clone()),
			(json!({ "page": "deadlines", "space_id": space_id }), "/space/deadlines", Some(&space_id), "CSE 21's Deadlines", tab.clone()),
			(json!({ "page": "graph", "space_id": space_id }), "/graph", Some(&space_id), "CSE 21's Graph", tab.clone()),
			(json!({ "page": "deadline", "deadline_id": deadline_id }), &format!("/space/deadline/{deadline_id}"), Some(&space_id), "HW6", tab.clone()),
			(json!({ "page": "lesson", "lesson_id": lesson_id }), &format!("/chat/{lesson_id}"), Some(&space_id), "Sums", tab),
		];
		for (args, path, space, name, target) in cases {
			let page = page_for(&app, &args).unwrap();
			assert_eq!((page.path.as_str(), page.space_id.as_ref(), page.name.as_str(), &page.target), (path, space, name, &target), "{args:?}");
		}
		let page = page_for(&app, &json!({ "page": "files", "space_id": space_id })).unwrap();
		assert_eq!(with_space(&page), format!("/space/files?space={space_id}"));
		assert_eq!(with_space(&page_for(&app, &json!({ "page": "graph" })).unwrap()), "/graph?space=none");
	}

	#[test]
	fn each_refusal_says_what_to_fix() {
		let root = scratch_dir("open-page-refusals");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		assert_eq!(refused(&app, json!({ "page": "progress", "space_id": "spc_gone" })), "No space \"spc_gone\". Use list_spaces.");
		assert_eq!(refused(&app, json!({ "page": "files" })), "Files needs a space_id.");
		assert_eq!(refused(&app, json!({ "page": "progress" })), "Progress needs a space_id.", "every page but the graph of the facts in no space is a space's");
		assert_eq!(refused(&app, json!({ "page": "home" })), "There is no home page. Pick one of progress, files, deadlines, graph, deadline, lesson.", "Home is gone");
		assert_eq!(refused(&app, json!({ "page": "deadlines", "space_id": "none" })), "Deadlines needs a space_id.");
		assert_eq!(refused(&app, json!({ "page": "deadline", "deadline_id": "ddl_gone" })), "No deadline \"ddl_gone\". Use read_space.");
		assert_eq!(refused(&app, json!({ "page": "deadline" })), "deadline needs a deadline_id.");
		assert_eq!(refused(&app, json!({ "page": "cheat_sheet", "deadline_id": "ddl_x" })), "There is no cheat_sheet page. Pick one of progress, files, deadlines, graph, deadline, lesson.");
		assert_eq!(refused(&app, json!({ "page": "lesson" })), "lesson needs a lesson_id.");
		assert_eq!(refused(&app, json!({ "page": "lesson", "lesson_id": "chat_gone" })), "No lesson \"chat_gone\". Use list_lessons.");
		app.stores.spaces.update_space(&space_id, &json!({ "closed": true })).unwrap();
		assert_eq!(refused(&app, json!({ "page": "files", "space_id": space_id })), CLOSED_SPACE);
		assert!(recent_agent_actions(&app).is_empty(), "nothing refused is opened");
	}

	#[test]
	fn a_chat_comes_forward_in_the_window_on_its_own_page_with_its_space() {
		let root = scratch_dir("open-page-chat");
		let (app, mut shell) = test_app_with_shell(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();
		let chat_id = app.stores.chats.create_chat("Pointers", None, Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		bring_chat_forward(&app, &chat_id).unwrap();
		let Ok(gs_shell_rpc::ToShell::ShowWindow { page, learner_asked: true }) = shell.try_recv() else { panic!("the window was not asked to come forward") };
		assert_eq!(page, format!("/chat/{chat_id}?space={space_id}"));
		assert!(recent_agent_actions(&app).is_empty(), "the learner's own open is no teacher's action");
		assert!(bring_chat_forward(&app, "chat_gone").is_err() && shell.try_recv().is_err(), "a chat that is gone stays shut");
		let windowless = test_app(&root.join("windowless"));
		let alone = windowless.stores.chats.create_chat("Alone", None, None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		assert_eq!(bring_chat_forward(&windowless, &alone), Err("this run has no window".to_owned()));
	}

	#[tokio::test]
	async fn the_learners_own_open_brings_a_chats_closed_space_back() {
		let root = scratch_dir("open-page-closed-space");
		let (app, mut shell) = test_app_with_shell(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 29" })).unwrap()["id"].str_or_empty().to_owned();
		let chat_id = app.stores.chats.create_chat("Pointers", None, Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let space = |app: &App| app.stores.spaces.get_space(&space_id).unwrap();
		let open = space(&app);
		bring_chat_forward(&app, &chat_id).unwrap();
		assert_eq!(space(&app), open, "an open space is not written");

		app.stores.spaces.update_space(&space_id, &json!({ "closed": true })).unwrap();
		note(open_page(&app, None, &json!({ "page": "lesson", "lesson_id": chat_id })));
		assert!(space(&app)["closed"].truthy(), "the teacher's open leaves the space closed");
		let windowless = test_app(&root);
		assert!(bring_chat_forward(&windowless, &chat_id).is_err());
		assert!(space(&windowless)["closed"].truthy(), "with no window nothing opens, so the space stays closed");
		while shell.try_recv().is_ok() {}
		bring_chat_forward(&app, &chat_id).unwrap();
		assert!(!space(&app)["closed"].truthy(), "the space is open again");
		assert!(matches!(shell.try_recv(), Ok(gs_shell_rpc::ToShell::ShowWindow { learner_asked: true, .. })), "and the window comes forward");
	}

	fn set_window(app: &App, page: Option<WindowPage>) {
		*app.misc.window_page.lock() = page;
	}

	#[test]
	fn the_agent_hears_where_it_went_and_asked_twice_it_opens_twice() {
		let root = scratch_dir("open-page-notes");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		let deadline_id = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "Midterm", "kind": "exam", "date": "2099-01-15" })).unwrap()["id"].str_or_empty().to_owned();
		let deadline = json!({ "page": "deadline", "deadline_id": deadline_id });
		assert_eq!(note(open_page(&app, Some("Claude Code"), &deadline)), "Sent to the godspeed window; it may offer Go to instead if the learner is typing.");
		note(open_page(&app, Some("Claude Code"), &deadline));
		let opens: Vec<Json> = recent_agent_actions(&app).into_iter().filter(|a| a["label"].as_str() == Some("Opening Midterm")).collect();
		assert_eq!(opens.len(), 2);
		assert_eq!(opens[0]["open"], json!(true));

		let files = json!({ "page": "files", "space_id": space_id });
		set_window(&app, Some(WindowPage { path: "/space/files".to_owned(), space_id: None }));
		assert!(note(open_page(&app, None, &files)).starts_with("Sent to"), "another space's Files");
		set_window(&app, Some(WindowPage { path: "/space/files".to_owned(), space_id: Some(space_id.clone()) }));
		assert_eq!(note(open_page(&app, None, &files)), "The learner is already on that page, so nothing moved.");
	}
}
