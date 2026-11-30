//! Today's addresses (`src/frontend/routes/router.tsx`) and the places they lead to, both ways. A
//! space's page carries its space beside its path, as the services' window page and a page the
//! teacher opens do. `tests/repo/rust-twins.test.ts` holds `ROUTES` equal to router.tsx.

use gpui_kit::SharedString;

use crate::pages::{Place, SpacePage};

/// What an address leads to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
	Home,
	Study,
	Ask,
	Settings,
	Graph,
	Progress,
	Files,
	Deadlines,
	Plugin,
	Deadline,
	CheatSheet,
	Mock,
	Lesson,
}

/// Every address of the window in today's app, in router.tsx's order. A part that starts with `:`
/// stands for any one part, and one that ends with `?` may be left out.
const ROUTES: [(&str, Route); 13] = [
	("/", Route::Home),
	("/new", Route::Study),
	("/ask/:id?", Route::Ask),
	("/settings", Route::Settings),
	("/graph", Route::Graph),
	("/space", Route::Progress),
	("/space/files", Route::Files),
	("/space/deadlines", Route::Deadlines),
	("/space/plugin/:id", Route::Plugin),
	("/space/deadline/:id", Route::Deadline),
	("/space/deadline/:id/cheat-sheet", Route::CheatSheet),
	("/space/mock/:spaceId/:mockId", Route::Mock),
	("/chat/:id", Route::Lesson),
];

/// The place `path` leads to in `space` (none, empty or "none": no space), as an opened page or the
/// window page names it. An address that leads to no page is gone.
pub(crate) fn place_of(path: &str, space: Option<&str>) -> Place {
	let path = path.split(['?', '#']).next().unwrap_or_default();
	let space: Option<SharedString> = space.filter(|id| !id.is_empty() && *id != "none").map(|id| id.to_owned().into());
	ROUTES.iter().find_map(|(pattern, route)| parts(pattern, path).map(|parts| place(*route, &parts, space.clone()))).flatten().unwrap_or_else(|| Place::Gone(path.to_owned().into()))
}

/// The parts of `path` that `pattern`'s `:` parts stand for, when the two match.
fn parts(pattern: &str, path: &str) -> Option<Vec<SharedString>> {
	let path = match path.trim_end_matches('/') {
		"" => "/",
		trimmed => trimmed,
	};
	let (pattern, path): (Vec<&str>, Vec<&str>) = (pattern.split('/').collect(), path.split('/').collect());
	let last_may_be_left_out = pattern.last().is_some_and(|part| part.ends_with('?')) && pattern.len() == path.len() + 1;
	if pattern.len() != path.len() && !last_may_be_left_out {
		return None;
	}
	let mut found = Vec::new();
	for (want, got) in pattern.iter().zip(&path) {
		match want.strip_prefix(':') {
			Some(_) if !got.is_empty() => found.push(SharedString::from((*got).to_owned())),
			None if want == got => {}
			_ => return None,
		}
	}
	Some(found)
}

/// The place of `route` with its `parts`; none for a space's page that needs a space and has none.
fn place(route: Route, parts: &[SharedString], space: Option<SharedString>) -> Option<Place> {
	let part = |at: usize| parts.get(at).cloned();
	let in_space = |page: SpacePage| Some(space.clone().map_or(Place::NoSpace(page), |id| Place::Space { id, page }));
	match route {
		Route::Home => Some(Place::Home),
		Route::Study => Some(Place::Study),
		Route::Ask => Some(Place::Ask(part(0))),
		Route::Settings => Some(Place::Settings),
		Route::Graph => in_space(SpacePage::Graph),
		Route::Progress => in_space(SpacePage::Progress),
		Route::Files => space.map(|id| Place::Space { id, page: SpacePage::Files }),
		Route::Deadlines => space.map(|id| Place::Space { id, page: SpacePage::Deadlines }),
		Route::Plugin => Some(Place::Plugin { space: space?, plugin: part(0)? }),
		Route::Deadline => Some(Place::Deadline(part(0)?)),
		Route::CheatSheet => Some(Place::CheatSheet(part(0)?)),
		Route::Mock => Some(Place::Mock { space: part(0)?, mock: part(1)? }),
		Route::Lesson => Some(Place::SavedLesson(part(0)?)),
	}
}

