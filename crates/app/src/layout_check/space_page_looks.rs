//! How a space's page and its Chats and files sheet look, in the drawn window: the one bright key
//! while the learner writes, "N more" as a tile, the arrow tile at the end of the large words, the
//! teacher's note on one line and unfolding in place from its tile, the sheet's full-size keys and
//! its foot above the corner cards, and a Made row's count level with its name.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, Pixels, px, size};
use gs_base::clock;

use super::progress_views::{FULL, SPARSE, many_deadlines, new_space, progress_full};
use super::reach::{click_in_sight, sized_up};
use super::space_page_motion::next_frame;
use super::{HEIGHT, check_frame_rules, frames_asked_at_rest, max_channel_diff, open_in, sample_pixel, settle, tab_to};
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::Width;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::space_study::Note;
use crate::updater::{UpdateSnapshot, UpdateStatus};

fn space(id: &str) -> Place {
	Place::Space { id: id.into(), page: SpacePage::Progress }
}

/// Where `id` is drawn, its page's size up and all.
fn drawn(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: impl Into<ElementId>) -> Bounds<Pixels> {
	let id = id.into();
	cx.update_window(window, |_, window, _| sized_up(window, &id).unwrap_or_else(|| window.find(id).bounds())).unwrap()
}

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: impl Into<ElementId>) -> bool {
	let id = id.into();
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

/// A glass pixel of `bounds`, at its left side level with its middle, clear of its words.
fn glass_of(picture: &headless::Picture, bounds: Bounds<Pixels>) -> image::Rgba<u8> {
	sample_pixel(picture, bounds.left() + px(8.), bounds.center().y)
}

#[test]
fn writing_in_the_ask_box_quiets_the_lesson_tile_so_send_is_the_one_bright_key() {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| progress_full(clock::now_ms()), space(FULL));
	settle(&mut cx, window);
	let tile = drawn(&mut cx, window, ctl("progress", "lesson"));
	let before = glass_of(&headless::picture(&mut cx, window, "space-lesson-tile-at-rest"), tile);
	let input = cx.update(|cx| frame.read(cx).ask_page().read(cx).writing().read(cx).input().clone());
	cx.update_window(window, |_, window, cx| {
		input.update(cx, |input, cx| input.focus(window, cx));
		window.input("Why does Bayes' rule need the base rate?", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	// The tile is read where it stands now, in case the words moved the panel.
	let moved = drawn(&mut cx, window, ctl("progress", "lesson"));
	let after = glass_of(&headless::picture(&mut cx, window, "space-lesson-tile-while-writing"), moved);
	assert!(max_channel_diff(before, after) > 8, "the lesson tile stayed bright while Send lit: {before:?} then {after:?}");
}

#[test]
fn n_more_is_a_tile_with_its_own_glass_at_rest() {
	let (mut cx, window, _) = open_in(size(px(1440.), px(HEIGHT)), |_| many_deadlines(clock::now_ms()), space(FULL));
	settle(&mut cx, window);
	let key = drawn(&mut cx, window, ctl("progress", "more-deadlines"));
	let picture = headless::picture(&mut cx, window, "space-n-more");
	let (inside, beside) = (glass_of(&picture, key), sample_pixel(&picture, key.left() - px(4.), key.center().y));
	assert!(max_channel_diff(inside, beside) > 5, "\"N more\" is bare words at rest: {inside:?} inside, {beside:?} beside");
}

/// The large words end with a 40-point glass tile with an arrow, inside the window and inside the
/// words' key at every width; it opens the deadline, and a space with no deadline has none.
#[test]
fn the_large_words_end_with_an_arrow_tile_that_opens_their_deadline() {
	let arrow = || ElementId::Name("progress:nearest-arrow".into());
	for width in [720., 1100., 1440., 2200.] {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| progress_full(clock::now_ms()), space(FULL));
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, arrow()), "no arrow tile at the end of the large words at {width}");
		let laid = cx.update_window(window, |_, window, _| window.find(arrow()).bounds()).unwrap();
		assert!((f32::from(laid.size.width) - 40.).abs() <= 0.5 && (f32::from(laid.size.height) - 40.).abs() <= 0.5, "the arrow tile is not 40 points at {width}: {laid:?}");
		let (tile, words) = (drawn(&mut cx, window, arrow()), drawn(&mut cx, window, ctl("progress", "nearest")));
		assert!(tile.left() >= px(0.) && tile.right() <= px(width + 0.5), "the arrow tile left the window at {width}: {tile:?}");
		assert!(tile.left() >= words.left() - px(0.5) && tile.right() <= words.right() + px(0.5) && tile.bottom() <= words.bottom() + px(0.5), "the arrow tile sits outside the words' key at {width}: {tile:?} in {words:?}");
		click_in_sight(&mut cx, window, arrow());
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Deadline("dl_mid".into()), "the arrow tile did not open the deadline at {width}");
	}
	let (mut cx, window, _) = open_in(size(px(1440.), px(HEIGHT)), |_| new_space(clock::now_ms()), space(SPARSE));
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, arrow()), "a space with no deadline shows an arrow tile");
}

