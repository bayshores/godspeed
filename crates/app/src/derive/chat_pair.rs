//! Where a chat in a space stands in its page: one column at reading width, and with the right
//! column beside it, the two centered together as one pair.

/// The chat's column is never narrower than this, in points.
const CHAT_LEAST: f32 = 296.;

/// The widths of a chat's column and of the whole pair, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PairWidths {
	pub(crate) chat: f32,
	pub(crate) pair: f32,
}

/// `room` is the page's width inside its margins, `chat_widest` the chat's column at its reading
/// measure with its padding, and `right` the right column with its gap, times the share of it that
/// shows. The chat keeps its reading width while the room holds both, and gives up what is missing.
pub(crate) fn pair_widths(room: f32, chat_widest: f32, right: f32) -> PairWidths {
	let chat = chat_widest.min(room - right).max(CHAT_LEAST);
	PairWidths { chat, pair: chat + right }
}

/// A pair is never shorter than this, in points, so in a window of a laptop's height it takes the
/// whole room, and only a tall window shows it standing in the middle.
const PAIR_LEAST: f32 = 960.;

/// How tall a pair stands in a room `room` tall: as tall as the one of its two columns that needs
/// more, never shorter than `PAIR_LEAST` and never taller than the room. `drawn` is how tall it was
/// drawn last, and each slack how much of that column's scrolling room its content left empty then
/// (below zero when it scrolls). A right column with no slack (an open file) takes the whole room.
pub(crate) fn pair_height(room: f32, drawn: f32, chat_slack: f32, right_slack: Option<f32>) -> f32 {
	let Some(right_slack) = right_slack else {
		return room;
	};
	// Whole points, so a slack that wavers below a point never moves the pair.
	(drawn - chat_slack.min(right_slack)).round().clamp(PAIR_LEAST.min(room), room)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_chat_keeps_its_reading_width_while_the_room_holds_the_pair() {
		assert_eq!(pair_widths(1416., 724., 384.), PairWidths { chat: 724., pair: 1108. });
		assert_eq!(pair_widths(1416., 724., 0.), PairWidths { chat: 724., pair: 724. });
		// Halfway in, the right column's share widens the pair.
		assert_eq!(pair_widths(1416., 724., 192.), PairWidths { chat: 724., pair: 916. });
	}

	#[test]
	fn a_tight_room_narrows_the_chat_never_below_its_least() {
		assert_eq!(pair_widths(936., 724., 384.), PairWidths { chat: 552., pair: 936. });
		assert_eq!(pair_widths(500., 724., 384.), PairWidths { chat: CHAT_LEAST, pair: CHAT_LEAST + 384. });
	}

	#[test]
	fn the_pair_is_as_tall_as_its_taller_column_needs() {
		// Both columns leave room: the pair shrinks by the smaller slack.
		assert_eq!(pair_height(1200., 1200., 100., Some(150.)), 1100.);
		assert_eq!(pair_height(1200., 1100., 0., Some(50.)), 1100.);
		// Never below its least, nor above a room shorter than that.
		assert_eq!(pair_height(1200., 1200., 500., Some(600.)), PAIR_LEAST);
		assert_eq!(pair_height(800., 800., 300., Some(200.)), 800.);
		// A chat that scrolls grows the pair by as much, up to the whole room.
		assert_eq!(pair_height(1200., 1000., -40., Some(0.)), 1040.);
		assert_eq!(pair_height(1200., 1200., -400., Some(300.)), 1200.);
		// An open file takes the whole room.
		assert_eq!(pair_height(1200., 700., 300., None), 1200.);
	}

	#[test]
	fn a_pair_drawn_where_it_needs_stays_there() {
		let first = pair_height(1200., 1200., 100., Some(150.));
		// Drawn 100 shorter, both slacks are 100 smaller.
		assert_eq!(pair_height(1200., first, 0., Some(50.)), first);
		// A slack that wavers by a fraction never moves it.
		assert_eq!(pair_height(1200., first, 0.3, Some(50.2)), first);
	}
}
