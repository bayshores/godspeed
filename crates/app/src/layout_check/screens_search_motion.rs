//! Search's results as a query is typed: the sheet's edge glides, rows and "No chats match." swap
//! by fading over each other so no frame holds no words, and a row answers a press as a key does.

use std::time::Instant;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, Pixels, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point, px, size};
use gs_base::clock;

use super::{frames_asked_at_rest, open_in, sample_pixel, settle, step_frame, views};
use crate::headless;
use crate::derive::search::LessonSummary;
use crate::frame::Frame;
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;

fn probability() -> Place {
	Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }
}

/// `views::with_data` and `count` more chats in Probability, "Practice set 0" and on.
fn chats(count: usize) -> impl FnOnce(Instant) -> Snapshot {
	move |_| {
		let mut snap = views::with_data(clock::now_ms());
		if let Read::Ready(lessons) = &mut snap.lessons {
			for at in 0..count {
				lessons.push(LessonSummary { id: format!("chat_many_{at}").into(), title: format!("Practice set {at}").into(), space_id: Some("spc_prob".into()), updated_at: "2026-12-01T12:00:00Z".into(), folder: None });
			}
		}
		snap
	}
}

/// Thirty of them, more than a window shows.
fn many(since: Instant) -> Snapshot {
	chats(30)(since)
}

/// Search open in a tall window over `many`.
fn opened() -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	opened_over(many)
}

fn opened_over(data: impl FnOnce(Instant) -> Snapshot) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), data, probability());
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("nav", "search"), cx)).unwrap();
	settle(&mut cx, window);
	(cx, window, frame)
}

fn type_in(cx: &mut HeadlessAppContext, window: AnyWindowHandle, text: &str) {
	cx.update_window(window, |_, window, cx| window.input(text, cx)).unwrap();
}

