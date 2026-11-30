//! The keys of the app's one list (`keymap`) as the frame answers them, today's way: Open Settings,
//! Go to Graph and Study go where they go in today's app, Back and Forward walk the places
//! visited, and `?` opens the shortcuts list. A key whose action is not built yet says so at the
//! window's top; one that belongs to a lesson or to the Graph does that only there, as today's key
//! does nothing where its page is not open. Esc closes one thing per press, the top one: a dialog,
//! then a menu or a pop-up (each closes itself), then it leaves a field, then the page's own.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Div, SharedString, Task, Window, px};

use super::Frame;
use crate::kit::dialog::{self, Card, Open};
use crate::kit::keymap::{self, Back, Dismiss, Find, Forward, GoToGraph, OpenSettings, RenameLesson, SearchLessons, ShowShortcuts, Study, ToggleFileTree, ToggleThinking};
use crate::kit::not_built::{SAID_FOR, Said};
use crate::kit::shortcuts;
use crate::pages::progress::ProgressPage;
use crate::pages::{Place, SpacePage};
use crate::route;

/// Where Go to Graph goes, as today's `/graph`.
const GRAPH: &str = "/graph";

impl Frame {
	/// `root` answering every key of the list.
	pub(super) fn answering(root: Div, cx: &mut Context<Self>) -> Div {
		root.key_context(keymap::FRAME)
			.on_action(cx.listener(|frame, _: &OpenSettings, _, cx| frame.go(Place::Settings, cx)))
			.on_action(cx.listener(|frame, _: &GoToGraph, _, cx| frame.go(route::place_of(GRAPH, frame.active_space(cx).as_deref()), cx)))
			.on_action(cx.listener(|frame, _: &Study, _, cx| match frame.active_space(cx) {
				Some(space) => frame.study_in(space, cx),
				None => frame.go(Place::Study, cx),
			}))
			.on_action(cx.listener(|frame, _: &ToggleFileTree, _, cx| frame.toggle_file_tree(cx)))
			.on_action(cx.listener(|frame, _: &SearchLessons, window, cx| frame.show_search(window, cx)))
			.on_action(cx.listener(|frame, _: &Find, window, cx| {
				if frame.in_lesson() {
					frame.lesson.update(cx, |lesson, cx| lesson.toggle_find(window, cx));
				} else if matches!(frame.place.shown(), Place::Space { page: SpacePage::Files, .. }) {
					let input = frame.files.read(cx).find_input.clone();
					input.update(cx, |input, cx| input.focus(window, cx));
				} else if matches!(frame.place.shown(), Place::Space { page: SpacePage::Graph, .. } | Place::NoSpace(SpacePage::Graph)) {
					frame.say("find", cx);
				}
			}))
			.on_action(cx.listener(|frame, _: &RenameLesson, window, cx| {
				if frame.in_lesson() {
					frame.lesson.update(cx, |lesson, cx| lesson.start_rename(window, cx));
				}
			}))
			.on_action(cx.listener(|frame, _: &ToggleThinking, _, cx| {
				if frame.in_lesson() {
					frame.lesson.update(cx, crate::pages::lesson::LessonPage::toggle_thinking);
				}
			}))
			.on_action(cx.listener(|frame, _: &ShowShortcuts, window, cx| frame.show_shortcuts(window, cx)))
			.on_action(cx.listener(|frame, _: &Back, _, cx| frame.back(cx)))
			.on_action(cx.listener(|frame, _: &Forward, _, cx| frame.forward(cx)))
			.on_action(cx.listener(|frame, _: &Dismiss, window, cx| frame.dismiss(window, cx)))
			.on_key_down(cx.listener(|frame, event: &gpui_kit::KeyDownEvent, window, cx| {
				if !frame.in_lesson() || frame.shortcuts.is_some() || frame.search.is_some() || frame.ask.is_some() {
					return;
				}
				if window.context_stack().iter().any(|context| context.contains("Input") || context.contains("TimeField")) {
					return;
				}
				if let Some(input) = crate::kit::lesson::choices::parse_choice_key(event)
					&& !matches!(input, crate::kit::lesson::choices::ChoiceKeyInput::Tab)
					&& frame.lesson.update(cx, |page, cx| page.handle_choice_key(input, false, window, cx))
				{
					cx.stop_propagation();
				}
			}))
	}

	/// The space whose page is open, or else the one open last, as today's active space.
	pub(super) fn active_space(&self, cx: &Context<Self>) -> Option<SharedString> {
		let space = self.place.shown().space().or(self.last_space.as_ref())?;
		(!self.gone(&Place::Space { id: space.clone(), page: SpacePage::Progress }, cx)).then(|| space.clone())
	}

	fn in_lesson(&self) -> bool {
		matches!(self.place.shown(), Place::SavedLesson(_))
	}

