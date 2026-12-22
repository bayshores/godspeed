//! How a space's page and its sidebar look, in the drawn window: the one bright key while the
//! learner writes, "N more" as a tile, the arrow tile at the end of the large words, an empty
//! space's question whole at the largest text size, the teacher's note on one line and unfolding
//! in place from its tile, the sidebar's full-size keys and its right edge left of the corner
//! card, one corner card at a time, a Made row's word level with its name, a long deadline name
//! whole, one column's shared right edge, the corner title clear of the panel, and a page that
//! could not be read.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, Pixels, px, size};
use gs_base::clock;

use super::progress_views::{FULL, SPARSE, many_deadlines, new_space, progress_full};
use super::reach::{click_in_sight, every_key_clears_the_corner, region_bounds, sized_up};
use super::rules;
use super::screens_tab_row::found;
use super::space_page_motion::next_frame;
use super::{HEIGHT, check_frame_rules, frames_asked_at_rest, max_channel_diff, open_in, open_whole_in, sample_pixel, settle, show_sidebar, tab_to, views};
use crate::headless;
use crate::kit::one_window::chats_rail::CHAT_ROW;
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

/// An empty space's question shows whole at the largest text size, narrow and wide: it wraps onto
/// every line it needs, never cut.
#[test]
fn the_empty_spaces_question_shows_whole_at_the_largest_text_size() {
	let largest = crate::view_state::TEXT_SIZES[crate::view_state::TEXT_SIZES.len() - 1];
	for width in [720., 1440.] {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| new_space(clock::now_ms()), space(SPARSE));
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_text_size(largest, cx)));
		settle(&mut cx, window);
		let question = ElementId::Name("txt:progress:question".into());
		assert!(shows(&mut cx, window, question.clone()), "the question is not whole words at {width}");
		// The question wraps (`txt:`, never a clamp's `cut:`) onto more than one line at 720.
		let line = cx.update(|cx| f32::from(cx.look().tokens.type_.large.line));
		let tall = f32::from(cx.update_window(window, |_, window, _| window.find(question).bounds()).unwrap().size.height);
		assert!(width > 720. || tall > line + 0.5, "the question takes {tall} points at {width}, one line of {line}");
		let words = rules::within(found(&mut cx, window), "reg:progress:words");
		assert!(!words.is_empty(), "no large words at {width}");
		let cut: Vec<String> = rules::no_text_cut_off(&words).into_iter().filter(|breach| breach.contains("txt:progress:question ")).collect();
		assert!(cut.is_empty(), "the question is cut at {width}:\n{}", cut.join("\n"));
	}
}

/// A deadline's name longer than two lines shows whole, and stays beside the panel.
#[test]
fn a_long_deadline_name_takes_every_line_it_needs() {
	let long = |now| {
		let mut data = progress_full(now);
		if let Read::Ready(lists) = &mut data.deadlines {
			for deadline in lists.open.iter_mut().filter(|deadline| deadline.id == "dl_mid") {
				deadline.name = "Midterm 2 on conditional probability, Bayes' rule, independence, random variables, expectation, variance and the law of total probability".into();
			}
		}
		data
	};
	let (mut cx, window, _) = open_whole_in(size(px(1440.), px(HEIGHT)), |_| long(clock::now_ms()), space(FULL));
	settle(&mut cx, window);
	let title = drawn(&mut cx, window, ElementId::Name("txt:progress:nearest-title".into()));
	let panel = drawn(&mut cx, window, reg("progress:panel"));
	let line = cx.update(|cx| cx.look().tokens.type_.large.line);
	assert!(title.size.height > line * 2.5, "the name takes {:?} at a line of {line:?}", title.size.height);
	assert!(title.right() <= panel.left(), "the name {title:?} reaches the panel {panel:?}");
}

