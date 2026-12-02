//! A deadline moved to another day from Home, with the notice whose Undo moves it back.

use std::rc::Rc;

use gpui_kit::{App, Entity, SharedString};

use super::Frame;
use crate::derive::week::day_words;
use crate::kit::notice::NoticeSpec;
use crate::kit::popup::OnAction;
use crate::records::feed::Moved;

/// Moves the open deadline `id` (named `name`, in the space color `color`) to `day`, YYYY-MM-DD,
/// keeping its time, and says so in a notice whose Undo moves it back.
pub(crate) fn move_deadline(frame: &Entity<Frame>, (id, name, color): (&SharedString, &SharedString, Option<usize>), day: &str, cx: &mut App) {
	let feed = frame.read(cx).feed().clone();
	let before = match feed.update(cx, |feed, cx| feed.move_to(id, day, cx)) {
		Moved::From(before) => before,
		Moved::Already => return,
		Moved::Refused => return refused(frame, color, "Couldn't move it. Try again.", cx),
	};
	let undo: OnAction = {
		let (id, frame) = (id.clone(), frame.clone());
		Rc::new(move |_, cx| {
			if matches!(feed.update(cx, |feed, cx| feed.move_to(&id, &before, cx)), Moved::Refused) {
				refused(&frame, color, "Couldn't undo that. Try again.", cx);
			}
		})
	};
	let words = format!("Moved {name} to {}.", day_words(day));
	frame.update(cx, |frame, cx| frame.notify_notice(NoticeSpec { space_color: color, words: words.into(), error: false, undo: Some(undo) }, cx));
}

/// A move the feed turned down, because the deadline is no longer open or its last save is out.
fn refused(frame: &Entity<Frame>, color: Option<usize>, words: &'static str, cx: &mut App) {
	frame.update(cx, |frame, cx| frame.notify_notice(NoticeSpec { space_color: color, words: words.into(), error: true, undo: None }, cx));
}
