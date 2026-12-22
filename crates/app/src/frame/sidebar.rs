//! The space's sidebar as the frame keeps it: which space it lists, whether it stands beside the
//! page or lies over it, whether it is open or peeks, the glide of its width back to its first,
//! and what its keys do to the window.

use std::time::Duration;

use gpui_kit::{App, Context, Entity, Focusable as _, Pixels, SharedString, Task, Window, px};

use super::Frame;
use crate::kit::dialog::Open;
use crate::kit::one_window::file_row;
use crate::kit::pane::PaneGlide;
use crate::kit::space_sidebar::{self, WIDTH_KEY, bounds, docks, slot_width};
use crate::look::ActiveLook as _;
use crate::look::compose::SidebarParts;
use crate::motion::{self, Travel};
use crate::pages::{Place, SpacePage};

/// How long the pointer rests at the window's left edge before the sidebar peeks, so a pointer
/// only passing the edge does not bring it.
const PEEK_WAIT: Duration = Duration::from_millis(150);
/// How long a peeking sidebar stays once the pointer has left it and the edge.
const PEEK_LEAVE: Duration = Duration::from_millis(300);

/// Where the pointer is that a peek follows.
#[derive(Clone, Copy)]
pub(crate) enum PeekAt {
	/// The band along the window's left edge, which brings the sidebar.
	Edge,
	/// The peeking sidebar, which keeps it.
	Panel,
}

/// What the frame keeps of the sidebar: it over the page, opened by its key (`open`) or peeking
/// (`peek`), and its width on a glide (`glide`).
#[derive(Default)]
pub(super) struct State {
	open: Option<Open>,
	peek: Peek,
	glide: Option<PaneGlide>,
}

/// The sidebar shown over the page while the pointer rests at the window's left edge or on it.
/// The edge and the panel are kept apart, since the pointer leaves one and enters the other in
/// the same move, in either order.
#[derive(Default)]
struct Peek {
	shown: bool,
	edge: bool,
	panel: bool,
	settling: Option<Task<()>>,
}

impl Peek {
	/// Whether the sidebar should show: only the edge brings it; the edge, the panel or a file's
	/// open menu keeps it. That menu lies over the panel, so a pointer on it is off the panel.
	fn wanted(&self, cx: &App) -> bool {
		self.edge || (self.shown && (self.panel || file_row::menu_open(cx)))
	}
}

impl Frame {
	/// The pointer came onto or left the window's left edge or the peeking sidebar. The sidebar
	/// comes once the pointer has rested at the edge, and goes a moment after it has left both.
	pub(crate) fn peek_hover(&mut self, at: PeekAt, over: bool, cx: &mut Context<Self>) {
		match at {
			PeekAt::Edge => self.sidebar_state.peek.edge = over,
			PeekAt::Panel => self.sidebar_state.peek.panel = over,
		}
		self.settle_peek(cx);
	}

	/// Brings or takes away the peeking sidebar after its wait, where it does not yet stand as it
	/// should. A name half changed does not wait in a sidebar that has gone.
	fn settle_peek(&mut self, cx: &mut Context<Self>) {
		let wanted = self.sidebar_state.peek.wanted(cx);
		if wanted == self.sidebar_state.peek.shown {
			self.sidebar_state.peek.settling = None;
			return;
		}
		let wait = if wanted { PEEK_WAIT } else { PEEK_LEAVE };
		self.sidebar_state.peek.settling = Some(cx.spawn(async move |frame, cx| {
			cx.background_executor().timer(wait).await;
			let _ = frame.update(cx, |frame, cx| {
				let wanted = frame.sidebar_state.peek.wanted(cx);
				let peek = &mut frame.sidebar_state.peek;
				peek.settling = None;
				if wanted == peek.shown {
					return;
				}
				peek.shown = wanted;
				if !wanted {
					frame.file_tools.update(cx, |tools, cx| tools.cancel_rename(cx));
				}
				cx.notify();
			});
		}));
	}

	/// The space whose lists the sidebar shows on the page shown (`shown_space`). A mock, though it
	/// is in a space, is taken alone and has none.
	pub(crate) fn sidebar_space(&self, cx: &App) -> Option<SharedString> {
		if matches!(self.place.shown(), Place::Mock { .. }) {
			return None;
		}
		self.shown_space(cx)
	}

	/// The sidebar's width: what the learner dragged it to, or its first width.
	fn sidebar_width(&self, cx: &App) -> f32 {
		if let Some(glide) = &self.sidebar_state.glide {
			return glide.shown();
		}
		let bounds = bounds(cx);
		self.view_state.state().pane_width(WIDTH_KEY, bounds.min, bounds.max).unwrap_or(bounds.initial)
	}

	/// Sets the width the learner dragged or keyed the sidebar to.
	pub(crate) fn set_sidebar_width(&mut self, width: f32, cx: &mut Context<Self>) {
		self.set_pane_width(WIDTH_KEY, width, cx);
	}

