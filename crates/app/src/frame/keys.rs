//! The keys of the app's one list (`keymap`) as the frame answers them, today's way: Open Settings,
//! Go to Graph and Study go where they go in today's app, Back and Forward walk the places
//! visited, and `?` opens the shortcuts list. A key that belongs to a lesson or to the Graph does
//! that only there, as today's key does nothing where its page is not open. Esc closes one thing
//! per press, the top one: a dialog, then a menu or a pop-up (each closes itself), then it leaves
//! a field, then the page's own.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Div, FocusHandle, Focusable as _, MouseButton, NavigationDirection, SharedString, Subscription, WeakFocusHandle, Window, px};
use gs_base::config::VERSION;

use super::Frame;
use crate::derive::space_page::fits_beside;
use crate::kit::dialog::{self, Card, Open};
use crate::kit::keymap::{self, Back, Dismiss, Find, Forward, GoToGraph, OpenSettings, RenameLesson, SearchChats, ShowShortcuts, Study, ToggleSidebar, ToggleThinking};
use crate::kit::lesson::choices::{ChoiceKeyInput, parse_choice_key};
use crate::kit::one_window::right_col_w;
use crate::kit::{bar_sheet, popup, shortcuts};
use crate::kit::words::{Role, Words};
use crate::later::update_later;
use crate::look::ActiveLook as _;
use crate::os::bug_report;
use crate::os::menus::{AboutApp, CheckForUpdates, CloseWindow, GoProgress, MinimizeWindow, OpenGodspeedFolder, ReportBug, ToggleFullScreen, ZoomIn, ZoomOut, ZoomReset, ZoomWindow};
use crate::pages::{Place, SpacePage};

/// Where the keys are, and where they are to go.
pub(super) struct HeldKeys {
	/// The control that last had the keys while it was drawn.
	drawn: Option<WeakFocusHandle>,
	/// A control given the keys before it is drawn, and the page it is to be drawn on.
	wait: Option<(WeakFocusHandle, Place)>,
	/// Takes the keys back when the control that has them leaves the screen.
	_lost: Subscription,
}

impl HeldKeys {
	pub(super) fn new(window: &mut Window, cx: &mut Context<Frame>) -> HeldKeys {
		HeldKeys { drawn: None, wait: None, _lost: Frame::take_lost_keys(window, cx) }
	}

	/// Whether the keys wait for `control` to be drawn.
	pub(super) fn waits_for(&self, control: &FocusHandle) -> bool {
		self.wait.as_ref().is_some_and(|(waited, _)| *waited == *control)
	}
}

/// A page a menu item or a key asked for while the window still opens, before it knows its space.
pub(super) struct FirstAsk {
	page: SpacePage,
	/// Asked for by Study, so the page's Ask box takes the keys.
	study: bool,
}

/// Whether the keys are in a field the learner types in.
pub(crate) fn in_text_field(window: &Window) -> bool {
	window.context_stack().iter().any(|context| context.contains("Input") || context.contains("TimeField"))
}