/// A page that opens in one column has its panel under its words from the start: the guess it is laid
/// out by before it is measured is not glided away from over the words.
#[test]
fn a_page_opening_in_one_column_never_lays_its_panel_over_the_words() {
	let (mut cx, window, _) = open_in(size(px(1100.), px(HEIGHT)), |_| progress_full(clock::now_ms()), space(FULL));
	// The guess, then the measure.
	next_frame(&mut cx, window);
	for frame in 0..30 {
		next_frame(&mut cx, window);
		let words = drawn(&mut cx, window, reg("progress:words"));
		let panel = drawn(&mut cx, window, reg("progress:panel"));
		assert!(words.bottom() <= panel.top(), "frame {frame}: the panel {panel:?} lies over the words {words:?}");
	}
}

/// In one column the rows' days end where the panel ends.
#[test]
fn in_one_column_a_rows_day_ends_at_the_panels_edge() {
	let (mut cx, window, _) = open_in(size(px(1100.), px(HEIGHT)), |_| progress_full(clock::now_ms()), space(FULL));
	settle(&mut cx, window);
	let day = drawn(&mut cx, window, ElementId::Name("txt:progress:deadline-dl_quiz4-day".into()));
	let panel = drawn(&mut cx, window, reg("progress:panel"));
	assert!((day.right() - panel.right()).abs() <= px(0.5), "the day ends at {:?} and the panel at {:?}", day.right(), panel.right());
}

/// The corner card's title row gives way to the panel it stands beside, never lying on its edge.
#[test]
fn the_corner_title_stands_clear_of_the_panel() {
	let mut beside = 0;
	for (width, height) in [1000., 1100., 1700., 1800.].into_iter().flat_map(|width| [560., 640., 720.].map(|height| (width, height))) {
		let (mut cx, window, _) = open_whole_in(size(px(width), px(height)), |_| progress_full(clock::now_ms()), space(FULL));
		settle(&mut cx, window);
		if !shows(&mut cx, window, reg("corner-title")) {
			continue;
		}
		let card = drawn(&mut cx, window, reg("corner-card"));
		let panel = drawn(&mut cx, window, reg("progress:panel"));
		// Only a panel that leaves the title its least room can be cleared.
		if panel.top() < card.bottom() && panel.bottom() > card.top() && card.right() - panel.right() > px(180.) {
			beside += 1;
			assert!(!card.intersects(&panel), "at {width}x{height} the title {card:?} lies on the panel {panel:?}");
		}
	}
	assert!(beside > 0, "no window rests the title beside the panel");
}

/// A page that could not be read says so well below the top bar's tabs, over its key.
#[test]
fn a_page_that_could_not_be_read_says_so_in_the_middle_of_its_room() {
	let (mut cx, window, _) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), space(SPARSE));
	settle(&mut cx, window);
	let words = drawn(&mut cx, window, ElementId::Name("txt:progress:page-failed".into()));
	let key = drawn(&mut cx, window, ctl("progress", "page-failed-retry"));
	assert!(words.top() > px(200.), "the words stand right under the tabs, at {words:?}");
	assert!(key.top() >= words.bottom(), "the key {key:?} is not under the words {words:?}");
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
	let under = |cx: &mut HeadlessAppContext| f32::from(drawn(cx, window, ctl("progress", "deadline-dl_quiz4")).top());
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
		let rest = f32::from(drawn(&mut cx, window, ctl("progress", "deadline-dl_quiz4")).top());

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

/// Under Reduce Motion the note unfolds at once: what is under it stands in its new place under the
/// note on the next frame.
#[test]
fn under_reduce_motion_the_note_unfolds_at_once() {
	let (mut cx, window, _) = open_in(size(px(1440.), px(HEIGHT)), |_| progress_full(clock::now_ms()), space(FULL));
	cx.update(|cx| cx.set_reduce_motion(true));
	settle(&mut cx, window);
	let under = |cx: &mut HeadlessAppContext| drawn(cx, window, ctl("progress", "deadline-dl_quiz4")).top();
	let rest = under(&mut cx);
	click_in_sight(&mut cx, window, ctl("progress", "whole-note"));
	next_frame(&mut cx, window);
	let next = under(&mut cx);
	settle(&mut cx, window);
	let end = under(&mut cx);
	assert!(end > rest && (next - end).abs() < px(0.5), "under Reduce Motion what is under the note went from {rest:?} to {next:?}, then {end:?}");
}

