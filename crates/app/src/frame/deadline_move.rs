//! A deadline moved to another day from Home, with the notice whose Undo moves it back.

use std::rc::Rc;

use gpui_kit::{App, Entity, SharedString};

use super::Frame;
use crate::derive::week::day_words;
use crate::kit::notice::NoticeSpec;
use crate::kit::popup::OnAction;

/// Moves the open deadline `id` (named `name`, in the space color `color`) to `day`, YYYY-MM-DD,
/// keeping its time, and says so in a notice whose Undo moves it back.
pub(crate) fn move_deadline(frame: &Entity<Frame>, (id, name, color): (&SharedString, &SharedString, Option<usize>), day: &str, cx: &mut App) {
	let feed = frame.read(cx).feed().clone();
	let Some(before) = feed.update(cx, |feed, cx| feed.move_to(id, day, cx)) else { return };
	let undo: OnAction = {
		let id = id.clone();
		Rc::new(move |_, cx| {
			if feed.update(cx, |feed, cx| feed.move_to(&id, &before, cx)).is_none() {
				eprintln!("[week] couldn't move {id} back to {before}: its move is still saving or it is no longer open");
			}
		})
	};
	let words = format!("Moved {name} to {}.", day_words(day));
	frame.update(cx, |frame, cx| frame.notify_notice(NoticeSpec { space_color: color, words: words.into(), error: false, undo: Some(undo) }, cx));
}