impl Frame {
	/// `root` answering every key of the list. Search's shortcut opens the sheet under the top
	/// bar's magnifier, so it answers only where the bar is drawn (`searchable`), never during
	/// first-run setup.
	pub(super) fn answering(root: Div, searchable: bool, cx: &mut Context<Self>) -> Div {
		Frame::answering_window_keys(Frame::hearing_alt(root, cx), cx)
			.key_context(keymap::FRAME)
			.when(searchable, |root| {
				root
					// A mouse's side buttons go back and forward, as in a browser.
					.on_mouse_down(MouseButton::Navigate(NavigationDirection::Back), cx.listener(|frame, _, window, cx| frame.unless_dialog(window, cx, |frame, _, cx| frame.back(cx))))
					.on_mouse_down(MouseButton::Navigate(NavigationDirection::Forward), cx.listener(|frame, _, window, cx| frame.unless_dialog(window, cx, |frame, _, cx| frame.forward(cx))))
					.on_action(cx.listener(|frame, _: &SearchChats, window, cx| frame.unless_dialog(window, cx, Self::show_search)))
			})
			.on_action(cx.listener(|frame, _: &OpenSettings, window, cx| frame.unless_dialog(window, cx, |frame, _, cx| frame.go(Place::Settings, cx))))
			.on_action(cx.listener(|frame, _: &GoToGraph, window, cx| {
				// All facts is a sheet of the Graph's own, so the Graph's key closes both.
				if frame.graph.read(cx).all_facts.as_ref().is_some_and(|open| open.keys().contains_focused(window, cx)) {
					frame.close_graph(cx);
					return;
				}
				frame.unless_dialog(window, cx, |frame, _, cx| {
					if frame.in_graph() {
						frame.close_graph(cx);
					} else {
						frame.go_space_page(SpacePage::Graph, cx);
					}
				});
			}))
			.on_action(cx.listener(|frame, _: &Study, window, cx| frame.unless_dialog(window, cx, Self::go_study)))
			.on_action(cx.listener(|frame, _: &ToggleSidebar, window, cx| frame.unless_dialog(window, cx, Self::toggle_sidebar)))
			.on_action(cx.listener(|frame, _: &Find, window, cx| {
				frame.unless_dialog(window, cx, |frame, window, cx| {
					if frame.in_lesson() {
						frame.lesson.update(cx, |lesson, cx| lesson.toggle_find(window, cx));
					} else if matches!(frame.place.shown(), Place::Space { page: SpacePage::Progress, .. }) {
						frame.open_one_window_find(window, cx);
					} else if frame.in_graph() {
						frame.graph.update(cx, |graph, cx| graph.toggle_find(window, cx));
					}
				});
			}))
			.on_action(cx.listener(|frame, _: &RenameLesson, window, cx| {
				frame.unless_dialog(window, cx, |frame, window, cx| {
					if frame.in_lesson() {
						frame.lesson.update(cx, |lesson, cx| lesson.start_rename(window, cx));
					}
				});
			}))
			.on_action(cx.listener(|frame, _: &ToggleThinking, window, cx| {
				frame.unless_dialog(window, cx, |frame, _, cx| {
					if frame.in_lesson() {
						frame.lesson.update(cx, crate::pages::lesson::LessonPage::toggle_thinking);
					}
				});
			}))
			.on_action(cx.listener(|frame, _: &ShowShortcuts, window, cx| frame.show_shortcuts(window, cx)))
			.on_action(cx.listener(|frame, _: &AboutApp, window, cx| frame.show_about(window, cx)))
			.on_action(cx.listener(|frame, _: &CheckForUpdates, window, cx| frame.unless_dialog(window, cx, |frame, _, cx| frame.open_settings_and_check_updates(cx))))
			.on_action(cx.listener(|frame, _: &OpenGodspeedFolder, _, cx| frame.open_godspeed_folder(cx)))
			.on_action(cx.listener(|_, _: &ReportBug, _, _| bug_report::open()))
			.on_action(cx.listener(|frame, _: &ZoomReset, _, cx| frame.reset_text_size(cx)))
			.on_action(cx.listener(|frame, _: &ZoomIn, _, cx| frame.step_text_size(1, cx)))
			.on_action(cx.listener(|frame, _: &ZoomOut, _, cx| frame.step_text_size(-1, cx)))
			.on_action(cx.listener(|frame, _: &GoProgress, window, cx| frame.unless_dialog(window, cx, |frame, _, cx| frame.go_space_page(SpacePage::Progress, cx))))
			.on_action(cx.listener(|frame, _: &Back, window, cx| frame.unless_dialog(window, cx, |frame, _, cx| frame.back(cx))))
			.on_action(cx.listener(|frame, _: &Forward, window, cx| frame.unless_dialog(window, cx, |frame, _, cx| frame.forward(cx))))
			.on_action(cx.listener(|frame, _: &Dismiss, window, cx| frame.dismiss(window, cx)))
			.on_key_down(cx.listener(Self::on_frame_key_down))
	}

