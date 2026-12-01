//! A lone Alt on Windows and Linux: Alt pressed and released with no other key, button or window
//! switch in between, which shows or hides the menu bar in the system's own windows.

use gpui_kit::Modifiers;

/// Follows the modifier keys between presses.
pub(crate) struct LoneAlt {
	/// Alt went down while no other modifier was held, and nothing has happened since.
	armed: bool,
	/// No modifier was held at the last change.
	was_bare: bool,
}

impl Default for LoneAlt {
	/// A window opens with no modifier held.
	fn default() -> Self {
		LoneAlt { armed: false, was_bare: true }
	}
}

impl LoneAlt {
	/// The modifiers changed to `now`. True when this change ends a lone Alt.
	pub(crate) fn modifiers(&mut self, now: &Modifiers) -> bool {
		let only_alt = now.alt && !(now.control || now.shift || now.platform || now.function);
		let bare = !now.modified();
		let lone = bare && self.armed;
		self.armed = only_alt && (self.was_bare || self.armed);
		self.was_bare = bare;
		lone
	}

	/// A key that is not a modifier went down, a mouse button was pressed, or the window lost focus
	/// (Alt and Tab switching windows): the Alt held now is not a lone one.
	pub(crate) fn interrupt(&mut self) {
		self.armed = false;
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn alt() -> Modifiers {
		Modifiers { alt: true, ..Modifiers::none() }
	}

	fn alt_shift() -> Modifiers {
		Modifiers { alt: true, shift: true, ..Modifiers::none() }
	}

	fn ctrl_alt() -> Modifiers {
		Modifiers { control: true, alt: true, ..Modifiers::none() }
	}

	#[test]
	fn alt_pressed_and_released_alone_is_lone() {
		let mut keys = LoneAlt::default();
		assert!(!keys.modifiers(&alt()));
		assert!(keys.modifiers(&Modifiers::none()));
		// A second lone Alt works as the first did.
		assert!(!keys.modifiers(&alt()));
		assert!(keys.modifiers(&Modifiers::none()));
	}

	#[test]
	fn another_key_between_cancels() {
		let mut keys = LoneAlt::default();
		keys.modifiers(&alt());
		keys.interrupt();
		assert!(!keys.modifiers(&Modifiers::none()));
	}

	#[test]
	fn another_modifier_between_cancels_even_after_it_is_released() {
		let mut keys = LoneAlt::default();
		keys.modifiers(&alt());
		keys.modifiers(&alt_shift());
		keys.modifiers(&alt());
		assert!(!keys.modifiers(&Modifiers::none()));
	}

	#[test]
	fn alt_added_to_a_held_modifier_is_not_lone() {
		let mut keys = LoneAlt::default();
		keys.modifiers(&Modifiers { shift: true, ..Modifiers::none() });
		keys.modifiers(&alt_shift());
		keys.modifiers(&alt());
		assert!(!keys.modifiers(&Modifiers::none()));
	}

	#[test]
	fn alt_gr_is_not_alt() {
		// Windows reports AltGr as Ctrl and Alt together.
		let mut keys = LoneAlt::default();
		keys.modifiers(&ctrl_alt());
		assert!(!keys.modifiers(&Modifiers::none()));
	}

	#[test]
	fn alt_released_after_switching_back_to_the_window_is_not_lone() {
		// Alt and Tab: the window loses focus with Alt held and hears only the release later.
		let mut keys = LoneAlt::default();
		keys.modifiers(&alt());
		keys.interrupt();
		assert!(!keys.modifiers(&Modifiers::none()));
		assert!(!keys.modifiers(&alt()));
		assert!(keys.modifiers(&Modifiers::none()));
	}
}
