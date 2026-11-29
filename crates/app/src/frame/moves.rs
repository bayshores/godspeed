//! Moving the window between places: a key's move, Back and Forward through the places visited,
//! and a page the teacher opens. Each move tells the services where the window is now, which a
//! page the teacher opens and the notes pass of a lesson left read.

use gpui_kit::{App, Context, SharedString, Task};
use gs_base::tasks;
use gs_json::Json;
use gs_services::app::window_page::{WindowPage, set_window_page};

use super::Frame;
use crate::motion::swap::Swap;
use crate::pages::Place;
use crate::pages::lesson::LessonPage;
use crate::pages::home::focus_field;
use crate::records::Read;
use crate::route;

gpui_kit::actions!(godspeed, [Back, Forward]);

/// ⌘[ and ⌘], as the Mac's Go menu has them in today's app. On other systems Back and Forward have
/// no key, as there.
pub(crate) fn bind_keys(cx: &mut App) {
	#[cfg(target_os = "macos")]
	cx.bind_keys([gpui_kit::KeyBinding::new("cmd-[", Back, None), gpui_kit::KeyBinding::new("cmd-]", Forward, None)]);
	#[cfg(not(target_os = "macos"))]
	let _ = cx;
}

impl Frame {
	/// Opens at `place` with no change of page drawn, for a window that gets no frames to draw one
	/// in: the self-test's and the tests'.
	pub(crate) fn open_at(&mut self, place: Place, cx: &mut Context<Self>) {
		self.arrive(&place, cx);
		self.history.replace_current(place.clone());
		self.place = Swap::new(place);
		self.tell(cx);
	}

	/// Goes to `place`: the page there comes in with the look's page change, and the navigation
	/// slid in over a narrow page slides away.
	pub(crate) fn go(&mut self, place: Place, cx: &mut Context<Self>) {
		self.nav_out = false;
		if self.history.current() != Some(&place) {
			self.history.push(place.clone());
		}
		self.travel(place, cx);
	}

	/// The place before this one that is still there.
	pub(crate) fn back(&mut self, cx: &mut Context<Self>) {
		while let Some(place) = self.history.back() {
			if !self.gone(&place, cx) {
				return self.travel(place, cx);
			}
		}
	}

	/// The place Back left that is still there.
	pub(crate) fn forward(&mut self, cx: &mut Context<Self>) {
		while let Some(place) = self.history.forward() {
			if !self.gone(&place, cx) {
				return self.travel(place, cx);
			}
		}
	}

	fn travel(&mut self, place: Place, cx: &mut Context<Self>) {
		self.arrive(&place, cx);
		if place != *self.place.shown() {
			self.place.swap_to(place, cx);
			self.tell(cx);
		}
		cx.notify();
	}

	/// A place in a space that is no longer open, once the spaces are read.
	pub(super) fn gone(&self, place: &Place, cx: &App) -> bool {
		match (place.space(), &self.feed.read(cx).data().spaces) {
			(Some(id), Read::Ready(spaces)) => !spaces.iter().any(|space| &space.id == id && !space.closed),
			_ => false,
		}
	}

	/// What a page needs as it is reached: the keys for the frame, then a space's page its space,
	/// Home its field's keys, and the lesson its start, which Activity then lists.
	fn arrive(&mut self, place: &Place, cx: &mut Context<Self>) {
		let (focus, window) = (self.focus.clone(), self.window);
		cx.defer(move |cx| {
			// An error means the window has closed, and nothing is left to focus.
			window.update(cx, |_, window, cx| window.focus(&focus, cx)).unwrap_or_default();
		});
		match place {
			Place::Space { id, .. } => {
				self.last_space = Some(id.clone());
				self.progress.update(cx, |progress, _| progress.open(id));
			}
			Place::Home => focus_field(&self.home, self.window, cx),
			Place::Lesson(space) => {
				self.lesson.update(cx, |lesson, cx| lesson.open(space.clone(), cx));
				self.lesson_work(None, Vec::new(), cx);
			}
			_ => {}
		}
	}

	/// Tells the services the window's place, after any telling still under way.
	pub(super) fn tell(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let page = told(self.place.shown());
		let before = std::mem::replace(&mut self._telling, Task::ready(()));
		self._telling = cx.background_executor().spawn(async move {
			before.await;
			if let Err(err) = tasks::spawn_blocking("window page", move || set_window_page(&app, page)).await {
				eprintln!("[frame] couldn't tell the services the window's page: {err}");
			}
		});
	}

	/// An entry of what the teacher did: one marked `open` takes the window to its page.
	pub(super) fn opened(&mut self, entry: &Json, cx: &mut Context<Self>) {
		if entry["open"].truthy() {
			self.go(route::place_of(entry["page"].str_or_empty(), entry["spaceId"].as_str()), cx);
		}
	}

	/// A topic typed on Home: the recorded lesson opens in `space` at its first moment.
	pub(crate) fn study_topic(&mut self, space: Option<SharedString>, cx: &mut Context<Self>) {
		self.go(Place::Lesson(space), cx);
		self.lesson.update(cx, LessonPage::begin);
	}

	/// "Study something new" on a space's page: Home opens with that space in its box's chip, and
	/// the box takes the keys, so there is one place to type a new topic.
	pub(crate) fn study_in(&mut self, space: SharedString, cx: &mut Context<Self>) {
		self.home.update(cx, |home, cx| home.choose(space, cx));
		self.go(Place::Home, cx);
	}
}

/// The window's place as the services are told it. A lesson's address is told as nothing: no
/// lesson's page is built, and the services start the notes pass of a lesson the window leaves
/// (`lesson_left`), which sets the teacher's agent working.
fn told(place: &Place) -> Option<WindowPage> {
	let (path, space) = route::path_of(place);
	(!path.starts_with("/chat/")).then(|| WindowPage { path, space_id: space.map(String::from) })
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_lesson_is_told_as_nothing_so_leaving_it_starts_no_notes_pass() {
		assert!(told(&Place::SavedLesson("chat_a".into())).is_none());
		assert!(told(&route::place_of("/chat/a/b", None)).is_none(), "nor an address under a lesson's");
		assert_eq!(told(&Place::Home).map(|page| page.path).as_deref(), Some("/"));
		let study = told(&Place::Lesson(Some("spc_a".into())));
		assert_eq!(study.map(|page| (page.path, page.space_id)), Some(("/new".to_owned(), Some("spc_a".to_owned()))), "the recorded lesson is told as Study in its space");
	}
}