/// The probability space with a teacher's note that fits on its line.
fn short_note(now: i64) -> Snapshot {
	let mut data = progress_full(now);
	if let Some(Read::Ready(progress)) = data.progress.get_mut(FULL) {
		progress.note = Some(Note { text: "Bayes' rule next.".into(), at: None });
	}
	data
}

/// What a screen reader says for `id`.
fn said(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: &ElementId) -> Option<String> {
	cx.update_window(window, |_, window, _| window.find(id.clone()).label().map(ToOwned::to_owned)).unwrap()
}

/// Where the part under the teacher's note stands, frame by frame for 20 frames, then at rest.
fn film_under(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> (Vec<f32>, f32) {
	let under = |cx: &mut HeadlessAppContext| f32::from(drawn(cx, window, ctl("progress", "add-deadline")).top());
	let tops = (0..20)
		.map(|_| {
			next_frame(cx, window);
			under(cx)
		})
		.collect();
	settle(cx, window);
	(tops, under(cx))
}

/// The tops went from `from` to `to` one way, with at least three frames on the way.
fn travels(tops: &[f32], from: f32, to: f32) -> bool {
	let one_way = tops.windows(2).all(|pair| (pair[1] - pair[0]) * (to - from).signum() >= -0.5);
	let on_the_way = tops.iter().filter(|top| (**top - from).abs() > 0.5 && (**top - to).abs() > 0.5).count();
	one_way && on_the_way >= 3
}

/// A note that fits on its line is that line alone, with no tile.
#[test]
fn a_note_that_fits_its_line_shows_no_tile() {
	let (mut cx, window, _) = open_in(size(px(1440.), px(HEIGHT)), |_| short_note(clock::now_ms()), space(FULL));
	settle(&mut cx, window);
	let (ready, note) = (drawn(&mut cx, window, "txt:progress:ready"), drawn(&mut cx, window, "cut:progress:note"));
	assert!(f32::from(note.size.height) / f32::from(ready.size.height) < 1.4, "the short note took more than one line: {note:?}");
	assert!(!shows(&mut cx, window, ctl("progress", "whole-note")), "a note that fits its line has a tile");
}

/// A note longer than its line is one line ending in a 40-point chevron tile named for what it does.
/// From the keys the tile unfolds the whole note in place: the note's first line holds still, and
/// what is under it travels down in one glide, never back. Pressed again it folds, and what is
/// under it travels back up the same way. Nothing asks for frames at rest.
#[test]
fn a_long_note_unfolds_in_place_from_its_tile_and_folds_again() {
	let tile = ctl("progress", "whole-note");
	for width in [720., 1100., 1440.] {
		let (mut cx, window, _) = open_in(size(px(width), px(HEIGHT)), |_| progress_full(clock::now_ms()), space(FULL));
		settle(&mut cx, window);
		let key = drawn(&mut cx, window, tile.clone());
		assert!((f32::from(key.size.width) - 40.).abs() < 0.5 && (f32::from(key.size.height) - 40.).abs() < 0.5, "the note's tile is not 40 by 40 at {width}: {key:?}");
		assert_eq!(said(&mut cx, window, &tile).as_deref(), Some("Show the whole note"), "the folded note's tile at {width}");
		let (ready, folded) = (drawn(&mut cx, window, "txt:progress:ready"), drawn(&mut cx, window, "cut:progress:note"));
		let line = f32::from(ready.size.height);
		assert!(f32::from(folded.size.height) / line < 1.4, "the folded note took more than one line at {width}: {folded:?}");
		let rest = f32::from(drawn(&mut cx, window, ctl("progress", "add-deadline")).top());

		tab_to(&mut cx, window, &tile);
		cx.update_window(window, |_, window, cx| window.press("enter", cx)).unwrap();
		let (tops, unfolded) = film_under(&mut cx, window);
		let whole = drawn(&mut cx, window, "txt:progress:note");
		assert!(f32::from(whole.size.height) / line >= 1.6, "the unfolded note is not whole at {width}: {whole:?}");
		assert!((whole.top() - folded.top()).abs() < px(0.5), "the note's first line moved as it unfolded at {width}: {folded:?} then {whole:?}");
		assert!(unfolded > rest + line / 2. && travels(&tops, rest, unfolded), "what is under the note did not travel down in one glide at {width}: {rest} {tops:?} {unfolded}");
		assert_eq!(said(&mut cx, window, &tile).as_deref(), Some("Show less"), "the unfolded note's tile at {width}");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the unfolded note asks for frames at rest at {width}");

		cx.update_window(window, |_, window, cx| window.press("enter", cx)).unwrap();
		let (tops, refolded) = film_under(&mut cx, window);
		assert!((refolded - rest).abs() < 0.5 && travels(&tops, unfolded, rest), "what is under the note did not travel back up in one glide at {width}: {unfolded} {tops:?} {refolded}");
		assert!(shows(&mut cx, window, "cut:progress:note"), "the note did not fold again at {width}");
		assert_eq!(said(&mut cx, window, &tile).as_deref(), Some("Show the whole note"), "the folded note's tile at {width}");
	}
}

/// Under Reduce Motion the note unfolds at once: what is under it stands in its new place on the
/// next frame.
#[test]
fn under_reduce_motion_the_note_unfolds_at_once() {
	let (mut cx, window, _) = open_in(size(px(1440.), px(HEIGHT)), |_| progress_full(clock::now_ms()), space(FULL));
	cx.update(|cx| cx.set_reduce_motion(true));
	settle(&mut cx, window);
	let rest = drawn(&mut cx, window, ctl("progress", "add-deadline")).top();
	click_in_sight(&mut cx, window, ctl("progress", "whole-note"));
	next_frame(&mut cx, window);
	let next = drawn(&mut cx, window, ctl("progress", "add-deadline")).top();
	settle(&mut cx, window);
	let end = drawn(&mut cx, window, ctl("progress", "add-deadline")).top();
	assert!(end > rest && (next - end).abs() < px(0.5), "under Reduce Motion what is under the note went from {rest:?} to {next:?}, then {end:?}");
}

/// In the sheet every key is a full-size key, and adding files is the word tile the empty page
/// uses, never a bare "+".
#[test]
fn the_sheets_keys_are_full_size() {
	let (mut cx, window, _) = open_in(size(px(1440.), px(HEIGHT)), |_| progress_full(clock::now_ms()), space(FULL));
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("progress", "chats-and-files"));
	settle(&mut cx, window);
	for thing in ["new-chat", "all-sessions", "add"] {
		let key = drawn(&mut cx, window, ctl("ow-files", thing));
		assert!(f32::from(key.size.height) >= 39.5, "the sheet's {thing} key is {} tall, not 40", f32::from(key.size.height));
	}
	assert!(shows(&mut cx, window, "txt:ow-files:add"), "the sheet's Add files key has no words");
}