fn sheet_h(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> f32 {
	cx.update_window(window, |_, window, _| window.try_find(reg("sheet:search")).map_or(0., |sheet| f32::from(sheet.bounds().size.height))).unwrap()
}

/// The words of the results drawn now: the chats' titles and the line that says there is none,
/// split into the ones coming in or at rest and the ones on their way out.
fn words_drawn(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> (usize, usize) {
	cx.update_window(window, |_, window, _| {
		let names = window.elements().into_iter().filter_map(|el| match el.path().last() {
			Some(ElementId::Name(name)) if (name.starts_with("cut:search") && name.contains(":lesson-")) || (name.starts_with("txt:search") && name.ends_with(":empty")) => Some(name.to_string()),
			_ => None,
		});
		names.fold((0, 0), |(now, leaving), name| if name.contains("-leaving-") { (now, leaving + 1) } else { (now + 1, leaving) })
	})
	.unwrap()
}

/// Types `text` one letter at a time, 60 frames at 120 a second after each, and gives every frame's
/// sheet height.
fn typed_heights(cx: &mut HeadlessAppContext, window: AnyWindowHandle, text: &str) -> Vec<Vec<f32>> {
	text.chars()
		.enumerate()
		.map(|(at, letter)| {
			type_in(cx, window, &letter.to_string());
			(0..60)
				.map(|frame| {
					step_frame(cx, window);
					if frame % 6 == 0 {
						headless::save_picture(cx, window, &format!("search-type-{at:02}-{frame:02}"));
					}
					sheet_h(cx, window)
				})
				.collect()
		})
		.collect()
}

#[test]
fn the_sheets_edge_glides_as_the_results_change_and_never_jumps() {
	// Ten chats fit the window, so the edge is never held at its tallest.
	let (mut cx, window, _) = opened_over(chats(10));
	let before = sheet_h(&mut cx, window);
	// From every chat down to a few: the edge has far to go.
	let steps = typed_heights(&mut cx, window, "practice set 9");
	let mut at = before;
	for (letter, heights) in steps.iter().enumerate() {
		let end = *heights.last().unwrap();
		let far = (end - at).abs();
		let biggest = heights.iter().fold((at, 0.0_f32), |(was, most), height| (*height, most.max((height - was).abs()))).1;
		if far > 40. {
			assert!(biggest <= far * 0.35, "after letter {letter} the sheet moved {biggest} points in one frame of {far}: {heights:?}");
			assert!(heights.iter().filter(|height| (**height - at).abs() > 1. && (**height - end).abs() > 1.).count() >= 3, "after letter {letter} the sheet's edge did not glide between {at} and {end}: {heights:?}");
		}
		at = end;
	}
	assert!(at < before - 200., "the sheet kept its height ({before} then {at}) though the list shortened");
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Search asked for frames at rest after the typing");
}

#[test]
fn rows_and_the_words_for_none_fade_over_each_other_and_no_frame_has_no_words() {
	let (mut cx, window, _) = opened();
	type_in(&mut cx, window, "practice set 2");
	settle(&mut cx, window);
	// Rows to fewer rows, rows to none, and none back to rows.
	for (at, (change, what)) in [(Change::Type("9"), "rows to a row"), (Change::Type("zz"), "a row to none"), (Change::Back(3), "none to a row")].into_iter().enumerate() {
		match change {
			Change::Type(text) => type_in(&mut cx, window, text),
			Change::Back(times) => (0..times).for_each(|_| cx.update_window(window, |_, window, cx| window.press("backspace", cx)).unwrap()),
		}
		let mut crossed = false;
		for frame in 0..30 {
			step_frame(&mut cx, window);
			if frame % 2 == 0 && frame <= 20 {
				headless::save_picture(&mut cx, window, &format!("search-fade-{at}-{frame:02}"));
			}
			let (now, leaving) = words_drawn(&mut cx, window);
			assert!(now + leaving > 0, "{what}: frame {frame} draws no words");
			crossed |= now > 0 && leaving > 0;
		}
		assert!(crossed, "{what}: the old words never showed with the new ones");
		settle(&mut cx, window);
		assert_eq!(words_drawn(&mut cx, window).1, 0, "{what}: words that left are still drawn after the change");
	}
}

enum Change {
	Type(&'static str),
	Back(usize),
}

/// The pixel at (`x`, `y`) of the window now, as the sum of its three color channels.
fn light(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str, at: (f32, f32)) -> u32 {
	let picture = headless::picture(cx, window, name);
	sample_pixel(&picture, px(at.0), px(at.1)).0.iter().take(3).map(|channel| u32::from(*channel)).sum()
}

fn send(cx: &mut HeadlessAppContext, window: AnyWindowHandle, input: PlatformInput) {
	cx.update_window(window, |_, window, cx| window.dispatch_event(input, cx)).unwrap();
	for _ in 0..12 {
		step_frame(cx, window);
	}
}

#[test]
fn a_row_answers_a_press_with_a_whiter_tone_and_a_squeeze_that_lets_go() {
	let (mut cx, window, _) = opened();
	type_in(&mut cx, window, "practice set 1");
	settle(&mut cx, window);
	let row = cx.update_window(window, |_, window, _| window.find(ctl("search", "lesson-chat_many_1")).bounds()).unwrap();
	let at = row.center();
	// An empty place in the row's middle, and its first half point, which a press squeezes off.
	let (middle, edge) = ((f32::from(at.x), f32::from(at.y)), (f32::from(row.left()) + 0.5, f32::from(at.y)));
	send(&mut cx, window, PlatformInput::MouseMove(MouseMoveEvent { position: at, ..Default::default() }));
	let under_pointer = (light(&mut cx, window, "search-row-over", middle), light(&mut cx, window, "search-row-over-edge", edge));
	send(&mut cx, window, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() }));
	let held = (light(&mut cx, window, "search-row-held", middle), light(&mut cx, window, "search-row-held-edge", edge));
	assert!(held.0 > under_pointer.0 + 6, "a held row is no whiter in its middle than under the pointer: {under_pointer:?} then {held:?}");
	assert!(held.1 + 3 < under_pointer.1, "a held row's first column kept the menu's fill ({under_pointer:?} then {held:?}), so the fill did not squeeze with the row");
	// Let go outside the row: the row comes back and nothing opens.
	send(&mut cx, window, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: point(px(40.), px(500.)), click_count: 1, ..Default::default() }));
	let freed = light(&mut cx, window, "search-row-freed", middle);
	assert!(freed.abs_diff(under_pointer.0) <= 3, "the row did not let go: {under_pointer:?} then {freed}");
}

/// The sum of the three color channels of the window's pixels over `area`, one in three each way.
fn ink(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str, area: Bounds<Pixels>) -> f32 {
	let picture = headless::picture(cx, window, name);
	let (mut sum, mut y) = (0_u64, f32::from(area.top()));
	while y < f32::from(area.bottom()) {
		let mut x = f32::from(area.left());
		while x < f32::from(area.right()) {
			sum += sample_pixel(&picture, px(x), px(y)).0.iter().take(3).map(|channel| u64::from(*channel)).sum::<u64>();
			x += 3.;
		}
		y += 3.;
	}
	sum as f32
}

