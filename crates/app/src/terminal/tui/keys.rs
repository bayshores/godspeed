//! Keys as the terminal library reports them, turned into the editor's own.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::editor::{Key, Press};

/// The editor's key for a key event; None for a key being let go.
pub(super) fn editor_key(event: &KeyEvent) -> Option<Key> {
	if event.kind == KeyEventKind::Release {
		return None;
	}
	let held = |modifier: KeyModifiers| event.modifiers.contains(modifier);
	let (ctrl, meta, shift) = (held(KeyModifiers::CONTROL), held(KeyModifiers::ALT), held(KeyModifiers::SHIFT));
	let press = match event.code {
		// A raw terminal sends Ctrl+J as the line feed itself.
		KeyCode::Char('j') if ctrl => return Some(Key::plain(Press::Newline)),
		KeyCode::Enter if shift => return Some(Key::plain(Press::Newline)),
		KeyCode::Char(character) => Press::Char(character),
		KeyCode::Enter => Press::Return,
		KeyCode::Left => Press::Left,
		KeyCode::Right => Press::Right,
		KeyCode::Up => Press::Up,
		KeyCode::Down => Press::Down,
		KeyCode::Home => Press::Home,
		KeyCode::End => Press::End,
		KeyCode::Backspace => Press::Backspace,
		KeyCode::Delete => Press::Delete,
		_ => Press::Other,
	};
	Some(Key { press, ctrl, meta })
}

#[cfg(test)]
mod tests {
	use super::*;

	fn key(code: KeyCode, modifiers: KeyModifiers) -> Option<Key> {
		editor_key(&KeyEvent::new(code, modifiers))
	}

	#[test]
	fn keys_keep_their_modifiers_and_the_others_are_named() {
		assert_eq!(key(KeyCode::Char('a'), KeyModifiers::NONE), Some(Key::plain(Press::Char('a'))));
		assert_eq!(key(KeyCode::Char('A'), KeyModifiers::SHIFT), Some(Key::plain(Press::Char('A'))), "a capital is its letter");
		assert_eq!(key(KeyCode::Char('c'), KeyModifiers::CONTROL), Some(Key { ctrl: true, ..Key::plain(Press::Char('c')) }));
		assert_eq!(key(KeyCode::Enter, KeyModifiers::ALT), Some(Key { meta: true, ..Key::plain(Press::Return) }));
		assert_eq!(key(KeyCode::Left, KeyModifiers::NONE), Some(Key::plain(Press::Left)));
		assert_eq!(key(KeyCode::F(5), KeyModifiers::NONE), Some(Key::plain(Press::Other)));
		assert_eq!(key(KeyCode::Esc, KeyModifiers::NONE), Some(Key::plain(Press::Other)));
	}

	#[test]
	fn ctrl_j_and_shift_enter_mean_a_new_line_and_a_released_key_is_nothing() {
		assert_eq!(key(KeyCode::Char('j'), KeyModifiers::CONTROL), Some(Key::plain(Press::Newline)));
		assert_eq!(key(KeyCode::Enter, KeyModifiers::SHIFT), Some(Key::plain(Press::Newline)));
		let released = KeyEvent::new_with_kind(KeyCode::Char('a'), KeyModifiers::NONE, KeyEventKind::Release);
		assert_eq!(editor_key(&released), None);
	}
}
