//! Search's results as a query is typed: the sheet's edge glides, rows and "No chats match." swap
//! by fading over each other so no frame holds no words, and a row answers a press as a key does.

use std::time::Instant;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, Pixels, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point, px, size};
use gs_base::clock;

use super::{frames_asked_at_rest, open_in, sample_pixel, settle, step_asked, step_frame, views};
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

/// How many chats' titles and how many lines saying there is none the list draws now.
fn words_drawn(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> (usize, usize) {
	cx.update_window(window, |_, window, _| {
		let names = window.elements().into_iter().filter_map(|el| match el.path().last() {
			Some(ElementId::Name(name)) if name.starts_with("cut:search:lesson-") => Some(true),
			Some(ElementId::Name(name)) if name.starts_with("txt:search") && name.ends_with(":empty") => Some(false),
			_ => None,
		});
		names.fold((0, 0), |(rows, none), is_row| if is_row { (rows + 1, none) } else { (rows, none + 1) })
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

/// Rows that go stay drawn, fading, before their room shuts, and the words for none come once the
/// rows have left: from rows to a row, to none, and back.
#[test]
fn rows_that_go_stay_drawn_while_they_fade_and_are_gone_once_settled() {
	let (mut cx, window, _) = opened();
	type_in(&mut cx, window, "practice set 2");
	settle(&mut cx, window);
	let all = words_drawn(&mut cx, window).0;
	// (change, what, rows drawn once settled, lines of none drawn once settled)
	for (at, (change, what, rows, none)) in [(Change::Type("9"), "rows to a row", 1, 0), (Change::Type("zz"), "a row to none", 0, 1), (Change::Back(3), "none to rows", all, 0)].into_iter().enumerate() {
		let before = words_drawn(&mut cx, window);
		match change {
			Change::Type(text) => type_in(&mut cx, window, text),
			Change::Back(times) => (0..times).for_each(|_| cx.update_window(window, |_, window, cx| window.press("backspace", cx)).unwrap()),
		}
		step_frame(&mut cx, window);
		let first = words_drawn(&mut cx, window);
		if at < 2 {
			assert!(first.0 >= before.0.min(2), "{what}: the rows that go were cut away on the first frame: {before:?} then {first:?}");
		}
		for frame in 0..40 {
			step_frame(&mut cx, window);
			if frame % 4 == 0 {
				headless::save_picture(&mut cx, window, &format!("search-fade-{at}-{frame:02}"));
			}
		}
		settle(&mut cx, window);
		assert_eq!(words_drawn(&mut cx, window), (rows, none), "{what}: what is drawn once settled");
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
/// below the first leaves a deep row's words on screen, fading in the same place, never cut away on
/// the first frame.
#[test]
fn a_row_that_leaves_fades_in_its_place_and_is_not_cut_away() {
	let (mut cx, window, _) = opened();
	type_in(&mut cx, window, "practice set 2");
	settle(&mut cx, window);
	let title = bounds_of(&mut cx, window, ElementId::Name("cut:search:lesson-chat_many_29".into()));
	let row = bounds_of(&mut cx, window, ctl("search", "lesson-chat_many_29"));
	// The glass beside the words, as wide and as tall: what the region shows with no words on it.
	let glass = Bounds { origin: point(row.left() + row.size.width * 0.5, title.top()), size: title.size };
	let bare = ink(&mut cx, window, "search-leave-bare", glass);
	let before = ink(&mut cx, window, "search-leave-before", title);
	// Row 20 stays and takes the lit fill from row 2, a row away: the fill never crosses row 29.
	type_in(&mut cx, window, "0");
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

/// The menu's fill is never lost through a swap: as the lit row leaves and the next one is lit, the
/// fill is always behind one of them, and it ends whole behind the new one.
#[test]
fn the_lit_rows_fill_holds_through_a_swap() {
	let (mut cx, window, _) = opened();
	type_in(&mut cx, window, "practice set 2");
	settle(&mut cx, window);
	let (lit, unlit) = (bounds_of(&mut cx, window, ctl("search", "lesson-chat_many_2")), bounds_of(&mut cx, window, ctl("search", "lesson-chat_many_24")));
	let across = |row: Bounds<Pixels>| (row.left() + row.size.width * 0.55, px(30.), px(3.));
	let at = |row: Bounds<Pixels>| Bounds { origin: point(across(lit).0, row.center().y), size: size(across(lit).1, across(lit).2) };
	let (on, off) = (ink(&mut cx, window, "search-fill-lit", at(lit)), ink(&mut cx, window, "search-fill-unlit", at(unlit)));
	let fill = on - off;
	assert!(fill > 200., "the lit row shows no fill to follow: {on} against {off}");
	// The first row leaves and the second, a row below it, is lit.
	type_in(&mut cx, window, "0");
	for frame in 0..40 {
		step_frame(&mut cx, window);
		let behind = |cx: &mut HeadlessAppContext, id: &str| {
			let found = cx.update_window(window, |_, window, _| window.try_find(ElementId::Name(format!("cut:search:lesson-{id}").into())).map(|title| title.bounds())).unwrap();
			found.map(|title| ink(cx, window, &format!("search-fill-{id}-{frame:02}"), at(title)) - off)
		};
		let held = [behind(&mut cx, "chat_many_2"), behind(&mut cx, "chat_many_20")].into_iter().flatten().fold(0., f32::max);
		assert!(held >= 0.4 * fill, "frame {frame}: the fill left both rows, {held} of {fill}");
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

/// The most a strip of letters may stand out from bare glass, a sum of the three colors a sample, before it reads as letters.
const CLEAR: f32 = 20.;

/// When the list grows, the sheet's edge reaches the new rows before their words come in: no row
/// shows clear letters while the edge cuts it by more than a sliver, so no half word shows.
#[test]
fn a_list_that_grows_shows_no_letters_cut_by_the_sheets_edge() {
	let (mut cx, window, _) = opened();
	type_in(&mut cx, window, "practice set 29");
	settle(&mut cx, window);
	let mut breaches = Vec::new();
	let short = sheet_h(&mut cx, window);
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
					Some(ElementId::Name(name)) if name.starts_with("cut:search:lesson-") => Some(el.bounds()),
					_ => None,
				}).collect()
			})
			.unwrap();
		for title in titles.into_iter().filter(|title| title.bottom() - edge > px(4.) && title.top() < edge) {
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
	assert!(sheet_h(&mut cx, window) > short + 100., "the list did not grow, so the check saw nothing");
	assert!(breaches.is_empty(), "letters showed cut by the sheet's edge:\n{}", breaches.join("\n"));
}

/// The part of each chat's title and space's name the list shows now: its words cut by the room
/// they stand in, which a leaving row's shut room clips to a sliver.
fn titles(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<(String, Bounds<Pixels>)> {
	cx.update_window(window, |_, window, _| {
		let elements = window.elements();
		let room_of = |name: &str| {
			let key = name.strip_prefix("cut:search:")?;
			let key = key.strip_prefix("lesson-").map(|id| format!("chat:{id}")).or_else(|| key.strip_prefix("group-").map(|space| format!("head:{space}")))?;
			let room = format!("reg:clip:room:search:{key}");
			elements.iter().find(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if **name == *room)).map(|el| el.bounds())
		};
		elements
			.iter()
			.filter_map(|el| match el.path().last() {
				Some(ElementId::Name(name)) if name.starts_with("cut:search") && (name.contains(":lesson-") || name.contains(":group-")) => {
					let shown = room_of(name).map_or(el.bounds(), |room| el.bounds().intersect(&room));
					Some((name.to_string(), shown))
				}
				_ => None,
			})
			.collect()
	})
	.unwrap()
}

/// Typed at a letter every 0.1 s, the list never draws two different chat names on top of each
/// other: a chat that stays keeps its place and its words, the others come and go in rooms of
/// their own.
#[test]
fn typing_never_draws_two_chat_names_on_top_of_each_other() {
	let (mut cx, window, _) = opened();
	let mut crowded = Vec::new();
	for (at, letter) in "practice set 2".chars().enumerate() {
		type_in(&mut cx, window, &letter.to_string());
		step_frame(&mut cx, window);
		for frame in 0..12 {
			if frame > 0 && !step_asked(&mut cx, window) {
				continue;
			}
			let shown = titles(&mut cx, window);
			for (one, (name, bounds)) in shown.iter().enumerate() {
				for (other, other_bounds) in shown.iter().skip(one + 1) {
					let across = bounds.intersect(other_bounds);
					if f32::from(across.size.height) > 1. && f32::from(across.size.width) > 8. {
						crowded.push(format!("letter {at}, frame {frame}: {name} and {other} stand in one place"));
					}
				}
			}
		}
	}
	assert!(crowded.is_empty(), "two names were drawn in one place {} times, the first few:\n{}", crowded.len(), crowded.iter().take(8).cloned().collect::<Vec<_>>().join("\n"));
}
