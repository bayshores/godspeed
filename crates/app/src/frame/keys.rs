//! The keys of the app's one list (`keymap`) as the frame answers them, today's way: Open Settings,
//! Go to Graph and Study go where they go in today's app, Back and Forward walk the places
//! visited, and `?` opens the shortcuts list. A key whose action is not built yet says so at the
//! window's top; one that belongs to a lesson or to the Graph does that only there, as today's key
//! does nothing where its page is not open. Esc closes one thing per press, the top one: a dialog,
//! then a menu or a pop-up (each closes itself), then it leaves a field, then the page's own.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Div, SharedString, Task, Window, px};
use gs_base::config::VERSION;

use super::Frame;
use crate::kit::dialog::{self, Card, Open};
use crate::kit::keymap::{self, Back, Dismiss, Find, Forward, GoToGraph, OpenSettings, RenameLesson, SearchLessons, ShowShortcuts, Study, ToggleFileTree, ToggleThinking};
use crate::kit::not_built::{SAID_FOR, Said};
use crate::kit::shortcuts;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::os::bug_report;
use crate::os::menus::{self, AboutApp, CheckForUpdates, CloseWindow, GoAsk, GoDeadlines, GoFiles, GoHome, GoProgress, MinimizeWindow, OpenGodspeedFolder, ReportBug, ToggleFullScreen, ZoomIn, ZoomOut, ZoomReset, ZoomWindow};
use crate::pages::progress::ProgressPage;
use crate::pages::{Place, SpacePage};

