//! The app's keyboard actions in one list, each with its words, where it works and its key. The
//! keys that fire are bound here, in the frame; the others belong to one surface and are only
//! listed. `mod` is ⌘ on the Mac and Ctrl elsewhere.

use gpui_kit::{Action, App, KeyBinding, KeyBindingContextPredicate};

gpui_kit::actions!(godspeed, [OpenSettings, SearchLessons, GoToGraph, Study, ToggleFileTree, ToggleRightColumn, RenameLesson, ToggleThinking, Find, ShowShortcuts, Back, Forward, Dismiss]);

/// The frame's key context, where every key of the list is bound.
pub(crate) const FRAME: &str = "Frame";

/// Where an action works, as today's list groups it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
	Global,
	Chat,
}

impl Scope {
	/// The groups in the shortcuts list's order.
	pub(crate) const ALL: [Scope; 2] = [Scope::Global, Scope::Chat];

	/// Its group's head in the shortcuts list.
	pub(crate) fn title(self) -> &'static str {
		match self {
			Scope::Global => "Everywhere",
			Scope::Chat => "In a lesson",
		}
	}
}

pub(crate) struct KeyAction {
	pub(crate) id: &'static str,
	pub(crate) label: &'static str,
	pub(crate) scope: Scope,
	/// Its key as today's list writes it: `mod+shift+f`, `?`, `1-9`.
	pub(crate) key: &'static str,
	/// The action the key fires; none for a key that is only listed.
	fires: Option<fn() -> Box<dyn Action>>,
	/// Only the Mac has the key.
	mac_only: bool,
}

impl KeyAction {
	/// Whether this system has the key.
	pub(crate) fn here(&self) -> bool {
		!self.mac_only || cfg!(target_os = "macos")
	}

	/// Its key in gpui's words: `mod+shift+f` is `secondary-shift-f`, which gpui reads as ⌘ on the
	/// Mac and Ctrl elsewhere.
	pub(crate) fn gpui_keys(&self) -> String {
		self.key.split('+').map(|part| if part == "mod" { "secondary" } else { part }).collect::<Vec<_>>().join("-")
	}

	/// The action its key fires, for a control that fires it too.
	pub(crate) fn fired(&self) -> Option<Box<dyn Action>> {
		self.fires.map(|make| make())
	}
}

const fn fires(id: &'static str, label: &'static str, scope: Scope, key: &'static str, action: fn() -> Box<dyn Action>) -> KeyAction {
	KeyAction { id, label, scope, key, fires: Some(action), mac_only: false }
}

const fn listed(id: &'static str, label: &'static str, scope: Scope, key: &'static str) -> KeyAction {
	KeyAction { id, label, scope, key, fires: None, mac_only: false }
}

/// A key of the Mac's Go menu in today's app.
const fn mac_menu(id: &'static str, label: &'static str, key: &'static str, action: fn() -> Box<dyn Action>) -> KeyAction {
	KeyAction { id, label, scope: Scope::Global, key, fires: Some(action), mac_only: true }
}

pub(crate) static ACTIONS: [KeyAction; 20] = [
	fires("open-settings", "Open Settings", Scope::Global, "mod+,", || Box::new(OpenSettings)),
	fires("sessions-search", "Search sessions", Scope::Global, "mod+shift+f", || Box::new(SearchLessons)),
	fires("jump-graph", "Go to Graph", Scope::Global, "mod+g", || Box::new(GoToGraph)),
	fires("new-session", "Study", Scope::Global, "mod+n", || Box::new(Study)),
	fires("toggle-file-tree", "Show or hide File Tree", Scope::Global, "mod+b", || Box::new(ToggleFileTree)),
	fires("toggle-right-column", "Show or hide right column", Scope::Global, "mod+alt+b", || Box::new(ToggleRightColumn)),
	fires("rename-session", "Rename lesson", Scope::Chat, "f2", || Box::new(RenameLesson)),
	fires("toggle-user-thinking", "Show or hide all your thinking", Scope::Chat, "mod+t", || Box::new(ToggleThinking)),
	fires("find", "Find", Scope::Global, "mod+f", || Box::new(Find)),
	fires("shortcuts", "Show keyboard shortcuts", Scope::Global, "?", || Box::new(ShowShortcuts)),
	listed("question-focus", "Move between your thinking and the answers", Scope::Chat, "tab"),
	listed("question-next-row", "Next answer", Scope::Chat, "arrowdown"),
	listed("question-prev-row", "Previous answer", Scope::Chat, "arrowup"),
	listed("question-pick-row", "Pick answer", Scope::Chat, "space"),
	listed("question-submit", "Submit answer", Scope::Chat, "enter"),
	listed("question-pick-number", "Pick an answer by its number", Scope::Chat, "1-9"),
	listed("calculator-keep", "Keep the calculator's answer, shown after a sum ending in =", Scope::Chat, "tab"),
	listed("page-magnify", "Magnify the page, or pinch", Scope::Global, "mod+scroll"),
	mac_menu("back", "Back", "mod+[", || Box::new(Back)),
	mac_menu("forward", "Forward", "mod+]", || Box::new(Forward)),
];

/// The action `id` of the list.
pub(crate) fn action(id: &str) -> Option<&'static KeyAction> {
	ACTIONS.iter().find(|action| action.id == id)
}

/// Binds every key of the list that fires, and Esc, in the frame. A key with no modifier fires
/// only while no field has the keys, so it types there. One with a modifier fires in a field too,
/// ahead of the field's own key for it (a field takes ⌘F, ⌘⇧F, ⌘[ and ⌘] for itself), as
/// today's app gives those keys to the app in its fields.
pub(crate) fn bind(cx: &mut App) {
	let mut bindings = vec![KeyBinding::new("escape", Dismiss, Some(FRAME))];
	for action in ACTIONS.iter().filter(|action| action.here()) {
		let Some(make) = action.fires else { continue };
		let bare = !action.key.contains('+');
		let context = if bare { format!("{FRAME} && !Input") } else { format!("{FRAME} || Input") };
		let bound = KeyBindingContextPredicate::parse(&context).map_err(|err| err.to_string()).and_then(|context| KeyBinding::load(&action.gpui_keys(), make(), Some(context.into()), false, None, cx).map_err(|err| err.to_string()));
		match bound {
			Ok(binding) => bindings.push(binding),
			Err(err) => eprintln!("[keymap] couldn't bind {} to {}: {err}", action.key, action.id),
		}
	}
	cx.bind_keys(bindings);
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_action_is_listed_once_and_its_key_reads_as_gpui_writes_it() {
		let ids: std::collections::HashSet<&str> = ACTIONS.iter().map(|action| action.id).collect();
		assert_eq!(ids.len(), ACTIONS.len());
		let keys = |id| action(id).map(KeyAction::gpui_keys);
		assert_eq!(keys("sessions-search").as_deref(), Some("secondary-shift-f"));
		assert_eq!(keys("toggle-right-column").as_deref(), Some("secondary-alt-b"));
		assert_eq!(keys("shortcuts").as_deref(), Some("?"));
	}
}