/// In the shortest, narrowest window, with a notice in the corner, the sheet ends above the corner
/// cards, so none of its rows is ever under them, and the gate sees the two.
#[test]
fn the_sheet_ends_above_the_corner_cards() {
	let (mut cx, window, _) = open_in(size(px(720.), px(600.)), |_| progress_full(clock::now_ms()), space(FULL));
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("progress", "chats-and-files"));
	settle(&mut cx, window);
	let (sheet, corner) = (drawn(&mut cx, window, reg("chats-files:sheet")), drawn(&mut cx, window, reg("corner-slot")));
	assert!(sheet.bottom() <= corner.top(), "the sheet {sheet:?} reaches under the corner cards {corner:?}");
	let breaches = check_frame_rules(&mut cx, window, Width::Narrow, false);
	assert!(breaches.is_empty(), "the sheet over a corner card breaks the rules: {breaches:#?}");
}

/// In a window 600 tall with three corner cards up, the sheet still shows its head and the chats'
/// head and two rows whole, however little room the cards leave.
#[test]
fn the_sheet_keeps_its_head_and_two_rows_under_three_corner_cards() {
	let (mut cx, window, frame) = open_in(size(px(720.), px(600.)), |_| progress_full(clock::now_ms()), space(FULL));
	cx.update(|cx| frame.update(cx, two_more_cards));
	settle(&mut cx, window);
	// The three cards cover the whole page at this size, so the sheet opens from the keys.
	cx.update_window(window, |_, window, cx| window.press("secondary-b", cx)).unwrap();
	settle(&mut cx, window);
	let lists = drawn(&mut cx, window, reg("scroll:chats-files"));
	let rows: Vec<Bounds<Pixels>> = cx
		.update_window(window, |_, window, _| {
			let mut rows: Vec<Bounds<Pixels>> = window
				.elements()
				.into_iter()
				.filter(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.strip_prefix("ctl:ow-files:chat-").is_some_and(|rest| !rest.starts_with("filter") && !rest.starts_with("steps"))))
				.map(|el| el.bounds())
				.collect();
			rows.sort_by(|a, b| a.top().partial_cmp(&b.top()).unwrap());
			rows
		})
		.unwrap();
	assert!(rows.len() >= 2, "the sheet lists {} chats, not two or more", rows.len());
	assert!(rows[1].bottom() <= lists.bottom() + px(0.5), "the sheet's lists {lists:?} end before its second chat row {:?}", rows[1]);
}