/// In the sidebar the heads' + keys are full-size tiles, and Show all is a row of the chats list,
/// as tall as a chat.
#[test]
fn the_sidebars_keys_are_full_size() {
	let (mut cx, window, _) = open_in(size(px(1440.), px(HEIGHT)), |_| progress_full(clock::now_ms()), space(FULL));
	settle(&mut cx, window);
	show_sidebar(&mut cx, window);
	for thing in ["new-chat", "add"] {
		let key = drawn(&mut cx, window, ctl("sidebar", thing));
		assert!(f32::from(key.size.height) >= 39.5, "the sidebar's {thing} key is {} tall, not 40", f32::from(key.size.height));
	}
	let (all, chat) = (drawn(&mut cx, window, ctl("sidebar", "all-sessions")), px(CHAT_ROW));
	assert!((all.size.height - chat).abs() < px(0.5), "the sidebar's Show all row is {:?} tall, not a chat row's {chat:?}", all.size.height);
}

/// In the shortest, narrowest window, with the teacher's card in the corner, the sidebar over the
/// page ends left of it, so none of its rows is ever under it, and the gate sees the two.
#[test]
fn the_sidebar_over_the_page_ends_left_of_the_corner_card() {
	let (mut cx, window, _) = open_in(size(px(720.), px(600.)), |_| progress_full(clock::now_ms()), space(FULL));
	settle(&mut cx, window);
	show_sidebar(&mut cx, window);
	let sidebar = cx.update_window(window, |_, window, _| region_bounds(window, "reg:sidebar")).unwrap().expect("the sidebar is not drawn");
	let corner = drawn(&mut cx, window, reg("corner-slot"));
	assert!(sidebar.right() <= corner.left(), "the sidebar {sidebar:?} reaches under the corner card {corner:?}");
	let breaches = check_frame_rules(&mut cx, window, Width::Narrow);
	assert!(breaches.is_empty(), "the sidebar beside a corner card breaks the rules: {breaches:#?}");
}

/// Makes the old-setup and update cards want the corner beside the teacher's, three cards in all.
fn two_more_cards(frame: &mut crate::frame::Frame, cx: &mut gpui_kit::Context<crate::frame::Frame>) {
	frame.set_old_setup_fixture(true, true, "~/godspeed", cx);
	frame.set_update_snapshot_fixture(Some(UpdateSnapshot { status: UpdateStatus::Downloading, version: Some("0.7.0".to_owned()), percent: Some(42), revision: 1 }), cx);
}

/// A corner card drawn in `window`: its name, where it is drawn, and whether it is leaving the corner.
struct Drawn {
	name: String,
	bounds: Bounds<Pixels>,
	leaving: bool,
}

