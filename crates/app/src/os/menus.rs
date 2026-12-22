//! Native GPUI application menus: godspeed, File (Mac), Edit, View, Go (Mac), Window, and Help. Menu items
//! dispatch through `kit::keymap` actions and the menu-specific actions defined here, so shortcuts
//! appear natively in the menu bar and fire identically from keyboard or menu click.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input;
use gpui_kit::{Action, App, Context, KeyBinding, KeyBindingContextPredicate, Menu, MenuItem, OsAction, Window};

use super::{bug_report, open};
use crate::frame::Frame;
use crate::frame::window::MainWindow;
#[cfg(target_os = "macos")]
use crate::kit::keymap::{Back, Forward};
use crate::kit::keymap::{GoToGraph, OpenSettings, SearchChats, ShowShortcuts, Study};
use crate::pages::{Place, SpacePage};

/// Callback that brings the main window forward or opens a fresh one, so what the learner picked
/// can run on its `Frame` at once (`frame::window::bring_or_open` says when it may be called).
pub(crate) type EnsureWindow = Rc<dyn Fn(&mut App) -> Option<MainWindow>>;

gpui_kit::actions!(
	godspeed_menu,
	[
		AboutApp,
		CheckForUpdates,
		OpenGodspeedFolder,
		ReportBug,
		ZoomReset,
		ZoomIn,
		ZoomOut,
		ToggleFullScreen,
		MinimizeWindow,
		ZoomWindow,
		CloseWindow,
		BringAllToFront,
		HideApp,
		HideOthers,
		GoProgress,
		Quit,
	]
);

/// Binds menu-only keyboard shortcuts (zoom ladder, quit, fullscreen, Mac hide/minimize) without
/// altering `kit::keymap::ACTIONS` (the shortcuts list).
pub(crate) fn bind_menu_keys(cx: &mut App) {
	let frame_or_input = KeyBindingContextPredicate::parse("Frame || Input").ok().map(Rc::new);
	let mut bindings = Vec::new();
	let mut push = |key: &str, action: Box<dyn Action>, context: Option<Rc<KeyBindingContextPredicate>>| match KeyBinding::load(key, action, context, false, None, cx) {
		Ok(binding) => bindings.push(binding),
		Err(err) => eprintln!("[menus] couldn't bind {key}: {err}"),
	};
	push("secondary-q", Box::new(Quit), None);
	push("secondary-0", Box::new(ZoomReset), frame_or_input.clone());
	push("secondary-=", Box::new(ZoomIn), frame_or_input.clone());
	push("secondary-+", Box::new(ZoomIn), frame_or_input.clone());
	push("secondary--", Box::new(ZoomOut), frame_or_input.clone());
	#[cfg(target_os = "macos")]
	{
		push("secondary-h", Box::new(HideApp), None);
		push("alt-secondary-h", Box::new(HideOthers), None);
		push("ctrl-cmd-f", Box::new(ToggleFullScreen), frame_or_input.clone());
		push("secondary-m", Box::new(MinimizeWindow), frame_or_input);
	}
	#[cfg(not(target_os = "macos"))]
	{
		push("f11", Box::new(ToggleFullScreen), frame_or_input);
	}
	cx.bind_keys(bindings);
}

/// Builds the platform-appropriate top-level application menu list.
pub(crate) fn build_menus() -> Vec<Menu> {
	let app_menu = build_app_menu();
	let edit_menu = build_edit_menu();
	let view_menu = build_view_menu();
	let window_menu = build_window_menu();
	let help_menu = build_help_menu();

	#[cfg(target_os = "macos")]
	{
		vec![app_menu, build_file_menu(), edit_menu, view_menu, build_go_menu(), window_menu, help_menu]
	}
	#[cfg(not(target_os = "macos"))]
	{
		vec![app_menu, edit_menu, view_menu, window_menu, help_menu]
	}
}

