//! The menu row on Windows and Linux: the app's menus in a row above the top bar, shown and hidden
//! by a lone Alt, as a system window's menu bar is. Esc or a pick hides it. The Mac has its menu
//! bar, so there nothing shows the row.

use gpui_kit::{Context, Div};

use super::Frame;

#[derive(Default)]
pub(crate) struct MenuRow {
	/// Whether the row shows above the top bar.
	pub(crate) shown: bool,
	#[cfg(not(target_os = "macos"))]
	alt: crate::os::lone_alt::LoneAlt,
}

impl MenuRow {
	/// The window came to the front or left it: an Alt held now was not pressed here alone.
	pub(super) fn window_switched(&mut self) {
		#[cfg(not(target_os = "macos"))]
		self.alt.interrupt();
	}
}

impl Frame {
	/// Hides the menu row. True when it was showing.
	pub(crate) fn hide_menu_row(&mut self, cx: &mut Context<Self>) -> bool {
		let shown = std::mem::take(&mut self.menu_row.shown);
		if shown {
			cx.notify();
		}
		shown
	}

	/// Shows the row as a lone Alt does, for the Mac's checks of it.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn show_menu_row(&mut self, cx: &mut Context<Self>) {
		self.menu_row.shown = true;
		cx.notify();
	}

	/// `root` hearing the lone Alt that shows or hides the menu row.
	pub(super) fn hearing_alt(root: Div, cx: &mut Context<Self>) -> Div {
		#[cfg(target_os = "macos")]
		{
			let _ = cx;
			root
		}
		#[cfg(not(target_os = "macos"))]
		{
			use gpui_kit::prelude::*;
			use gpui_kit::{KeyDownEvent, ModifiersChangedEvent, MouseDownEvent};
			root.on_modifiers_changed(cx.listener(|frame, event: &ModifiersChangedEvent, _, cx| {
				if frame.menu_row.alt.modifiers(&event.modifiers) {
					frame.menu_row.shown = !frame.menu_row.shown;
					cx.notify();
				}
			}))
			.capture_key_down(cx.listener(|frame, event: &KeyDownEvent, _, _| frame.menu_row.alt.key(&event.keystroke)))
			.capture_any_mouse_down(cx.listener(|frame, _: &MouseDownEvent, _, _| frame.menu_row.alt.interrupt()))
		}
	}
}
