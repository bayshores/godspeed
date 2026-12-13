//! The corner card resting as its title: VoiceOver reads the title of a card that opens, the pointer
//! over it opens nothing, a press grows the whole card from it in place and a press outside or Esc
//! shrinks it back, under reduced motion the two dissolve into each other in the corner, an open card
//! stays open through a resize, a resize changes the form once each way and by travel, and every page
//! but the space page rests the card as its title.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, point, px, size};
use gs_base::clock;

use super::progress_views::{FULL, progress_full};
use super::reach::open_the_corner_card;
use super::space_page_motion::next_frame;
use super::{open_in, resize, settle, views};
use crate::headless;
use crate::kit::{corner_room, ctl, reg};
use crate::pages::{Place, SpacePage};
use crate::updater::{UpdateSnapshot, UpdateStatus};

fn space() -> Place {
	Place::Space { id: FULL.into(), page: SpacePage::Progress }
}

/// What stands in the corner at this frame: where the card's holder is drawn, whether it rests as its
/// title, whether the whole card is drawn, and whether a title is drawn.
#[derive(Clone, Copy, Debug)]
struct Seen {
	holder: Bounds<Pixels>,
	title_row: bool,
	whole: bool,
	words: bool,
}

fn seen(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Seen {
	cx.update_window(window, |_, window, _| {
		let has = |name: &str| window.try_find(ElementId::Name(name.to_owned().into())).is_some();
		Seen {
			holder: window.find(reg("corner-card")).bounds(),
			title_row: has("reg:corner-title"),
			whole: has("reg:gap-notice"),
			words: has("txt:corner-title:title") || has("cut:corner-title:title") || has("txt:gap-notice:title"),
		}
	})
	.unwrap()
}

/// Frames drawn one after another for `frames` frames.
fn film(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frames: usize) -> Vec<Seen> {
	(0..frames)
		.map(|_| {
			next_frame(cx, window);
			seen(cx, window)
		})
		.collect()
}

fn press_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle, position: Point<Pixels>) {
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position, click_count: 1, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position, click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();
}

/// The holder stands in the window's bottom right corner on every frame, and its height goes the one
/// way from `from` to `to` through at least two heights between: it travels, never jumps.
fn assert_travels(film: &[Seen], (w, h): (f32, f32), from: f32, to: f32, when: &str) {
	for frame in film {
		let (right, bottom) = (w - f32::from(frame.holder.right()), h - f32::from(frame.holder.bottom()));
		assert!((right - 16.).abs() <= 0.5 && (bottom - 16.).abs() <= 0.5, "{when}: the card left the corner, {right:.1} in from the right and {bottom:.1} up: {film:?}");
	}
	let heights: Vec<f32> = film.iter().map(|frame| f32::from(frame.holder.size.height)).collect();
	let one_way = heights.windows(2).all(|pair| if to > from { pair[1] >= pair[0] - 0.5 } else { pair[1] <= pair[0] + 0.5 });
	let between = heights.iter().filter(|height| (*height - from).abs() > 1. && (*height - to).abs() > 1.).count();
	assert!(one_way && between >= 2, "{when}: the card's height did not travel from {from:.1} to {to:.1}: {heights:?}");
	assert!((heights[heights.len() - 1] - to).abs() <= 0.5, "{when}: the card did not come to rest at {to:.1}: {heights:?}");
	assert!(film.iter().all(|frame| frame.words), "{when}: a frame drew no title: {film:?}");
}