fn bounds_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> Bounds<Pixels> {
	cx.update_window(window, |_, window, _| window.find(id).bounds()).unwrap()
}

/// A row that leaves keeps its room and fades where it stood: typing a letter that drops the chats
/// below the first leaves a deep row's words on screen, fading, for the swap's length, never cut
/// away on the first frame.
#[test]
fn a_row_that_leaves_fades_in_its_place_and_is_not_cut_away() {
	let (mut cx, window, _) = opened();
	type_in(&mut cx, window, "practice set 2");
	settle(&mut cx, window);
	let title = bounds_of(&mut cx, window, ElementId::Name("cut:search:lesson-chat_many_21".into()));
	let row = bounds_of(&mut cx, window, ctl("search", "lesson-chat_many_21"));
	// The glass beside the words, as wide and as tall: what the region shows with no words on it.
	let glass = Bounds { origin: point(row.left() + row.size.width * 0.5, title.top()), size: title.size };
	let bare = ink(&mut cx, window, "search-leave-bare", glass);
	let before = ink(&mut cx, window, "search-leave-before", title);
	type_in(&mut cx, window, "9");
	let seen: Vec<f32> = (0..11)
		.map(|frame| {
			step_frame(&mut cx, window);
			ink(&mut cx, window, &format!("search-leave-{frame:02}"), title)
		})
		.collect();
	// How much of the words has gone, from none (0) to all (1).
	let words = before - bare;
	assert!(words > 300., "the row's words leave no ink to follow: {before} against {bare}");
	let gone: Vec<f32> = seen.iter().map(|ink| (before - ink) / words).collect();
	assert!(gone[0] <= 0.25, "the row's words were cut away on the first frame: {gone:?}");
	assert!(gone[10] >= 0.3, "the row's words had not faded by frame ten: {gone:?}");
	for pair in gone.windows(2) {
		assert!(pair[1] >= pair[0] - 0.03, "the row's words came back while leaving: {gone:?}");
		assert!(pair[1] - pair[0] <= 0.3, "the row's words dropped in one frame: {gone:?}");
	}
}

/// The menu's fill behind the lit first row stays through a swap of the rows below: it never drops
/// by more than a fifth of its look in a frame.
#[test]
fn the_lit_rows_fill_holds_through_a_swap() {
	let (mut cx, window, _) = opened();
	type_in(&mut cx, window, "practice set 2");
	settle(&mut cx, window);
	let (lit, unlit) = (bounds_of(&mut cx, window, ctl("search", "lesson-chat_many_2")), bounds_of(&mut cx, window, ctl("search", "lesson-chat_many_24")));
	let at = |row: Bounds<Pixels>| Bounds { origin: point(row.left() + row.size.width * 0.55, row.center().y), size: size(px(30.), px(3.)) };
	let (on, off) = (ink(&mut cx, window, "search-fill-lit", at(lit)), ink(&mut cx, window, "search-fill-unlit", at(unlit)));
	let fill = on - off;
	assert!(fill > 200., "the lit row shows no fill to follow: {on} against {off}");
	type_in(&mut cx, window, "9");
	let mut was = on;
	for frame in 0..24 {
		step_frame(&mut cx, window);
		let now = ink(&mut cx, window, &format!("search-fill-{frame:02}"), at(lit));
		assert!(was - now <= 0.2 * fill, "frame {frame}: the lit row's fill dropped from {was} to {now} of {fill}");
		was = now;
	}
}

/// A press on the row that comes in lands from the swap's first frame; the rows that leave take no press.
#[test]
fn a_press_in_the_middle_of_a_swap_opens_the_chat_it_lands_on() {
	let (mut cx, window, frame) = opened();
	type_in(&mut cx, window, "practice set 2");
	settle(&mut cx, window);
	type_in(&mut cx, window, "9");
	step_frame(&mut cx, window);
	step_frame(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("search", "lesson-chat_many_29"), cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson("chat_many_29".into()), "a press two frames into a swap did not open the chat");
}