fn build_app_menu() -> Menu {
	#[cfg(target_os = "macos")]
	let items = vec![
		MenuItem::action("About godspeed", AboutApp),
		MenuItem::action("Settings…", OpenSettings),
		MenuItem::action("Check for Updates…", CheckForUpdates),
		MenuItem::separator(),
		MenuItem::action("Hide godspeed", HideApp),
		MenuItem::action("Hide Others", HideOthers),
		MenuItem::separator(),
		MenuItem::action("Quit godspeed", Quit),
	];
	#[cfg(not(target_os = "macos"))]
	let items = vec![
		MenuItem::action("About godspeed", AboutApp),
		MenuItem::action("Check for Updates…", CheckForUpdates),
		MenuItem::separator(),
		MenuItem::action("Quit godspeed", Quit),
	];
	Menu::new("godspeed").items(items)
}

#[cfg(target_os = "macos")]
fn build_file_menu() -> Menu {
	Menu::new("File").items(vec![
		MenuItem::action("Study", Study),
		MenuItem::action("Search Chats", SearchChats),
		MenuItem::separator(),
		MenuItem::action("Open godspeed Folder", OpenGodspeedFolder),
	])
}

fn build_edit_menu() -> Menu {
	#[cfg(not(target_os = "linux"))]
	let items = vec![
		MenuItem::os_action("Undo", input::Undo, OsAction::Undo),
		MenuItem::os_action("Redo", input::Redo, OsAction::Redo),
		MenuItem::separator(),
		MenuItem::os_action("Cut", input::Cut, OsAction::Cut),
		MenuItem::os_action("Copy", input::Copy, OsAction::Copy),
		MenuItem::os_action("Paste", input::Paste, OsAction::Paste),
		MenuItem::os_action("Select All", input::SelectAll, OsAction::SelectAll),
	];
	#[cfg(target_os = "linux")]
	let items = vec![
		MenuItem::os_action("Cut", input::Cut, OsAction::Cut),
		MenuItem::os_action("Copy", input::Copy, OsAction::Copy),
		MenuItem::os_action("Paste", input::Paste, OsAction::Paste),
		MenuItem::os_action("Select All", input::SelectAll, OsAction::SelectAll),
	];
	Menu::new("Edit").items(items)
}

fn build_view_menu() -> Menu {
	Menu::new("View").items(vec![
		MenuItem::action("Actual Size", ZoomReset),
		MenuItem::action("Zoom In", ZoomIn),
		MenuItem::action("Zoom Out", ZoomOut),
		MenuItem::separator(),
		MenuItem::action("Toggle Full Screen", ToggleFullScreen),
	])
}

#[cfg(target_os = "macos")]
fn build_go_menu() -> Menu {
	Menu::new("Go").items(vec![
		MenuItem::action("Back", Back),
		MenuItem::action("Forward", Forward),
		MenuItem::separator(),
		MenuItem::action("Study", Study),
		MenuItem::action("Graph", GoToGraph),
		MenuItem::action("Progress", GoProgress),
	])
}

fn build_window_menu() -> Menu {
	#[cfg(target_os = "macos")]
	let items = vec![
		MenuItem::action("Minimize", MinimizeWindow),
		MenuItem::action("Zoom", ZoomWindow),
		MenuItem::separator(),
		MenuItem::action("Bring All to Front", BringAllToFront),
	];
	#[cfg(not(target_os = "macos"))]
	let items = vec![
		MenuItem::action("Minimize", MinimizeWindow),
		MenuItem::action("Close Window", CloseWindow),
	];
	Menu::new("Window").items(items)
}

fn build_help_menu() -> Menu {
	Menu::new("Help").items(vec![
		MenuItem::action("Keyboard Shortcuts", ShowShortcuts),
		MenuItem::separator(),
		MenuItem::action("Report a Bug…", ReportBug),
	])
}

/// Installs the native menus and global app-level action handlers on `Mode::Shown`.
pub(crate) fn install(app: Arc<gs_services::App>, ensure_window: EnsureWindow, cx: &mut App) {
	cx.set_menus(build_menus());
	cx.on_action(|_: &Quit, cx| cx.quit());
	cx.on_action(|_: &HideApp, cx| cx.hide());
	cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
	cx.on_action(|_: &ReportBug, _| bug_report::open());

	let folder_app = app.clone();
	cx.on_action(move |_: &OpenGodspeedFolder, _| open_godspeed_folder(folder_app.clone()));

	register_reopen_handlers(&ensure_window, cx);
}