/// On the space page in the owner's short window the teacher's card rests as its title. VoiceOver
/// reads the row as the card's title, collapsed: a card that opens. The pointer over it opens
/// nothing. A press grows the whole card from it in the corner, and its words and keys come in only
/// once the glass has grown; the page keeps only the title's room under it. A press outside shrinks
/// it back once its words and keys are out, and so does Esc.
#[test]
fn the_title_row_opens_the_whole_card_in_place_and_a_press_outside_or_esc_closes_it() {
	let (w, h) = (900., 600.);
	let (mut cx, window, _) = open_in(size(px(w), px(h)), |_| progress_full(clock::now_ms()), space());
	settle(&mut cx, window);
	headless::save_picture(&mut cx, window, "corner-title-900x600");
	let rest = seen(&mut cx, window);
	assert!(rest.title_row && !rest.whole, "the teacher's card does not rest as its title at {w}x{h}: {rest:?}");
	let (label, expanded) = cx
		.update_window(window, |_, window, _| {
			let key = window.find(ctl("corner-title", "open"));
			(key.label().map(str::to_owned), key.expanded())
		})
		.unwrap();
	assert_eq!((label.as_deref(), expanded), (Some("Homework in probability this week?"), Some(false)), "VoiceOver does not read the title row as its title, collapsed");

	let center = rest.holder.center();
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: center, ..Default::default() }), cx)).unwrap();
	settle(&mut cx, window);
	assert!(seen(&mut cx, window).title_row, "the pointer over the title row opened the card");

	press_at(&mut cx, window, center);
	let opening = film(&mut cx, window, 16);
	let whole_h = f32::from(opening[opening.len() - 1].holder.size.height);
	assert_travels(&opening, (w, h), f32::from(rest.holder.size.height), whole_h, "opening");
	let grown = opening.iter().position(|frame| (f32::from(frame.holder.size.height) - whole_h).abs() <= 0.5).unwrap_or(opening.len());
	assert!(opening[..grown].iter().all(|frame| !frame.whole), "the whole card's words and keys came in before its glass had grown: {opening:?}");
	settle(&mut cx, window);
	headless::save_picture(&mut cx, window, "corner-title-opened-900x600");
	let open = seen(&mut cx, window);
	assert!(open.whole && !open.title_row, "the card did not open whole: {open:?}");
	let kept = cx.update(|cx| f32::from(corner_room::height(cx)));
	assert!((kept - f32::from(rest.holder.size.height) - 16.).abs() <= 0.5, "the page keeps {kept:.1} under the open card, not the title's room");

	press_at(&mut cx, window, point(px(24.), px(h / 2.)));
	let closing = film(&mut cx, window, 16);
	let shrinks = closing.iter().position(|frame| f32::from(frame.holder.size.height) < whole_h - 0.5).unwrap_or(closing.len());
	assert!(shrinks > 0, "the glass shrank before the whole card's words and keys went out: {closing:?}");
	assert_travels(&closing[shrinks - 1..], (w, h), whole_h, f32::from(rest.holder.size.height), "closing on a press outside");
	settle(&mut cx, window);
	assert!(seen(&mut cx, window).title_row, "a press outside did not close the card back to its title");

	open_the_corner_card(&mut cx, window);
	assert!(seen(&mut cx, window).whole, "the title row did not open the card again");
	let close_at = cx.update_window(window, |_, window, _| window.find(ctl("corner-card", "close")).bounds().center()).unwrap();
	press_at(&mut cx, window, close_at);
	settle(&mut cx, window);
	assert!(seen(&mut cx, window).title_row, "the × close key did not close the card back to its title");

	open_the_corner_card(&mut cx, window);
	assert!(seen(&mut cx, window).whole, "the title row did not open the card after ×");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert!(seen(&mut cx, window).title_row, "Esc did not close the card back to its title");
}

/// Under reduced motion the glass does not grow: the title row and the whole card dissolve into each
/// other in the corner, in about 100 ms, both ways.
#[test]
fn under_reduced_motion_the_title_and_the_whole_card_dissolve_in_place() {
	let (mut cx, window, _) = open_in(size(px(900.), px(600.)), |_| progress_full(clock::now_ms()), space());
	cx.update(|cx| cx.set_reduce_motion(true));
	settle(&mut cx, window);
	let rest = seen(&mut cx, window);
	press_at(&mut cx, window, rest.holder.center());
	let opening = film(&mut cx, window, 6);
	let whole_h = f32::from(opening[opening.len() - 1].holder.size.height);
	assert!(opening.iter().all(|frame| (f32::from(frame.holder.size.height) - whole_h).abs() <= 0.5), "the glass grew under reduced motion: {opening:?}");
	assert!(opening[0].whole && opening[0].words, "the whole card did not fade in over the title: {opening:?}");
	assert!(opening[4..].iter().all(|frame| frame.whole), "the dissolve took longer than 100 ms: {opening:?}");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	let closing = film(&mut cx, window, 8);
	assert!(closing.iter().all(|frame| frame.words), "a frame of the dissolve back drew no title: {closing:?}");
	assert!(closing[closing.len() - 1].title_row, "the card did not dissolve back to its title: {closing:?}");
}