impl Frame {
	/// `root` answering every key of the list.
	pub(super) fn answering(root: Div, cx: &mut Context<Self>) -> Div {
		root.key_context(keymap::FRAME)
			.on_action(cx.listener(|frame, _: &OpenSettings, _, cx| frame.go(Place::Settings, cx)))
			.on_action(cx.listener(|frame, _: &GoToGraph, _, cx| frame.go_space_page(SpacePage::Graph, cx)))
			.on_action(cx.listener(|frame, _: &Study, _, cx| frame.go_study(cx)))
			.on_action(cx.listener(|frame, _: &ToggleFileTree, _, cx| frame.say("toggle-file-tree", cx)))
			.on_action(cx.listener(|frame, _: &SearchLessons, window, cx| frame.show_search(window, cx)))
			.on_action(cx.listener(|frame, _: &Find, window, cx| {
				if frame.in_lesson() {
					frame.lesson.update(cx, |lesson, cx| lesson.toggle_find(window, cx));
				} else if matches!(frame.place.shown(), Place::Space { page: SpacePage::Graph, .. } | Place::NoSpace(SpacePage::Graph)) {
					frame.graph.update(cx, |graph, cx| graph.toggle_find(window, cx));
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
			.on_action(cx.listener(|frame, _: &AboutApp, window, cx| frame.show_about(window, cx)))
			.on_action(cx.listener(|frame, _: &CheckForUpdates, _, cx| frame.go(Place::Settings, cx)))
			.on_action(cx.listener(|frame, _: &OpenGodspeedFolder, _, _| {
				if let Some(app) = frame.app.clone() {
					menus::open_godspeed_folder(app);
				}
			}))
			.on_action(cx.listener(|_, _: &ReportBug, _, _| bug_report::open()))
			.on_action(cx.listener(|frame, _: &ZoomReset, _, cx| frame.reset_text_size(cx)))
			.on_action(cx.listener(|frame, _: &ZoomIn, _, cx| frame.step_text_size(1, cx)))
			.on_action(cx.listener(|frame, _: &ZoomOut, _, cx| frame.step_text_size(-1, cx)))
			.on_action(cx.listener(|_, _: &ToggleFullScreen, window, _| window.toggle_fullscreen()))
			.on_action(cx.listener(|_, _: &MinimizeWindow, window, _| window.minimize_window()))
			.on_action(cx.listener(|_, _: &ZoomWindow, window, _| window.zoom_window()))
			.on_action(cx.listener(|_, _: &CloseWindow, window, _| window.remove_window()))
			.on_action(cx.listener(|frame, _: &GoHome, _, cx| frame.go(Place::Home, cx)))
			.on_action(cx.listener(|frame, _: &GoAsk, _, cx| frame.go(Place::Ask(None), cx)))
			.on_action(cx.listener(|frame, _: &GoProgress, _, cx| frame.go_space_page(SpacePage::Progress, cx)))
			.on_action(cx.listener(|frame, _: &GoFiles, _, cx| frame.go_space_page(SpacePage::Files, cx)))
			.on_action(cx.listener(|frame, _: &GoDeadlines, _, cx| frame.go_space_page(SpacePage::Deadlines, cx)))
			.on_action(cx.listener(|frame, _: &Back, _, cx| frame.back(cx)))
			.on_action(cx.listener(|frame, _: &Forward, _, cx| frame.forward(cx)))
			.on_action(cx.listener(|frame, _: &Dismiss, window, cx| frame.dismiss(window, cx)))
			.on_key_down(cx.listener(|frame, event: &gpui_kit::KeyDownEvent, window, cx| {
				if !frame.in_lesson() || frame.shortcuts.is_some() || frame.about.is_some() || frame.search.is_some() || frame.ask.is_some() {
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
	fn active_space(&self, cx: &Context<Self>) -> Option<SharedString> {
		let space = self.place.shown().space().or(self.last_space.as_ref())?;
		(!self.gone(&Place::Space { id: space.clone(), page: SpacePage::Progress }, cx)).then(|| space.clone())
	}

	/// Opens `page` in the active space when one is open, or `Place::NoSpace(page)` otherwise.
	pub(crate) fn go_space_page(&mut self, page: SpacePage, cx: &mut Context<Self>) {
		let place = match self.active_space(cx) {
			Some(id) => Place::Space { id, page },
			None => Place::NoSpace(page),
		};
		self.go(place, cx);
	}

	/// Starts a study lesson in the active space, or goes Home when no space is active.
	pub(crate) fn go_study(&mut self, cx: &mut Context<Self>) {
		match self.active_space(cx) {
			Some(space) => self.study_in(space, cx),
			None => self.go(Place::Home, cx),
		}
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

	/// Opens the About godspeed dialog from the native app menu.
	pub(crate) fn show_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.about.as_ref().is_some_and(|open| !open.closing()) {
			return;
		}
		let back_to = window.focused(cx).unwrap_or_else(|| self.focus.clone());
		self.about = Some(Open::new(back_to, window, cx));
		cx.notify();
	}

	/// The About godspeed card over the page while open, dropped once its leave has ended.
	pub(super) fn about_drawn(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
		if self.about.as_ref().is_some_and(|open| open.gone(window, cx)) {
			self.about = None;
		}
		let open = self.about.as_ref()?;
		let width = dialog::width(px(360.), window, cx);
		let tokens = &cx.look().tokens;
		let body = v_flex()
			.w_full()
			.gap(px(8.))
			.child(Words::new(format!("Version {VERSION}"), Role::Body, tokens.text.one).named("about", "version"))
			.child(Words::new("A desktop learning workspace.", Role::Ui, tokens.text.two).named("about", "line").wraps())
			.into_any_element();
		let card = Card { name: "about", title: "About godspeed".into(), width, body };
		let frame = cx.entity();
		let close = move |window: &mut Window, cx: &mut App| {
			frame.update(cx, |frame, cx| {
				if let Some(open) = &mut frame.about {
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
		if matches!(self.place.shown(), Place::Space { page: SpacePage::Graph, .. } | Place::NoSpace(SpacePage::Graph))
			&& self.graph.update(cx, |graph, cx| graph.escape(window, cx))
		{
			window.focus(&self.focus, cx);
			return;
		}
		if window.context_stack().iter().any(|context| context.contains("Input") || context.contains("TimeField")) {
			window.focus(&self.focus, cx);
			return;
		}
		if matches!(self.place.shown(), Place::CheatSheet(_)) && self.cheat_sheet.read(cx).pointing {
			self.cheat_sheet.update(cx, |sheet, cx| sheet.cancel_pointing(cx));
			return;
		}
		if let Place::Space { page: SpacePage::Progress, .. } = self.place.shown() {
			self.progress.update(cx, ProgressPage::escape);
		}
	}
}