	/// Saves `width` as the sidebar's and glides it there from the width it is drawn at. The tap
	/// comes as it lands (`advance_sidebar_glide`). A width it already has moves and taps nothing.
	pub(crate) fn glide_sidebar_to(&mut self, width: f32, cx: &mut Context<Self>) {
		let from = self.sidebar_width(cx);
		if from == width {
			return;
		}
		self.set_sidebar_width(width, cx);
		self.sidebar_state.glide = Some(PaneGlide::start(from, width, cx));
		cx.notify();
	}

	/// Ends a glide where it is drawn, as a drag takes the edge.
	pub(crate) fn stop_sidebar_glide(&mut self, cx: &mut Context<Self>) {
		if let Some(glide) = self.sidebar_state.glide.take() {
			self.set_sidebar_width(glide.shown().round(), cx);
		}
	}

	/// Moves a glide on for this frame, once, before anything reads the width.
	pub(super) fn advance_sidebar_glide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.sidebar_state.glide.as_mut().is_some_and(|glide| glide.advance(window, cx)) {
			self.sidebar_state.glide = None;
		}
	}

	/// Whether the sidebar stands beside the page in this window, or lies over it.
	fn sidebar_docks(&self, window: &Window, cx: &App) -> bool {
		docks(f32::from(window.viewport_size().width), self.sidebar_width(cx), cx.look().tokens.bar_grow())
	}

	/// Whether the sidebar is open on the page shown. Beside the page that is kept for each space;
	/// over the page it lasts until it is closed.
	fn sidebar_open(&self, window: &Window, cx: &App) -> bool {
		match self.sidebar_space(cx) {
			Some(space) if self.sidebar_docks(window, cx) => self.view_state.state().sidebar_open(&space, || self.sidebar_unpicked(&space, cx)),
			Some(_) => self.sidebar_state.open.is_some(),
			None => false,
		}
	}

	/// Whether `space`'s sidebar is open beside the page before the learner picks: only once it
	/// lists two things (`Listed::opens_sidebar`).
	fn sidebar_unpicked(&self, space: &SharedString, cx: &App) -> bool {
		self.feed.read(cx).data().space_listed(space).opens_sidebar()
	}

	/// The page's width at rest: the window's, less the sidebar open beside the page.
	pub(crate) fn page_width(&self, window: &Window, cx: &App) -> Pixels {
		let window_w = window.viewport_size().width;
		if self.sidebar_docks(window, cx) && self.sidebar_open(window, cx) { window_w - px(slot_width(self.sidebar_width(cx))) } else { window_w }
	}

	/// Opens or closes the sidebar (`⌘B`, the top bar's first key).
	pub(crate) fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(space) = self.sidebar_space(cx) else {
			return;
		};
		// The key pressed on a peeking sidebar keeps it open.
		let peeked = std::mem::take(&mut self.sidebar_state.peek).shown;
		// A name half changed does not wait in a closed sidebar.
		self.file_tools.update(cx, |tools, cx| tools.cancel_rename(cx));
		if peeked && self.sidebar_docks(window, cx) {
			self.view_state.set_sidebar_open(&space, true);
		} else if peeked {
			self.open_sidebar_over(window, cx);
		} else if self.sidebar_docks(window, cx) {
			let unpicked = self.sidebar_unpicked(&space, cx);
			self.view_state.toggle_sidebar_open(&space, || unpicked);
		} else if !self.close_sidebar_over(window, cx) {
			self.open_sidebar_over(window, cx);
		}
		cx.notify();
	}

	/// Takes away the sidebar that lies over the page, with a name half changed in it. The one way
	/// it goes.
	pub(super) fn drop_sidebar_over(&mut self, cx: &mut Context<Self>) -> Option<Open> {
		let open = self.sidebar_state.open.take()?;
		self.file_tools.update(cx, |tools, cx| tools.cancel_rename(cx));
		Some(open)
	}

	fn open_sidebar_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let back_to = window.focused(cx).unwrap_or_else(|| self.focus.clone());
		self.sidebar_state.open = Some(Open::new(back_to, window, cx));
	}

	/// Whether the sidebar lies over the page.
	pub(super) fn sidebar_lies_over(&self) -> bool {
		self.sidebar_state.open.is_some()
	}

	/// Closes the sidebar that lies over the page, and says whether one was open. The focus goes
	/// back to what had it.
	pub(crate) fn close_sidebar_over(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
		let Some(mut open) = self.drop_sidebar_over(cx) else {
			return false;
		};
		open.close(window, cx);
		cx.notify();
		true
	}

	/// Opens the sidebar on a space's page with its Find field focused (`⌘F` there).
	pub(super) fn find_in_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(space) = self.sidebar_space(cx) else {
			return;
		};
		if self.sidebar_docks(window, cx) {
			self.view_state.set_sidebar_open(&space, true);
		} else if self.sidebar_state.open.is_none() {
			self.open_sidebar_over(window, cx);
		}
		self.progress.update(cx, |page, cx| page.focus_find(window, cx));
		cx.notify();
	}

	/// Whether the keys are in the sidebar, or wait for its Find field while it comes in.
	fn sidebar_has_keys(&self, window: &Window, cx: &App) -> bool {
		let find = self.progress.read(cx).find.read(cx).focus_handle(cx);
		space_sidebar::has_keys(window, cx) || find.is_focused(window) || self.held_keys.waits_for(&find)
	}

	/// Opens a chat pressed in the sidebar. The chat is in the sidebar's space, which its page is
	/// told before its record is read, so the sidebar stays through the load. The chat already shown
	/// stays as it is, with the files waiting in its box.
	pub(crate) fn open_sidebar_chat(&mut self, space: SharedString, chat_id: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		let place = Place::SavedLesson(chat_id);
		if *self.place.shown() == place {
			self.close_sidebar_over(window, cx);
			return;
		}
		self.lesson_space_hint = Some(space);
		self.go(place, cx);
	}

	/// Opens a file pressed in the sidebar. Where the page shown has a place for an open file (a
	/// space's page, and a chat with its right column) it opens there; elsewhere the window goes to
	/// the space's page first.
	pub(crate) fn open_sidebar_file(&mut self, space: SharedString, file_id: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		self.close_sidebar_over(window, cx);
		let in_chat = self.has_right_column(window, cx);
		if in_chat || matches!(self.place.shown(), Place::Space { page: SpacePage::Progress, .. }) {
			self.progress.update(cx, |page, cx| page.open_right_file(space, file_id, 1, in_chat, cx));
		} else {
			self.open_space_file(space, file_id, 1, cx);
		}
	}

	/// What the frame draws of the sidebar this frame. While a sidebar slides away from a page that
	/// has none, it still lists the space it listed.
	pub(super) fn sidebar_parts(&mut self, frame: &Entity<Frame>, window: &mut Window, cx: &mut Context<Self>) -> Option<SidebarParts> {
		let here = self.sidebar_space(cx);
		let docked = self.sidebar_docks(window, cx);
		if (docked || here.is_none()) && self.sidebar_state.open.is_some() {
			self.close_sidebar_over(window, cx);
		}
		let kept = self.sidebar_open(window, cx);
		if kept || here.is_none() {
			self.sidebar_state.peek = Peek::default();
		}
		// A menu that closes with the pointer already off the panel sends no hover, so the peek is
		// settled here too.
		if self.sidebar_state.peek.settling.is_none() {
			self.settle_peek(cx);
		}
		let peeking = self.sidebar_state.peek.shown;
		let open = kept || peeking;
		// A name half changed ends with the list it stands in: a page with no sidebar, another space's
		// page, or a window too narrow to keep the sidebar beside the page.
		if let Some(space) = self.file_tools.read(cx).renaming_in()
			&& (!open || here.as_ref() != Some(space))
		{
			self.file_tools.update(cx, |tools, cx| tools.cancel_rename(cx));
		}
		let mv = if open { cx.look().moves.column_open } else { cx.look().moves.column_close };
		// The panel slides in while the page gives it room: both glide, so a window dragged across
		// the width where the sidebar docks never jumps.
		let fraction = |name: &'static str, on: bool, window: &mut Window, cx: &mut Context<Self>| motion::to(name, if on { 1. } else { 0. }, mv, Travel::Place, window, cx);
		// They glide on pages with no sidebar too, so the key's room comes in on the first space opened.
		let (shown, beside, key_room) = window.with_element_namespace("frame", |window| {
			(fraction("sidebar", open, window, cx), fraction("sidebar-beside", kept && docked, window, cx), fraction("sidebar-key", here.is_some(), window, cx))
		});
		let space = here.clone().or_else(|| self.last_space.clone())?;
		if let Some(space) = &here {
			let slot = slot_width(self.sidebar_width(cx));
			let to_come = slot * (if kept && docked { 1. } else { 0. } - beside);
			let has_keys = self.sidebar_has_keys(window, cx);
			self.progress.update(cx, |page, _| {
				page.open(space);
				page.motion.sidebar_to_come = to_come;
				page.sidebar_has_keys = has_keys;
			});
		}
		let chat = match self.place.shown() {
			Place::SavedLesson(id) => Some(id.clone()),
			_ => None,
		};
		Some(SidebarParts {
			model: self.build_progress_model(&space, frame, cx),
			reading_file: chat.as_ref().and_then(|_| self.lesson.read(cx).reading_file_id.clone()),
			chat,
			file_tools: self.file_tools.clone(),
			width: self.sidebar_width(cx),
			shown,
			beside,
			open,
			peeking,
			keys: self.sidebar_state.open.as_ref().map(Open::keys),
			here: here.is_some(),
			key_room,
		})
	}
}