/// The corner cards drawn in `window`: the one that shows, and any leaving the corner.
fn corner_cards(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<Drawn> {
	cx.update_window(window, |_, window, _| {
		window
			.elements()
			.iter()
			.filter_map(|element| {
				let [.., ElementId::Name(holder), ElementId::Name(card)] = element.path() else { return None };
				let leaving = match holder.as_ref() {
					"reg:corner-card" => false,
					"reg:corner-card-leaving" => true,
					_ => return None,
				};
				card.starts_with("reg:").then(|| Drawn { name: card.to_string(), bounds: element.bounds(), leaving })
			})
			.collect()
	})
	.unwrap()
}

fn names(cards: &[Drawn]) -> Vec<&str> {
	cards.iter().map(|card| card.name.as_str()).collect()
}

/// The corner card rests whole only where it would lie over nothing of the space page, and as its
/// title elsewhere, decided from the page's own boxes (its large words, its panel and an open file)
/// by `room_beside` and `form_at_rest`. Where it rests whole, no key and no words of the page lie
/// under it, the boxes the page told the corner are the ones drawn, and the same rule on the drawn
/// boxes finds room. Where it rests as its title, no key of the Ask box lies under the title row on a
/// page that fits its window, and every key of the page scrolls wholly clear of it. It never covers the top bar or a pop-up. Each
/// window is asked with the teacher's card alone and with three wanting the corner, with and without
/// a file open. Windows the owner names must rest as they do, so a change of layout cannot quietly
/// make every window one form.
#[test]
fn the_corner_card_rests_whole_only_clear_of_the_page_and_as_its_title_elsewhere() {
	use crate::derive::corner_card::room_beside;
	use crate::derive::space_page::Rect;
	use crate::kit::space_page::PAGE;

	const WINDOWS: [(f32, f32); 9] = [(720., 600.), (720., 900.), (760., 560.), (900., 600.), (1020., 800.), (1440., 900.), (1720., 1000.), (2200., 1200.), (2560., 1440.)];
	// Without a file: the page leaves the card room at 1440 by 900 (the panel ends about 450 down, the
	// card starts about 605) and in the very wide windows; it does not in the shortest one.
	const WHOLE: [(f32, f32); 3] = [(1440., 900.), (2200., 1200.), (2560., 1440.)];
	const TITLE: [(f32, f32); 1] = [(720., 600.)];
	let boxes = [format!("reg:{PAGE}:words"), format!("reg:{PAGE}:panel"), format!("reg:{PAGE}:file-pane")];
	let rect = |b: Bounds<Pixels>| Rect { x: f32::from(b.left()), y: f32::from(b.top()), w: f32::from(b.size.width), h: f32::from(b.size.height) };
	let mut breaches = Vec::new();
	for (w, h) in WINDOWS {
		for three in [false, true] {
			for file in [false, true] {
				let (mut cx, window, frame) = super::open_whole_in(size(px(w), px(h)), |_| progress_full(clock::now_ms()), space(FULL));
				if three {
					cx.update(|cx| frame.update(cx, two_more_cards));
				}
				if file {
					let id = cx.update(|cx| frame.read(cx).feed().read(cx).data().progress.get(FULL).and_then(|read| read.ready()).and_then(|p| p.space_files.first().map(|f| f.id.clone())));
					cx.update(|cx| frame.update(cx, |f, cx| f.open_right_file(FULL.into(), id.expect("the full space has files"), 1, false, cx)));
				}
				settle(&mut cx, window);
				let shot = format!("sp-cards-{}-{}{w}x{h}", if three { 3 } else { 1 }, if file { "file-" } else { "" });
				headless::save_picture(&mut cx, window, &shot);
				let cards = corner_cards(&mut cx, window);
				let found = cx.update_window(window, |_, window, _| super::rules::Found::all(&window.elements())).unwrap();
				let whole = match names(&cards)[..] {
					["reg:gap-notice"] => true,
					["reg:corner-title"] => false,
					ref other => panic!("{shot}: the teacher's card does not rest alone, whole or as its title: {other:?}"),
				};
				if !file && WHOLE.contains(&(w, h)) && !whole {
					breaches.push(format!("{shot}: the card rests as its title where the page leaves it room"));
				}
				if !file && TITLE.contains(&(w, h)) && whole {
					breaches.push(format!("{shot}: the card rests whole where the page leaves it no room"));
				}
				let covered = super::rules::card_clear_of_the_bar_and_pop_ups(&found);
				assert!(covered.is_empty(), "{shot}: {}", covered.join("\n"));
				if whole {
					breaches.extend(super::rules::card_clear_of(&found, &["ctl:", "txt:", "cut:"]).into_iter().map(|breach| format!("{shot}, resting whole: {breach}")));
					let drawn: Vec<Rect> = found.iter().filter(|part| part.visible && boxes.iter().any(|name| name == super::rules::region_base(&part.name))).map(|part| rect(part.bounds)).collect();
					let told = cx.update(|cx| crate::kit::corner_room::told(cx)).and_then(|told| told.in_window()).unwrap_or_default();
					let near = |a: &Rect, b: &Rect| [(a.x, b.x), (a.y, b.y), (a.w, b.w), (a.h, b.h)].iter().all(|(p, q)| (p - q).abs() <= 1.);
					if told.is_empty() || !told.iter().all(|told| drawn.iter().any(|drawn| near(told, drawn))) {
						breaches.push(format!("{shot}: the page told the corner {told:?}, not its drawn boxes {drawn:?}"));
					}
					let room = room_beside(rect(cards[0].bounds), &drawn);
					if room < 0. {
						breaches.push(format!("{shot}: resting whole {room:.1} into the drawn page, where the corner's rule would rest it as its title"));
					}
				} else {
					let title = cards[0].bounds;
					// A page taller than its window scrolls, so its keys clear the title as it does.
					let scrolls = found.iter().any(|part| super::rules::region_base(&part.name) == boxes[1] && part.bounds.bottom() > px(h));
					breaches.extend(super::rules::keys_in(&found, "reg:study:writing").filter(|key| !scrolls && key.bounds.intersects(&title)).map(|key| format!("{shot}: the title row {title:?} lies over the Ask box's {} at {:?}", key.name, key.bounds)));
				}
				every_key_clears_the_corner(&mut cx, window);
			}
		}
	}
	assert!(breaches.is_empty(), "the corner card rests in the wrong form:\n{}", breaches.join("\n"));
}

/// One corner card at a time: with the teacher's card, an overdue deadline, a ready update and an old
/// setup all wanting the corner, answering the card that shows brings the next, then the one after,
/// in that order, and two are never up at rest. The card answered stays while it leaves, taking no
/// press, and only then does the next come in, rising into its place with the look's pop move. Under
/// reduced motion the next fades in at once over the one fading out, from the same corner and with
/// no move, and it takes a press while they dissolve: the old setup's card, answered then, leaves too.
/// The window is one where every card rests whole, so each is seen by its name.
#[test]
fn answering_the_corner_card_brings_the_next_once_it_has_left() {
	for reduced in [false, true] {
		let (mut cx, window, frame) = open_in(size(px(2560.), px(1440.)), |_| progress_full(clock::now_ms()), space(FULL));
		cx.update(|cx| cx.set_reduce_motion(reduced));
		cx.update(|cx| {
			frame.update(cx, |frame, cx| {
				frame.set_old_setup_fixture(true, true, "~/godspeed", cx);
				frame.set_update_snapshot_fixture(Some(UpdateSnapshot { status: UpdateStatus::Downloaded, version: Some("0.7.0".to_owned()), percent: None, revision: 1 }), cx);
			});
		});
		settle(&mut cx, window);
		let done = |cx: &mut HeadlessAppContext| {
			cx.update(|cx| frame.read(cx).feed().read(cx).data().deadlines.ready().is_some_and(|lists| lists.open.iter().chain(&lists.done_today).any(|deadline| deadline.id == "dl_ps4" && deadline.done_at.is_some())))
		};
		let mut at_rest = corner_cards(&mut cx, window);
		for (answer, next) in [(ctl("gap-notice", "answer"), "reg:overdue-notice"), (ctl("overdue-notice", "not-yet"), "reg:update-banner"), (ctl("update-banner", "later"), "reg:old-setup-notice")] {
			let what = format!("reduced motion {reduced}, {answer:?}");
			let [answered] = <[_; 1]>::try_from(names(&at_rest).into_iter().map(str::to_owned).collect::<Vec<_>>()).unwrap_or_else(|cards| panic!("{what}: not one corner card at rest: {cards:?}"));
			let pressed_in_the_dissolve = reduced && next == "reg:old-setup-notice";
			click_in_sight(&mut cx, window, answer);
			let mut seen = Vec::new();
			for _ in 0..12 {
				next_frame(&mut cx, window);
				seen.push(corner_cards(&mut cx, window));
				if seen.len() == 1 && !reduced && next == "reg:update-banner" {
					click_in_sight(&mut cx, window, ctl("overdue-notice", "done"));
					assert!(!done(&mut cx), "{what}: the overdue card took a press while it left");
				}
				if seen.len() == 1 && pressed_in_the_dissolve {
					click_in_sight(&mut cx, window, ctl("old-setup", "dismiss"));
				}
			}
			settle(&mut cx, window);
			at_rest = corner_cards(&mut cx, window);
			let rest: &[&str] = if pressed_in_the_dissolve { &[] } else { &[next] };
			assert_eq!(names(&at_rest), rest, "{what}: the next card does not take its place, or was not answered while it faded in");
			if reduced {
				let [one, two] = &seen[0][..] else { panic!("{what}: the next card did not fade in over the answered one: {:?}", names(&seen[0])) };
				let (leaving, coming) = if one.leaving { (one, two) } else { (two, one) };
				assert!(leaving.name == answered && leaving.leaving && coming.name == next && !coming.leaving, "{what}: the answered card is not the one fading out under the next: {:?}", names(&seen[0]));
				assert!(
					leaving.bounds.right() == coming.bounds.right() && leaving.bounds.bottom() == coming.bounds.bottom(),
					"{what}: the two cards are not drawn still from the same corner: {:?} and {:?}",
					leaving.bounds,
					coming.bounds
				);
				assert!(seen.iter().all(|cards| cards.len() <= 2) && seen[4..].iter().all(|cards| cards.iter().all(|card| !card.leaving)), "{what}: the answered card did not fade out in 120 ms");
			} else {
				assert!(seen.iter().all(|cards| cards.len() <= 1), "{what}: two corner cards at once");
				let came = seen.iter().position(|cards| cards.iter().any(|card| card.name == next)).unwrap_or_else(|| panic!("{what}: the next card did not come in while the frames ran"));
				assert!(came > 0 && seen[..came].iter().flatten().all(|card| card.name == answered), "{what}: the answered card did not stay while it left");
				let rise = f32::from(seen[came][0].bounds.top() - at_rest[0].bounds.top());
				assert!(rise > 1., "{what}: the next card did not rise into its place, it came {rise} below it");
			}
		}
	}
}

/// The word at a Made row's end stands level with its name's first line.
#[test]
fn a_made_rows_word_is_level_with_its_name() {
	// Only an Obsidian vault's notes carry a word at their end.
	let vault = |now| {
		let mut data = progress_full(now);
		if let Some(Read::Ready(progress)) = data.progress.get_mut(FULL) {
			progress.notes_is_obsidian = true;
		}
		data
	};
	let (mut cx, window, _) = open_in(size(px(1440.), px(HEIGHT)), |_| vault(clock::now_ms()), space(FULL));
	settle(&mut cx, window);
	show_sidebar(&mut cx, window);
	let pairs: Vec<(Bounds<Pixels>, Bounds<Pixels>)> = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.into_iter()
				.filter_map(|el| match el.path().last() {
					Some(ElementId::Name(name)) => name.strip_prefix("txt:sidebar:made-meta-").map(|id| (id.to_owned(), el.bounds())),
					_ => None,
				})
				.filter_map(|(id, meta)| window.try_find(ElementId::Name(format!("cut:sidebar:made-{id}").into())).map(|name| (name.bounds(), meta)))
				.collect()
		})
		.unwrap();
	assert!(!pairs.is_empty(), "the sidebar shows no Made rows");
	let line = cx.update(|cx| f32::from(cx.look().tokens.type_.ui.line));
	for (name, meta) in pairs {
		let (name_mid, meta_mid) = (f32::from(name.top()) + line / 2., f32::from(meta.center().y));
		assert!((name_mid - meta_mid).abs() <= 0.5, "a Made row's word sits {:.1} points off its name: {name:?} and {meta:?}", meta_mid - name_mid);
	}
}