/// An open card stays open as the window is resized, until it is closed.
#[test]
fn an_open_card_stays_open_through_a_resize() {
	let (mut cx, window, _) = open_in(size(px(900.), px(600.)), |_| progress_full(clock::now_ms()), space());
	settle(&mut cx, window);
	open_the_corner_card(&mut cx, window);
	for (w, h) in [(760., 560.), (720., 900.), (1020., 800.)] {
		resize(&mut cx, window, size(px(w), px(h)));
		settle(&mut cx, window);
		let now = seen(&mut cx, window);
		assert!(now.whole && !now.title_row, "the open card closed when the window became {w}x{h}: {now:?}");
	}
}

/// Resized from very wide to the shortest window and back, the space page's card changes form once
/// each way, and by travel: its glass shrinks to the title or grows to the whole card over frames.
#[test]
fn a_resize_changes_the_cards_form_once_each_way_and_by_travel() {
	const SWEEP: [(f32, f32); 11] = [(2560., 1440.), (2200., 1200.), (2000., 1100.), (1720., 1000.), (1440., 900.), (1280., 800.), (1100., 760.), (1020., 700.), (900., 650.), (800., 620.), (720., 600.)];
	let (mut cx, window, _) = open_in(size(px(SWEEP[0].0), px(SWEEP[0].1)), |_| progress_full(clock::now_ms()), space());
	settle(&mut cx, window);
	for (way, sizes) in [("down", SWEEP.to_vec()), ("up", SWEEP.iter().rev().copied().collect())] {
		let mut forms = Vec::new();
		for (w, h) in sizes {
			let was = seen(&mut cx, window);
			resize(&mut cx, window, size(px(w), px(h)));
			let path = film(&mut cx, window, 16);
			let now = path[path.len() - 1];
			if now.title_row != was.title_row {
				let (from, to) = (f32::from(path[0].holder.size.height), f32::from(now.holder.size.height));
				let start = path.iter().position(|frame| frame.title_row == was.title_row && (f32::from(frame.holder.size.height) - from).abs() > 0.5).map_or(0, |at| at.saturating_sub(1));
				assert_travels(&path[start..], (w, h), from, to, &format!("{way} to {w}x{h}"));
			}
			settle(&mut cx, window);
			forms.push((w, seen(&mut cx, window).title_row));
		}
		let flips = forms.windows(2).filter(|pair| pair[0].1 != pair[1].1).count();
		assert_eq!(flips, 1, "resized {way}, the card did not change form exactly once (title row at each width): {forms:?}");
	}
}

/// Every page but the space page tells the corner nothing of where its parts lie, so the card rests
/// as its title there, even in the widest window.
#[test]
fn every_other_page_rests_the_card_as_its_title() {
	let (mut cx, window, frame) = open_in(
		size(px(2560.), px(1440.)),
		|_| {
			let mut data = views::with_data(clock::now_ms());
			views::nothing_overdue(&mut data);
			data
		},
		Place::Settings,
	);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_update_snapshot_fixture(Some(UpdateSnapshot { status: UpdateStatus::Downloaded, version: Some("0.7.0".to_owned()), percent: None, revision: 1 }), cx)));
	settle(&mut cx, window);
	let now = cx.update_window(window, |_, window, _| (window.try_find(reg("corner-title")).is_some(), window.try_find(reg("update-banner")).is_some())).unwrap();
	assert_eq!(now, (true, false), "the update card does not rest as its title on Settings");
	open_the_corner_card(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("update-banner", "restart")).is_some()).unwrap(), "the update card's title did not open it");
}
