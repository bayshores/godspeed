//! Where a chat in a space stands in its page: one column at reading width, and with the right
//! column beside it, the two centered together as one pair, the chat narrowing so the sky keeps a
//! side wide enough for it on each side while the page has room.

/// Breathing margin kept on each side of the chat pair when room allows, so stars frame both sides.
const SIDE_LEAST: f32 = 100.;

/// The chat's column is never narrower than this, in points.
const CHAT_LEAST: f32 = 296.;

/// The widths of a chat's column and of the whole pair, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PairWidths {
	pub(crate) chat: f32,
	pub(crate) pair: f32,
}

/// The chat's column beside `right` in `room`: its reading width (`chat_widest`) while the room
/// holds both, giving up what is missing.
fn filling(room: f32, chat_widest: f32, right: f32) -> f32 {
	chat_widest.min(room - right).max(CHAT_LEAST)
}

/// How much of a page padded by `pad` the two sides of the pair keep for the sky, so each side
/// holds one (`SIDE_LEAST` from the glass to the page's edge).
fn sky_sides(pad: f32) -> f32 {
	2. * (SIDE_LEAST - pad).max(0.)
}

/// Whether a page `room` wide inside its padding `pad` holds the pair with the chat at its `least`
/// and a sky on each side, `right` being the whole right column with its gap.
pub(crate) fn holds_sky_beside(room: f32, pad: f32, least: f32, right: f32) -> bool {
	room - right - least >= sky_sides(pad) - 0.5
}

/// `room` is the page's width inside its padding `pad`, `chat` the chat's column at its least and
/// at its reading measure, each with its padding, `right` the right column with its gap, times the
/// share of it that shows, and `sky` how much of a sky the pair keeps beside it, from 0 to 1 as it
/// glides. With the sky, the chat narrows toward its least so each side keeps room for one; without,
/// it keeps its reading width while the room holds both, and gives up what is missing.
pub(crate) fn pair_widths(room: f32, pad: f32, (least, widest): (f32, f32), right: f32, sky: f32) -> PairWidths {
	let fill = filling(room, widest, right);
	let kept = (room - right - sky_sides(pad)).max(least).min(fill);
	let chat = fill + (kept - fill) * sky;
	PairWidths { chat, pair: chat + right }
}

/// The widths while the right column glides out of a page too narrow for the pair: the chat never
/// stands narrower than it last stood beside the column (`beside`), nor wider than it will alone,
/// and widens to its width alone as the column goes; a pair wider than `room` reaches past it.
pub(crate) fn leaving_widths(room: f32, chat_widest: f32, right: f32, beside: f32) -> PairWidths {
	let alone = chat_widest.min(room).max(CHAT_LEAST);
	let chat = filling(room, chat_widest, right).max(beside.min(alone));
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

	const CHAT: (f32, f32) = (520., 724.);

	#[test]
	fn the_chat_keeps_its_reading_width_while_the_room_holds_the_pair() {
		for sky in [0., 1.] {
			assert_eq!(pair_widths(1416., 12., CHAT, 384., sky), PairWidths { chat: 724., pair: 1108. });
			assert_eq!(pair_widths(1416., 12., CHAT, 0., sky), PairWidths { chat: 724., pair: 724. });
			// Halfway in, the right column's share widens the pair.
			assert_eq!(pair_widths(1416., 12., CHAT, 192., sky), PairWidths { chat: 724., pair: 916. });
		}
	}

	#[test]
	fn a_tight_room_narrows_the_chat_never_below_its_least() {
		assert_eq!(pair_widths(936., 12., CHAT, 384., 0.), PairWidths { chat: 552., pair: 936. });
		assert_eq!(pair_widths(500., 12., CHAT, 384., 0.), PairWidths { chat: CHAT_LEAST, pair: CHAT_LEAST + 384. });
	}

	#[test]
	fn the_chat_narrows_to_keep_a_sky_on_each_side() {
		// Beside the open sidebar at 1440 wide, the page is 1134 wide: the chat gives up 174 points
		// so each side keeps 100 from the glass to the page's edge.
		assert!(holds_sky_beside(1110., 12., 520., 384.));
		let widths = pair_widths(1110., 12., CHAT, 384., 1.);
		assert_eq!(widths, PairWidths { chat: 550., pair: 934. });
		assert_eq!((1110. - widths.pair) / 2. + 12., SIDE_LEAST);
		// Never below its least: a page that cannot hold both keeps today's pair, which fills it.
		assert!(!holds_sky_beside(1076., 12., 520., 384.));
		assert_eq!(pair_widths(1076., 12., CHAT, 384., 0.), PairWidths { chat: 692., pair: 1076. });
		// Gliding between the two, the chat stands between its two widths.
		assert_eq!(pair_widths(1110., 12., CHAT, 384., 0.5).chat, (550. + 724.) / 2.);
		// A chat alone keeps its reading width wherever a page holds the pair.
		assert_eq!(pair_widths(936., 12., CHAT, 0., 1.).chat, 724.);
	}

	#[test]
	fn a_leaving_column_never_squeezes_the_chat() {
		// Crossing the line a little at a time, the chat widens from its width beside the column.
		assert_eq!(leaving_widths(926., 724., 384., 542.), PairWidths { chat: 542., pair: 926. });
		assert_eq!(leaving_widths(926., 724., 192., 542.), PairWidths { chat: 724., pair: 916. });
		// A window made much narrower at once: the chat takes its width alone at once, and the
		// leaving column reaches past the page.
		assert_eq!(leaving_widths(680., 724., 384., 724.), PairWidths { chat: 680., pair: 1064. });
		assert_eq!(leaving_widths(680., 724., 0., 724.), PairWidths { chat: 680., pair: 680. });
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