/// A list scrolled to its end that changes leaves the rows where the learner saw them, then fades
/// them, rather than jumping to the old list's top.
#[test]
fn rows_that_leave_stay_at_the_scroll_the_learner_saw() {
	let (mut cx, window, _) = opened();
	cx.update_window(window, |_, window, cx| window.press("up", cx)).unwrap();
	settle(&mut cx, window);
	let (last, seen) = cx
		.update_window(window, |_, window, _| {
			window.elements().into_iter().filter_map(|el| match el.path().last() {
				Some(ElementId::Name(name)) if name.starts_with("cut:search:lesson-") => Some((name.to_string(), el.bounds())),
				_ => None,
			}).max_by(|a, b| a.1.bottom().partial_cmp(&b.1.bottom()).unwrap())
		})
		.unwrap()
		.expect("no rows drawn");
	let id = last.trim_start_matches("cut:search:");
	type_in(&mut cx, window, "set");
	step_frame(&mut cx, window);
	let now = cx
		.update_window(window, |_, window, _| window.elements().into_iter().find(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.contains("-leaving-") && name.ends_with(id))).map(|el| el.bounds()))
		.unwrap()
		.unwrap_or_else(|| panic!("{id} does not leave: it is not drawn on the swap's first frame"));
	assert!((now.top() - seen.top()).abs() < px(1.), "{id} jumped from {:?} to {:?} as the rows changed", seen.top(), now.top());
}

/// Opened before the chats are read, Search never shows words about no chats once they land.
#[test]
fn the_first_chats_read_never_fade_in_over_words_about_none() {
	let (mut cx, window, frame) = opened_over(|since| {
		let mut snap = many(since);
		snap.lessons = Read::Waiting { since };
		snap
	});
	let lessons = many(Instant::now()).lessons.ready().cloned().unwrap_or_default();
	let feed = cx.update(|cx| frame.read(cx).feed().clone());
	cx.update(|cx| feed.update(cx, |feed, cx| feed.change(|data| data.lessons = Read::Ready(lessons), cx)));
	for frame in 0..30 {
		step_frame(&mut cx, window);
		let none = cx.update_window(window, |_, window, _| window.elements().iter().filter(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with("txt:search") && name.contains(":empty"))).count()).unwrap();
		assert_eq!(none, 0, "frame {frame}: words about no chats are drawn as the chats land");
	}
}

/// When the list grows, the room opens and the sheet's edge reaches the new rows before their
/// words come in: no row shows clear letters while the edge cuts it by more than a sliver, so no
/// half word shows.
/// The most a strip of letters may stand out from bare glass, a sum of the three colors a sample, before it reads as letters.
const CLEAR: f32 = 20.;

#[test]
fn a_list_that_grows_shows_no_letters_cut_by_the_sheets_edge() {
	let (mut cx, window, _) = opened();
	type_in(&mut cx, window, "practice set 29");
	settle(&mut cx, window);
	let (mut breaches, mut cut_seen) = (Vec::new(), 0);
	// One row grows to eleven: the edge has far to go.
	cx.update_window(window, |_, window, cx| window.press("backspace", cx)).unwrap();
	for frame in 0..60 {
		step_frame(&mut cx, window);
		if frame % 4 == 0 {
			headless::save_picture(&mut cx, window, &format!("search-grow-{frame:02}"));
		}
		let edge = cx.update_window(window, |_, window, _| window.find(reg("sheet:search")).bounds().bottom()).unwrap();
		let titles: Vec<Bounds<Pixels>> = cx
			.update_window(window, |_, window, _| {
				window.elements().into_iter().filter_map(|el| match el.path().last() {
					Some(ElementId::Name(name)) if name.starts_with("cut:search:lesson-") && !name.contains("-leaving-") => Some(el.bounds()),
					_ => None,
				}).collect()
			})
			.unwrap();
		for title in titles.into_iter().filter(|title| title.bottom() - edge > px(4.) && title.top() < edge) {
			cut_seen += 1;
			// What shows of the title above the edge, and as much glass beside it with no words.
			let shown = Bounds { origin: title.origin, size: size(title.size.width, edge - title.top()) };
			let bare = Bounds { origin: point(title.left() + px(300.), title.top()), size: shown.size };
			let samples = (f32::from(shown.size.width) / 3.).ceil() * (f32::from(shown.size.height) / 3.).ceil();
			let clear = (ink(&mut cx, window, "search-grow", shown) - ink(&mut cx, window, "search-grow-bare", bare)) / samples;
			if clear > CLEAR {
				breaches.push(format!("frame {frame}: a title cut {:.1} points short by the edge shows its letters at {clear:.0}", f32::from(title.bottom() - edge)));
			}
		}
	}
	assert!(cut_seen > 0, "no row was cut by the sheet's edge as the list grew, so the check saw nothing");
	assert!(breaches.is_empty(), "letters showed cut by the sheet's edge:\n{}", breaches.join("\n"));
}