/// Registers global handlers for the menu actions that need the main window. A menu item gets here
/// when the main window does not have the focus: on the Mac it can be closed, in the Dock, or
/// behind a demo's window. It then comes forward, or opens, and runs the action.
pub(crate) fn register_reopen_handlers(ensure_window: &EnsureWindow, cx: &mut App) {
	reopen_and_run::<BringAllToFront>(ensure_window, |_, _, _| {}, cx);
	reopen_and_run::<AboutApp>(ensure_window, Frame::show_about, cx);
	reopen_and_run::<OpenSettings>(ensure_window, |frame, _, cx| frame.go(Place::Settings, cx), cx);
	reopen_and_run::<CheckForUpdates>(ensure_window, |frame, _, cx| frame.open_settings_and_check_updates(cx), cx);
	reopen_and_run::<Study>(ensure_window, |frame, window, cx| frame.go_study(window, cx), cx);
	reopen_and_run::<SearchChats>(ensure_window, Frame::show_search, cx);
	reopen_and_run::<GoToGraph>(ensure_window, |frame, _, cx| frame.go_space_page(SpacePage::Graph, cx), cx);
	reopen_and_run::<GoProgress>(ensure_window, |frame, _, cx| frame.go_space_page(SpacePage::Progress, cx), cx);
	reopen_and_run::<ShowShortcuts>(ensure_window, Frame::show_shortcuts, cx);
}

fn reopen_and_run<A: Action>(
	ensure_window: &EnsureWindow,
	run: impl Fn(&mut Frame, &mut Window, &mut Context<Frame>) + 'static,
	cx: &mut App,
) {
	let ensure = ensure_window.clone();
	let run = Rc::new(run);
	cx.on_action(move |_: &A, cx| {
		let (ensure, run) = (ensure.clone(), run.clone());
		// An action no part of the main window took still arrives inside that window's update.
		cx.defer(move |cx| {
			if let Some(MainWindow { window, frame, .. }) = ensure(cx)
				&& let Err(err) = window.update(cx, |_, window, cx| frame.update(cx, |frame, cx| run(frame, window, cx)))
			{
				eprintln!("[menus] couldn't run a menu item in the window: {err}");
			}
		});
	});
}

/// Opens the configured godspeed folder off the main thread via `os::open::open_path`.
pub(crate) fn open_godspeed_folder(app: Arc<gs_services::App>) {
	std::thread::spawn(move || {
		let Some(folder) = gs_services::app::agent_folder::set_up_folder(&app) else {
			eprintln!("[menu] the godspeed folder is not set up yet");
			return;
		};
		if let Err(err) = open::open_path(&folder) {
			eprintln!("[menu] cannot open the godspeed folder: {err}");
		}
	});
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn menu_bar_structure_matches_platform_and_omits_browser_devtools() {
		let menus = build_menus();
		let names: Vec<&str> = menus.iter().map(|m| m.name.as_ref()).collect();
		#[cfg(target_os = "macos")]
		assert_eq!(names, ["godspeed", "File", "Edit", "View", "Go", "Window", "Help"]);
		#[cfg(not(target_os = "macos"))]
		assert_eq!(names, ["godspeed", "Edit", "View", "Window", "Help"]);

		let view = menus.iter().find(|m| m.name.as_ref() == "View").expect("View menu missing");
		let view_labels: Vec<&str> = view
			.items
			.iter()
			.filter_map(|item| match item {
				MenuItem::Action { name, .. } => Some(name.as_ref()),
				_ => None,
			})
			.collect();
		assert_eq!(view_labels, ["Actual Size", "Zoom In", "Zoom Out", "Toggle Full Screen"]);
		assert!(!view_labels.iter().any(|l| l.contains("Reload") || l.contains("Developer")));
	}
}