	/// Says for a moment that the action `id` is not built yet.
	fn say(&mut self, id: &str, cx: &mut Context<Self>) {
		let Some(action) = keymap::action(id) else { return };
		self.said = Some(Said::new(action.label, cx));
		self._said = cx.spawn(async move |frame, cx| {
			cx.background_executor().timer(SAID_FOR).await;
			// The frame is gone only once its window has closed, and then nothing is left to draw.
			frame
				.update(cx, |frame, cx| {
					if let Some(said) = &mut frame.said {
						said.leave(cx);
					}
					cx.notify();
				})
				.unwrap_or_default();
		});
		cx.notify();
	}

	/// The shortcuts list, from `?` or the app menu. A second `?` while it is open leaves it open.
	pub(crate) fn show_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.shortcuts.as_ref().is_some_and(|open| !open.closing()) {
			return;
		}
		let back_to = window.focused(cx).unwrap_or_else(|| self.focus.clone());
		self.shortcuts = Some(Open::new(back_to, window, cx));
		cx.notify();
	}

	/// The shortcuts list over the page while it is open, dropped once its leave has ended.
	pub(super) fn shortcuts_drawn(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
		if self.shortcuts.as_ref().is_some_and(|open| open.gone(window, cx)) {
			self.shortcuts = None;
		}
		let open = self.shortcuts.as_ref()?;
		let width = dialog::width(px(shortcuts::WIDTH), window, cx);
		let card = Card { name: shortcuts::NAME, title: shortcuts::TITLE.into(), width, body: shortcuts::body(width, cx) };
		let frame = cx.entity();
		let close = move |window: &mut Window, cx: &mut App| {
			frame.update(cx, |frame, cx| {
				if let Some(open) = &mut frame.shortcuts {
					open.close(window, cx);
				}
				cx.notify();
			});
		};
		Some(dialog::draw(open, card, close, window, cx))
	}

	/// The said tip while it shows, dropped once its leave has ended.
	pub(super) fn said_drawn(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
		if self.said.as_ref().is_some_and(|said| said.gone(window, cx)) {
			self.said = None;
			self._said = Task::ready(());
		}
		Some(self.said.as_ref()?.draw(window, cx))
	}

	/// Esc that no dialog, menu or pop-up took: it leaves a field, or else closes the page's own
	/// thing, Progress's picked lesson.
	fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(dialog) = self.space_dialog.clone()
			&& !dialog.read(cx).open.closing()
		{
			dialog.update(cx, |s, cx| s.request_close(window, cx));
			return;
		}
		if matches!(self.place.shown(), Place::Space { page: SpacePage::Progress, .. } | Place::NoSpace(SpacePage::Progress)) {
			if self.progress.read(cx).has_open_dialog() {
				self.progress.update(cx, |p, cx| p.close_dialog(window, cx));
				return;
			}
			if self.progress.read(cx).is_renaming() {
				self.progress.update(cx, ProgressPage::cancel_rename);
				return;
			}
		}
		if *self.place.shown() == Place::Study && self.study.read(cx).is_picker_open() {
			self.study.update(cx, |study, cx| study.close_picker(window, cx));
			return;
		}
		if self.in_lesson() && self.lesson.read(cx).is_renaming() {
			self.lesson.update(cx, |lesson, cx| lesson.cancel_rename(window, cx));
			return;
		}
		if self.in_lesson() && self.lesson.read(cx).is_steering_approval() {
			self.lesson.update(cx, |lesson, cx| lesson.close_approval_steer(window, cx));
			return;
		}
		if matches!(self.place.shown(), Place::CheatSheet(_)) && self.cheat_sheet.read(cx).is_steering_approval() {
			self.cheat_sheet.update(cx, |sheet, cx| sheet.close_approval_steer(window, cx));
			return;
		}
		if window.context_stack().iter().any(|context| context.contains("Input") || context.contains("TimeField")) {
			window.focus(&self.focus, cx);
			return;
		}
		if self.file_tree.read(cx).open {
			self.file_tree.update(cx, |drawer, cx| {
				if drawer.browse.creating_in.is_some() || drawer.browse.renaming.is_some() {
					drawer.browse.cancel_edit();
					cx.notify();
				} else {
					drawer.close(cx);
				}
			});
			return;
		}
		if matches!(self.place.shown(), Place::CheatSheet(_)) && self.cheat_sheet.read(cx).pointing {
			self.cheat_sheet.update(cx, |sheet, cx| sheet.cancel_pointing(cx));
			return;
		}
		match self.place.shown() {
			Place::Space { page: SpacePage::Progress, .. } | Place::NoSpace(SpacePage::Progress) => self.progress.update(cx, ProgressPage::escape),
			Place::Space { page: SpacePage::Files, .. } => self.files.update(cx, |files, cx| {
				if files.linking {
					files.cancel_link_field(cx);
				} else if files.browse.creating_in.is_some() || files.browse.renaming.is_some() {
					files.browse.cancel_edit();
					cx.notify();
				} else if files.boxes_shown() {
					files.clear_picks(cx);
				}
			}),
			Place::Deadline(_) => self.deadline_detail.update(cx, |detail, cx| {
				if detail.removing_mock.is_some() {
					detail.ask_remove_mock(None, cx);
				} else if detail.mock_box_open {
					detail.close_mock_box(cx);
				}
			}),
			_ => {}
		}
	}
}
