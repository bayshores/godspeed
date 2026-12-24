//! Keys as the terminal library reports them, turned into the editor's own.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::editor::{Key, Press};

/// The letters the editor uses with Ctrl, each with what its key types on a Russian or Ukrainian, a
/// Greek, a Hebrew and an Arabic keyboard layout. The Arabic layouts differ on the C key.
const SAME_KEY: [(char, &str); 11] = [
	('a', "фαשش"),
	('b', "иβנز"),
	('c', "сψבؤذ"),
	('d', "вδגي"),
	('e', "уεקث"),
	('f', "аφכب"),
	('h', "рηיا"),
	('j', "оξחت"),
	('k', "лκלن"),
	('u', "гθוع"),
	('w', "цς׳ص"),
];

/// The editor's letter on the key that typed `letter`. A terminal with the kitty keyboard protocol
/// sends Ctrl with the letter the keyboard layout types, so Ctrl+C is not always a Latin c.
fn latin_letter(letter: char) -> char {
	SAME_KEY.iter().find(|(_, others)| others.contains(letter)).map_or(letter, |(latin, _)| *latin)
}

/// The editor's key for a key event; None for a key being let go, and for one held with Command,
/// Super, Hyper or Meta: that is a shortcut of the terminal or the system, never typing.
pub(super) fn editor_key(event: &KeyEvent) -> Option<Key> {
	if event.kind == KeyEventKind::Release || event.modifiers.intersects(KeyModifiers::SUPER | KeyModifiers::HYPER | KeyModifiers::META) {
		return None;
	}
	let held = |modifier: KeyModifiers| event.modifiers.contains(modifier);
	let (ctrl, meta, shift) = (held(KeyModifiers::CONTROL), held(KeyModifiers::ALT), held(KeyModifiers::SHIFT));
	let code = match event.code {
		KeyCode::Char(letter) if ctrl => KeyCode::Char(latin_letter(letter)),
		code => code,
	};
	let press = match code {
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
	fn ctrl_finds_its_letter_on_another_keyboard_layout_and_typing_keeps_the_layouts_own() {
		// The C key of the Russian, Greek, Hebrew and two Arabic layouts.
		for letter in ['\u{441}', '\u{3c8}', '\u{5d1}', '\u{624}', '\u{630}'] {
			assert_eq!(key(KeyCode::Char(letter), KeyModifiers::CONTROL), Some(Key { ctrl: true, ..Key::plain(Press::Char('c')) }), "{letter}");
			assert_eq!(key(KeyCode::Char(letter), KeyModifiers::NONE), Some(Key::plain(Press::Char(letter))), "{letter} is typed");
		}
		assert_eq!(key(KeyCode::Char('\u{43e}'), KeyModifiers::CONTROL), Some(Key::plain(Press::Newline)), "the J key of the Russian layout");
	}

	#[test]
	fn ctrl_j_and_shift_enter_mean_a_new_line_and_a_released_key_is_nothing() {
		assert_eq!(key(KeyCode::Char('j'), KeyModifiers::CONTROL), Some(Key::plain(Press::Newline)));
		assert_eq!(key(KeyCode::Enter, KeyModifiers::SHIFT), Some(Key::plain(Press::Newline)));
		let released = KeyEvent::new_with_kind(KeyCode::Char('a'), KeyModifiers::NONE, KeyEventKind::Release);
		assert_eq!(editor_key(&released), None);
	}

	#[test]
	fn a_shortcut_of_the_terminal_or_the_system_types_nothing() {
		for modifier in [KeyModifiers::SUPER, KeyModifiers::HYPER, KeyModifiers::META] {
			for code in [KeyCode::Char('x'), KeyCode::Backspace, KeyCode::Left] {
				assert_eq!(key(code, modifier), None, "{modifier:?} {code:?}");
			}
		}
		assert_eq!(key(KeyCode::Char('x'), KeyModifiers::NONE), Some(Key::plain(Press::Char('x'))));
	}
}