/// The address of `place` and the space it is in, as the window page tells the services.
pub(crate) fn path_of(place: &Place) -> (String, Option<SharedString>) {
	let page = |page: SpacePage| match page {
		SpacePage::Progress => Route::Progress,
		SpacePage::Files => Route::Files,
		SpacePage::Deadlines => Route::Deadlines,
		SpacePage::Graph => Route::Graph,
	};
	match place {
		Place::Home => (fill(Route::Home, &[]), None),
		Place::Study => (fill(Route::Study, &[]), None),
		Place::Ask(id) => (fill(Route::Ask, &id.iter().collect::<Vec<_>>()), None),
		Place::Settings => (fill(Route::Settings, &[]), None),
		Place::Space { id, page: tab } => (fill(page(*tab), &[]), Some(id.clone())),
		Place::NoSpace(tab) => (fill(page(*tab), &[]), None),
		Place::Plugin { space, plugin } => (fill(Route::Plugin, &[plugin]), Some(space.clone())),
		Place::Deadline(id) => (fill(Route::Deadline, &[id]), None),
		Place::CheatSheet(id) => (fill(Route::CheatSheet, &[id]), None),
		Place::Mock { space, mock } => (fill(Route::Mock, &[space, mock]), Some(space.clone())),
		Place::SavedLesson(id) => (fill(Route::Lesson, &[id]), None),
		Place::Gone(path) => (path.to_string(), None),
	}
}

/// `route`'s address with its `:` parts filled from `parts` in order; a part that may be left out
/// and has no filling is left out.
fn fill(route: Route, parts: &[&SharedString]) -> String {
	let pattern = ROUTES.iter().find(|(_, each)| *each == route).map_or("/", |(pattern, _)| pattern);
	let mut parts = parts.iter();
	pattern
		.split('/')
		.filter_map(|part| {
			if !part.starts_with(':') {
				return Some(part);
			}
			match parts.next() {
				Some(filling) => Some(filling.as_ref()),
				None => (!part.ends_with('?')).then_some(""),
			}
		})
		.collect::<Vec<_>>()
		.join("/")
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_address_leads_to_its_place_and_back() {
		let id = |text: &str| SharedString::from(text.to_owned());
		let places = [
			Place::Home,
			Place::Study,
			Place::Ask(None),
			Place::Ask(Some(id("chat_1"))),
			Place::Settings,
			Place::Space { id: id("s1"), page: SpacePage::Progress },
			Place::Space { id: id("s1"), page: SpacePage::Files },
			Place::Space { id: id("s1"), page: SpacePage::Deadlines },
			Place::Space { id: id("s1"), page: SpacePage::Graph },
			Place::NoSpace(SpacePage::Progress),
			Place::NoSpace(SpacePage::Graph),
			Place::Plugin { space: id("s1"), plugin: id("memes") },
			Place::Deadline(id("dl1")),
			Place::CheatSheet(id("dl1")),
			Place::Mock { space: id("s1"), mock: id("m1") },
			Place::SavedLesson(id("chat_1")),
			Place::Gone(id("/old/page")),
		];
		for place in places {
			let (path, space) = path_of(&place);
			assert_eq!(place_of(&path, space.as_deref()), place, "{path}");
		}
		assert_eq!(path_of(&Place::Mock { space: id("s1"), mock: id("m1") }).0, "/space/mock/s1/m1");
		assert_eq!(path_of(&Place::CheatSheet(id("dl1"))).0, "/space/deadline/dl1/cheat-sheet");
		assert_eq!(path_of(&Place::Ask(None)).0, "/ask");
		assert_eq!(path_of(&Place::Ask(Some(id("chat_1")))).0, "/ask/chat_1");
		assert_eq!(place_of("/ask/chat_1", None), Place::Ask(Some(id("chat_1"))));
	}

	#[test]
	fn the_start_page_is_study_and_a_space_page_needs_its_space() {
		assert_eq!(place_of("/new", None), Place::Study);
		assert_eq!(place_of("/space?space=s1", Some("s1")), Place::Space { id: "s1".into(), page: SpacePage::Progress });
		assert_eq!(place_of("/graph", Some("none")), Place::NoSpace(SpacePage::Graph));
		for needs_one in ["/space/files", "/space/deadlines", "/space/plugin/memes"] {
			assert_eq!(place_of(needs_one, None), Place::Gone(needs_one.into()), "{needs_one}");
		}
	}

	#[test]
	fn an_address_that_is_no_page_is_gone() {
		for gone in ["/chat", "/chat/", "/space/deadline", "/nowhere", "/space/mock/s1", "/chat/a/b", "/ask/a/b"] {
			assert!(matches!(place_of(gone, None), Place::Gone(_)), "{gone}");
		}
		assert_eq!(place_of("/", None), Place::Home);
		assert_eq!(place_of("", None), Place::Home);
	}
}