/// Puts the old-setup and update cards in the corner beside the teacher's, three cards in all.
fn two_more_cards(frame: &mut crate::frame::Frame, cx: &mut gpui_kit::Context<crate::frame::Frame>) {
	frame.set_old_setup_fixture(true, true, "~/godspeed", cx);
	frame.set_update_snapshot_fixture(Some(UpdateSnapshot { status: UpdateStatus::Downloading, version: Some("0.7.0".to_owned()), percent: Some(42), revision: 1 }), cx);
}

/// The page keeps the room above the lasting corner cards, so no card lies over a key of the page or
/// of the file open beside it: with the teacher's card alone and with three cards, at 720, 1020 and
/// 1440 wide, with and without a file open. At 720 by 600 three cards cover the window whole, which
/// is the corner stack's own fault, so that size is asked with the teacher's card alone.
#[test]
fn the_corner_cards_lie_over_no_key_of_the_page() {
	for (w, h, cards) in [(720., 600., &[false][..]), (720., 900., &[false, true]), (1020., 800., &[false, true]), (1440., 900., &[false, true])] {
		for &three in cards {
			for file in [false, true] {
				let (mut cx, window, frame) = open_in(size(px(w), px(h)), |_| progress_full(clock::now_ms()), space(FULL));
				if three {
					cx.update(|cx| frame.update(cx, two_more_cards));
				}
				if file {
					let id = cx.update(|cx| frame.read(cx).feed().read(cx).data().progress.get(FULL).and_then(|read| read.ready()).and_then(|p| p.space_files.first().map(|f| f.id.clone())));
					cx.update(|cx| frame.update(cx, |f, cx| f.open_right_file(FULL.into(), id.expect("the full space has files"), 1, false, cx)));
				}
				settle(&mut cx, window);
				let shot = format!("sp-cards-{}-{}{w}x{h}", if three { 3 } else { 1 }, if file { "file-" } else { "" });
				headless::picture(&mut cx, window, &shot);
				let found = cx.update_window(window, |_, window, _| super::rules::Found::all(&window.elements())).unwrap();
				let cards = found.iter().filter(|element| element.name.starts_with("reg:corner-cards")).count();
				assert_eq!(cards, 1, "{shot}: the corner cards are not drawn");
				let breaches = super::rules::cards_clear_of_keys(&found);
				assert!(breaches.is_empty(), "{shot}: {breaches:#?}");
			}
		}
	}
}

/// A Made row's count stands level with its name's first line.
#[test]
fn a_made_rows_count_is_level_with_its_name() {
	let (mut cx, window, _) = open_in(size(px(1440.), px(HEIGHT)), |_| progress_full(clock::now_ms()), space(FULL));
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("progress", "chats-and-files"));
	settle(&mut cx, window);
	let pairs: Vec<(Bounds<Pixels>, Bounds<Pixels>)> = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.into_iter()
				.filter_map(|el| match el.path().last() {
					Some(ElementId::Name(name)) => name.strip_prefix("txt:progress:made-meta-").map(|id| (id.to_owned(), el.bounds())),
					_ => None,
				})
				.filter_map(|(id, meta)| window.try_find(ElementId::Name(format!("txt:progress:made-{id}").into())).map(|name| (name.bounds(), meta)))
				.collect()
		})
		.unwrap();
	assert!(!pairs.is_empty(), "the sheet shows no Made rows");
	let line = cx.update(|cx| f32::from(cx.look().tokens.type_.ui.line));
	for (name, meta) in pairs {
		let (name_mid, meta_mid) = (f32::from(name.top()) + line / 2., f32::from(meta.center().y));
		assert!((name_mid - meta_mid).abs() <= 0.5, "a Made row's count sits {:.1} points off its name: {name:?} and {meta:?}", meta_mid - name_mid);
	}
}