	/// `root` answering what the window's own keys and menu ask of the window itself, which
	/// first-run setup answers too.
	pub(super) fn answering_window_keys(root: Div, cx: &mut Context<Self>) -> Div {
		root.on_action(cx.listener(|_, _: &ToggleFullScreen, window, _| window.toggle_fullscreen()))
			.on_action(cx.listener(|_, _: &MinimizeWindow, window, _| window.minimize_window()))
			.on_action(cx.listener(|_, _: &ZoomWindow, window, _| super::window::zoom(window)))
			.on_action(cx.listener(|frame, _: &CloseWindow, window, cx| frame.close_window(window, cx)))
	}

	/// Runs `act`, what a shortcut or a menu item does to the page, unless an open dialog has the
	/// keys: the page behind a dialog holds still, and nothing typed in the dialog is lost. During
	/// first-run setup no page is drawn yet, so nothing runs either.
	pub(crate) fn unless_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>, act: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>)) {
		if self.first_run.onboarding.is_none() && !dialog::has_keys(window, cx) {
			act(self, window, cx);
		}
	}

	/// Notes which control had the keys in the frame now on screen, before the next one is drawn.
	pub(super) fn note_keys(&mut self, window: &Window, cx: &mut Context<Self>) {
		if let Some(focused) = window.focused(cx).filter(|focused| self.focus.contains(focused, window)) {
			self.held_keys.drawn = Some(focused.downgrade());
		}
		if self.held_keys.wait.is_some() {
			cx.defer_in(window, Self::give_waited_keys);
		}
	}

	/// Gives the keys to the control they wait for, once it is drawn. Another page, or keys the
	/// learner has moved since, ends the wait.
	fn give_waited_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some((waited, place)) = self.held_keys.wait.take() else { return };
		let Some(control) = waited.upgrade() else { return };
		if place != *self.place.shown() || !self.focus.is_focused(window) {
			return;
		}
		if self.focus.contains(&control, window) {
			window.focus(&control, cx);
		} else {
			self.held_keys.wait = Some((waited, place));
		}
	}

	/// The keys of a control that leaves the screen go to the nearest thing still drawn around it, as
	/// a dialog is, else to the window: with the keys nowhere, the window hears no key of the list.
	/// Keys given to a control that is still to be drawn, as Find's field is while it comes in, wait
	/// for it with the window, since it may never be drawn, as a menu closed under a dialog is not.
	fn take_lost_keys(window: &mut Window, cx: &mut Context<Self>) -> Subscription {
		cx.on_focus_lost(window, |frame, window, cx| {
			if let Some(waited) = window.focused(cx).filter(|focused| frame.held_keys.drawn.as_ref().is_none_or(|drawn| *drawn != *focused)) {
				frame.held_keys.wait = Some((waited.downgrade(), frame.place.shown().clone()));
				window.focus(&frame.focus, cx);
				return;
			}
			let keys = window.focus_lost_restore_target(cx).unwrap_or_else(|| frame.focus.clone());
			window.focus(&keys, cx);
		})
	}

	fn on_frame_key_down(&mut self, event: &gpui_kit::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
		if in_text_field(window) {
			return;
		}
		// A menu or a pop-up card over the page answers its own keys, and the page behind it none.
		if popup::any_open("", cx) {
			return;
		}
		// Under a sheet of the top bar's the page behind takes no keys, though Follow may move it.
		let under_sheet = bar_sheet::any_shown(cx);
		if self.in_lesson() && !self.has_modal_other_than_enlarged(cx) && !under_sheet && self.lesson.update(cx, |page, cx| page.enlarged_key_down(event, cx)) {
			cx.stop_propagation();
			return;
		}
		// The problem shown over the chat still takes the page's choice keys.
		let problem_over = self.in_lesson() && !self.has_modal_other_than_enlarged(cx) && self.lesson.read(cx).problem_over_takes_keys();
		if ((self.has_open_modal(cx) || dialog::has_keys(window, cx)) && !problem_over) || under_sheet {
			return;
		}
		if self.in_graph() {
			if self.graph.update(cx, |graph, cx| graph.zoom_key_down(event, cx)) {
				cx.stop_propagation();
			}
			return;
		}
		if !self.in_lesson() {
			return;
		}
		let Some(input) = parse_choice_key(event) else {
			return;
		};
		let focused = window.focused(cx);
		// Enter and Space press the control that has the keys, so they reach the choices only while none has.
		let presses = matches!(input, ChoiceKeyInput::Enter | ChoiceKeyInput::Space);
		let on_control = focused.as_ref().is_some_and(|focused| focused.tab_stop);
		if !(presses && on_control) && self.lesson.update(cx, |page, cx| page.handle_choice_key(input, None, cx)) {
			cx.stop_propagation();
			return;
		}
		// Enter on the page itself, not on a focused key, presses the writing row's next key.
		let on_page = focused.is_none_or(|focused| focused == self.focus);
		if on_page && matches!(input, ChoiceKeyInput::Enter) && self.lesson.update(cx, crate::pages::lesson::LessonPage::enter_away) {
			cx.stop_propagation();
		}
	}

	/// The space whose page is open, or else the one open last, as today's active space.
	pub(super) fn active_space(&self, cx: &Context<Self>) -> Option<SharedString> {
		if let Some(space) = self.shown_space(cx) {
			return Some(space);
		}
		// A page of a space that is gone, or a chat in no space, has no active space.
		if self.place.shown().space().is_some() || matches!(self.place.shown(), Place::SavedLesson(_)) {
			return None;
		}
		let space = self.last_space.as_ref()?;
		(!self.gone(&Place::Space { id: space.clone(), page: SpacePage::Progress }, cx)).then(|| space.clone())
	}

	/// Opens `page` in the active space when one is open; otherwise opens the Graph of all spaces
	/// for `Graph`, or the start space's page for `Progress`, which names the page and so never
	/// lands in a chat, else the "+" page. A window that still opens goes there once it lands.
	pub(crate) fn go_space_page(&mut self, page: SpacePage, cx: &mut Context<Self>) {
		if self.opening {
			self.asked_first = Some(FirstAsk { page, study: false });
			return;
		}
		let place = match (self.active_space(cx), page) {
			(Some(id), page) => Place::Space { id, page },
			(None, SpacePage::Graph) => Place::Graph,
			(None, SpacePage::Progress) => self.start_space(cx).map_or(Place::NewSpace, |id| Place::Space { id, page: SpacePage::Progress }),
		};
		self.go(place, cx);
	}

	/// Opens `space`'s page for a new chat, closing the sidebar that lies over it, and the space's open
	/// file where it would cover the page, as Esc does, whatever page it starts from, and focusing
	/// the composer without letting `arrive()` steal focus back. When `clear_if_already_there` is
	/// true and the learner is already on that page, clears any
	/// draft text before focusing.
	pub(crate) fn go_new_chat(&mut self, space: SharedString, clear_if_already_there: bool, window: &mut Window, cx: &mut Context<Self>) {
		let target = Place::Space { id: space, page: SpacePage::Progress };
		let already_there = *self.place.shown() == target;
		if !already_there {
			self.skip_arrive_focus = true;
			self.go(target, cx);
		}
		if let Place::Space { id, page: SpacePage::Progress } = self.place.shown().clone() {
			// The composer is under the file's cover on a narrow page. Arriving forgets whether the
			// file covered it, so the page's width decides, as it does when the page is drawn.
			let covers = self.view_state.state().open_right_file(&id).is_some() && !fits_beside(f32::from(self.page_bounds.get().size.width), right_col_w(cx), cx.look().tokens.text_grow());
			self.close_sidebar_over(window, cx);
			if covers {
				self.progress.update(cx, |p, cx| p.close_file(window, cx));
			}
		}
		self.ask_page.update(cx, |ask, cx| {
			if already_there && clear_if_already_there {
				ask.clear_and_focus_field(window, cx);
			} else {
				ask.focus_field(window, cx);
			}
		});
	}

	/// Focuses the composer in the active space, else in the start place's space, closing a
	/// sidebar that lies over it first. With no space open it goes to the "+" page, where the window
	/// makes a space and its Ask box takes the keys. A window that still opens does it once it lands.
	pub(crate) fn go_study(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.opening {
			self.asked_first = Some(FirstAsk { page: SpacePage::Progress, study: true });
			return;
		}
		match self.active_space(cx).or_else(|| self.start_space(cx)) {
			Some(space) => self.go_new_chat(space, false, window, cx),
			None => self.go(Place::NewSpace, cx),
		}
	}

	/// Opens the window's first place: the page asked for while it opened, in the start space, else
	/// the start place.
	pub(super) fn open_first(&mut self, cx: &mut Context<Self>) {
		let asked = self.asked_first.take();
		let place = match (&asked, self.start_space(cx)) {
			(Some(ask), Some(id)) => Place::Space { id, page: ask.page },
			(Some(FirstAsk { page: SpacePage::Graph, .. }), None) => Place::Graph,
			_ => self.start_place(cx),
		};
		self.open_at(place, cx);
		if asked.is_some_and(|ask| ask.study) {
			// After the arrival, which gives the keys to the window.
			update_later(self.window, cx.entity(), cx, |frame, window, cx| frame.unless_dialog(window, cx, Self::go_study));
		}
	}

	pub(super) fn in_lesson(&self) -> bool {
		matches!(self.place.shown(), Place::SavedLesson(_))
	}

	pub(super) fn in_graph(&self) -> bool {
		matches!(self.place.shown(), Place::Space { page: SpacePage::Graph, .. } | Place::Graph)
	}

	/// The shortcuts list, from `?` or the app menu. A second `?` while it is open leaves it open.
	pub(crate) fn show_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.shortcuts.as_ref().is_some_and(|open| !open.closing()) {
			return;
		}
		// One of the two cards at a time: closed first, About gives the keys back to what had them.
		if let Some(about) = &mut self.about {
			about.close(window, cx);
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
		let card = Card { name: shortcuts::NAME, title: shortcuts::TITLE.into(), width, body: shortcuts::body(width, window, cx), has_cancel: false };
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
		if let Some(shortcuts) = &mut self.shortcuts {
			shortcuts.close(window, cx);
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
		let bar = cx.look().tokens.bar;
		let body = v_flex()
			.w_full()
			.gap(px(8.))
			.child(Words::new(format!("Version {VERSION}"), Role::Body, bar.ink).named("about", "version"))
			.child(Words::new("A desktop learning workspace.", Role::Ui, bar.muted).named("about", "line").wraps())
			.into_any_element();
		let card = Card { name: "about", title: "About godspeed".into(), width, body, has_cancel: false };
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

	/// Whether a dialog opened after the shortcuts list or About has the keys, so it lies over them.
	pub(super) fn cards_covered(&self, window: &Window, cx: &App) -> bool {
		let mut open = [&self.shortcuts, &self.about].into_iter().flatten().filter(|open| !open.closing()).peekable();
		open.peek().is_some() && dialog::has_keys(window, cx) && !open.any(|open| open.keys().contains_focused(window, cx))
	}

	/// Esc that no dialog, menu or pop-up took: it hides the menu row, leaves a field, or else
	/// closes the page's own thing, leaves Settings, or in a lesson stops the reply or asks to
	/// skip or discard.
	fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(dialog) = self.space_dialog.clone()
			&& !dialog.read(cx).open.closing()
		{
			dialog.update(cx, |s, cx| s.request_close(window, cx));
			return;
		}
		if self.hide_menu_row(cx) {
			return;
		}
		if self.progress_dialog_drawn(cx) {
			self.progress.update(cx, |p, cx| {
				p.close_enlarged_file(window, cx);
				p.close_mock_dialog(window, cx);
			});
			return;
		}
		// Any other dialog takes its own Esc, except while it is busy. The page behind it holds still.
		if dialog::has_keys(window, cx) {
			return;
		}
		// A menu or pop-up that is open without the keys, as after ⌘F, is still the top thing.
		if popup::close_all(window, cx) {
			return;
		}
		if self.corner.spot.close() {
			cx.notify();
			return;
		}
		if self.in_lesson() && self.lesson.read(cx).is_renaming() {
			self.lesson.update(cx, |lesson, cx| lesson.cancel_rename(window, cx));
			return;
		}
		if self.file_tools.update(cx, |tools, cx| tools.cancel_rename(cx)) {
			window.focus(&self.focus, cx);
			return;
		}
		if self.in_lesson() && let Some(card) = self.lesson.read(cx).steer_on_top(window, cx) {
			self.lesson.update(cx, |lesson, cx| lesson.close_approval_steer(&card, window, cx));
			return;
		}
		if self.in_graph() {
			let was_finding = self.graph.read(cx).find_open;
			if self.graph.update(cx, |graph, cx| graph.escape(window, cx)) {
				if !was_finding {
					window.focus(&self.focus, cx);
				}
				return;
			}
		}
		// The sidebar lying over the page is the top layer, then the chat's Find over the chat, then
		// the page, whose Esc stops a running reply. A field leaves its own focus first, but with
		// Find open the composer keeps its caret, so one Esc does one thing.
		let finding = self.in_lesson() && self.lesson.read(cx).find.is_some();
		if (!finding || self.sidebar_lies_over()) && in_text_field(window) {
			window.focus(&self.focus, cx);
			return;
		}
		if self.close_sidebar_over(window, cx) {
			return;
		}
		if matches!(self.place.shown(), Place::Space { page: SpacePage::Progress, .. }) && self.progress.read(cx).file_covering() {
			self.progress.update(cx, |p, cx| p.close_file(window, cx));
			return;
		}
		if finding {
			let in_find = self.lesson.read(cx).find.as_ref().is_some_and(|find| find.field.read(cx).focus_handle(cx).is_focused(window));
			self.lesson.update(cx, |lesson, cx| lesson.close_find(cx));
			if in_find {
				window.focus(&self.focus, cx);
			}
			return;
		}
		self.dismiss_active_place(window, cx);
	}

	fn dismiss_active_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		match self.place.shown() {
			Place::Deadline(_) => self.deadline_detail.update(cx, |detail, cx| {
				if detail.removing_mock.is_some() {
					detail.ask_remove_mock(None, cx);
				} else if detail.mock_box_open {
					detail.close_mock_box(cx);
				}
			}),
			Place::Settings => {
				if !self.settings.update(cx, |settings, cx| settings.escape(window, cx)) {
					self.leave_settings(cx);
				}
			}
			Place::Space { page: SpacePage::Graph, .. } | Place::Graph => {
				self.close_graph(cx);
			}
			// A click on the top bar takes the keys out of the enlarged view, and Esc still closes it.
			Place::SavedLesson(_) if self.lesson.read(cx).enlarged.is_some() && self.lesson.read(cx).panels.dialog.is_none() => {
				self.lesson.update(cx, |lesson, cx| lesson.close_enlarged(window, cx));
			}
			Place::SavedLesson(_) if !self.lesson.read(cx).has_open_modal() => {
				self.lesson.update(cx, |lesson, cx| lesson.escape(window, cx));
			}
			_ => {}
		}
	}

	/// Leaves Settings for the place visited before it, or the start place when there is none.
	fn leave_settings(&mut self, cx: &mut Context<Self>) {
		self.back(cx);
		if matches!(self.place.shown(), Place::Settings) {
			self.go_start(cx);
		}
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, size};
	use gs_json::json;

	use super::*;
	use crate::headless;
	use crate::records::Read;
	use crate::records::deadlines::Deadlines;
	use crate::records::feed::Snapshot;
	use crate::records::progress::SpaceProgress;
	use crate::records::settings_page::{AppearanceSettingsRecord, BootLaunch};
	use crate::records::spaces::Space;

	/// A window that runs `ask` before anything is read, then reads two spaces, then the launch
	/// settings: the learner was last in the second space, and is new when `onboarding`.
	fn opened_with(onboarding: bool, ask: impl FnOnce(&mut Frame, &mut Window, &mut Context<Frame>)) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
		let mut cx = headless::context();
		let (window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| {
			let since = cx.background_executor().now();
			cx.new(|cx| {
				let mut frame = Frame::fixed(Snapshot::waiting(since), window, cx);
				frame.opening = true;
				frame.first_run.allow_onboarding = true;
				frame
			})
		});
		cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| ask(frame, window, cx))).unwrap();
		cx.update(|cx| {
			let feed = frame.read(cx).feed.clone();
			let spaces = [json!({ "id": "spc_1", "name": "Calculus" }), json!({ "id": "spc_2", "name": "Wave Optics" })];
			feed.update(cx, |feed, cx| feed.change(|data| data.spaces = Read::Ready(spaces.iter().map(Space::from_summary).collect()), cx));
		});
		let boot = BootLaunch {
			onboarding,
			whats_new_since: None,
			appearance: AppearanceSettingsRecord::default(),
			old_setup_plugin: false,
			old_setup_codex: false,
			active_space: Some("spc_2".into()),
		};
		cx.update(|cx| frame.update(cx, |frame, cx| frame.finish_boot(Ok(boot), cx)));
		(cx, window, frame)
	}

	/// The Mac's Go menu opens a closed window and asks it for a page in one go.
	#[test]
	fn a_page_asked_for_while_the_window_opens_comes_in_the_space_it_was_last_in() {
		for page in [SpacePage::Graph, SpacePage::Progress] {
			let (mut cx, _window, frame) = opened_with(false, |frame, _, cx| frame.go_space_page(page, cx));
			cx.update(|cx| {
				let frame = frame.read(cx);
				assert_eq!(*frame.place.shown(), Place::Space { id: "spc_2".into(), page });
				assert_eq!(frame.last_space.as_deref(), Some("spc_2"), "the window forgot the space the learner was last in");
			});
		}
	}

	#[test]
	fn study_asked_for_while_the_window_opens_puts_the_keys_in_the_ask_box_of_the_space_it_was_last_in() {
		let (mut cx, window, frame) = opened_with(false, Frame::go_study);
		let draw = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		draw(&mut cx);
		// The page is drawn once its space is read, and its box takes the keys then.
		cx.update(|cx| {
			let feed = frame.read(cx).feed.clone();
			let read = |data: &mut Snapshot| {
				(data.deadlines, data.lessons) = (Read::Ready(Deadlines::default()), Read::Ready(Vec::new()));
				data.progress.insert("spc_2".into(), Read::Ready(SpaceProgress::from_payload(&json!({}))));
			};
			feed.update(cx, |feed, cx| feed.change(read, cx));
		});
		for _ in 0..3 {
			draw(&mut cx);
		}
		cx.update_window(window, |_, window, cx| {
			let frame = frame.read(cx);
			assert_eq!(*frame.place.shown(), Place::Space { id: "spc_2".into(), page: SpacePage::Progress });
			let input = frame.ask_page.read(cx).writing().read(cx).input().clone();
			assert!(input.focus_handle(cx).is_focused(window), "the Ask box does not have the keys");
		})
		.unwrap();
	}

	/// First-run setup draws no page, so an item of the Mac's Go menu does nothing there.
	#[test]
	fn first_run_setup_drops_the_page_asked_for_while_the_window_opened() {
		let (mut cx, _window, frame) = opened_with(true, |frame, _, cx| frame.go_space_page(SpacePage::Graph, cx));
		cx.update(|cx| {
			let frame = frame.read(cx);
			assert!(frame.first_run.onboarding.is_some(), "first-run setup did not open");
			assert_eq!(*frame.place.shown(), frame.start_place(cx));
		});
	}
}
