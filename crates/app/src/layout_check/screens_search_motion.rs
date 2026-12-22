//! Search's results as a query is typed: the sheet's edge glides, rows and "No chats match." swap
//! by fading over each other so no frame holds no words, and a row answers a press as a key does.

use std::time::Instant;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, Size, ElementId, Entity, HeadlessAppContext, Pixels, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point, px, size};
use gs_base::clock;

use super::{frames_asked_at_rest, open_in, sample_pixel, settle, step_asked, step_frame, views};
use crate::headless::{self, Picture};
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
	opened_in(size(px(1440.), px(900.)), data)
}

fn opened_in(window_size: Size<Pixels>, data: impl FnOnce(Instant) -> Snapshot) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let (mut cx, window, frame) = open_in(window_size, data, probability());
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
			Some(ElementId::Name(name)) if name.starts_with("txt:search") && name.contains(":empty-") => Some(false),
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
			let key = key.strip_prefix("lesson-").map(|id| format!("chat:{id}")).or_else(|| key.strip_prefix("group-").map(|tag| format!("head:{tag}")))?;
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

/// Every chat's title and room as drawn now: its id, where its words stand and what its room is.
fn lines_now(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<(String, Bounds<Pixels>, Option<Bounds<Pixels>>)> {
	cx.update_window(window, |_, window, _| {
		let elements = window.elements();
		let named = |wanted: String| elements.iter().find(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if **name == *wanted)).map(|el| el.bounds());
		elements
			.iter()
			.filter_map(|el| match el.path().last() {
				Some(ElementId::Name(name)) => name.strip_prefix("cut:search:lesson-").map(|id| (id.to_owned(), el.bounds(), named(format!("reg:clip:room:search:chat:{id}")))),
				_ => None,
			})
			.collect()
	})
	.unwrap()
}

/// What the list draws on one frame: each chat's row, and the menu's fill.
struct Look {
	rows: Vec<RowLook>,
	/// Where the fill stands and how much of its tone shows, 0 to 1.
	fill: Option<(Bounds<Pixels>, f32)>,
}

struct RowLook {
	id: String,
	/// Where its room starts, and how tall the part of its words its room shows is.
	top: f32,
	room_top: f32,
	shown: f32,
	/// How much of its words shows, 0 to 1, for a short title inside the sheet.
	words: Option<f32>,
	/// Whether its title is inside the sheet's view, where it is seen.
	inside: bool,
}

/// The sum of the three color channels of `picture` over `area`, one sample in three each way.
fn ink_of(picture: &Picture, area: Bounds<Pixels>) -> f32 {
	let (mut sum, mut y) = (0_u64, f32::from(area.top()));
	while y < f32::from(area.bottom()) {
		let mut x = f32::from(area.left());
		while x < f32::from(area.right()) {
			sum += sample_pixel(picture, px(x), px(y)).0.iter().take(3).map(|channel| u64::from(*channel)).sum::<u64>();
			x += 3.;
		}
		y += 3.;
	}
	sum as f32
}

fn per_sample(ink: f32, area: Bounds<Pixels>) -> f32 {
	ink / ((f32::from(area.size.width) / 3.).ceil() * (f32::from(area.size.height) / 3.).ceil())
}

/// A strip across the middle of `row` at the height of `y`, where no words stand.
fn strip(row: Bounds<Pixels>, y: Pixels) -> Bounds<Pixels> {
	Bounds { origin: point(row.left() + row.size.width * 0.55, y - px(1.5)), size: size(px(30.), px(3.)) }
}

/// How much brighter `picture` is on the menu's `fill` than one row under it, where no fill stands:
/// near enough that the page behind the sheet's glass looks the same at both.
fn lit_over_below(picture: &Picture, fill: Bounds<Pixels>) -> f32 {
	let [on, below] = [fill.center().y, fill.center().y + fill.size.height].map(|y| per_sample(ink_of(picture, strip(fill, y)), strip(fill, y)));
	on - below
}

/// Plays `script` in a 1100 by 600 window over thirty chats, a step a frame: a key (`<` is Backspace)
/// is pressed on its frame and a `None` is a frame the window draws only if it asked for it. Gives
/// every frame's look, and keeps pictures of the first sixty when `pictures` is set.
fn film(script: &[Option<&str>], pictures: bool) -> Vec<Look> {
	let (mut cx, window, _) = opened_in(size(px(1100.), px(600.)), many);
	let still = |cx: &mut HeadlessAppContext| {
		let picture = headless::picture(cx, window, "search-film");
		let sheet = cx.update_window(window, |_, window, _| window.find(reg("sheet:search")).bounds()).unwrap();
		(picture, sheet)
	};
	// How one of the short titles and the menu's fill look at rest, to tell how much shows later.
	let rest = lines_now(&mut cx, window);
	let (picture, _) = still(&mut cx);
	let sample = rest.iter().find(|(_, title, _)| f32::from(title.size.width) < 150.).expect("no short title at rest");
	let beside = |title: Bounds<Pixels>| Bounds { origin: point(title.left() + title.size.width + px(40.), title.top()), size: title.size };
	let density = per_sample(ink_of(&picture, sample.1) - ink_of(&picture, beside(sample.1)), sample.1);
	let fill_at = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("lit:search".into())).map(|fill| fill.bounds())).unwrap();
	let fill = fill_at(&mut cx).expect("no lit fill at rest");
	let full = lit_over_below(&picture, fill);
	assert!(density > 20. && full > 10., "nothing to follow: words {density}, fill {full}");

	let mut looks: Vec<Look> = Vec::new();
	for (frame, key) in script.iter().enumerate() {
		match key {
			Some("<") => cx.update_window(window, |_, window, cx| window.press("backspace", cx)).unwrap(),
			Some(text) => type_in(&mut cx, window, text),
			None => {}
		}
		let drew = if key.is_some() {
			step_frame(&mut cx, window);
			true
		} else {
			step_asked(&mut cx, window)
		};
		if pictures && frame < 60 && frame % 2 == 0 {
			headless::save_picture(&mut cx, window, &format!("search-fix-{frame:03}"));
		}
		if !drew && !looks.is_empty() {
			let last = looks.last().unwrap();
			let copy = Look { rows: last.rows.iter().map(|row| RowLook { id: row.id.clone(), ..*row }).collect(), fill: last.fill };
			looks.push(copy);
			continue;
		}
		let (picture, sheet) = still(&mut cx);
		let rows = lines_now(&mut cx, window)
			.into_iter()
			.map(|(id, title, room)| {
				let shown = room.map_or(f32::from(title.size.height), |room| f32::from(title.intersect(&room).size.height));
				let inside = title.bottom() < sheet.bottom() - px(48.) && title.top() > sheet.top();
				let words = (shown > 8. && inside && f32::from(title.size.width) < 150.).then(|| per_sample(ink_of(&picture, title) - ink_of(&picture, beside(title)), title) / density);
				RowLook { top: f32::from(title.top()), room_top: room.map_or(f32::from(title.top()), |room| f32::from(room.top())), shown, words, inside, id }
			})
			.collect();
		let fill = fill_at(&mut cx).map(|fill| (fill, (lit_over_below(&picture, fill) / full).clamp(0., 1.5)));
		looks.push(Look { rows, fill });
	}
	looks
}

/// The two paces of typing that broke it and Backspace after them: a letter a frame, as a paste
/// or a sync would change the list, and six frames a letter.
fn scripts() -> Vec<(&'static str, Vec<Option<&'static str>>)> {
	let wait = |frames: usize| std::iter::repeat_n(None, frames);
	let backspaces = |gap: usize| (0..5).flat_map(move |_| std::iter::once(Some("<")).chain(std::iter::repeat_n(None, gap)));
	let fast: Vec<_> = ["s", "e", "t", " ", "2"].into_iter().map(Some).chain(wait(70)).chain(backspaces(3)).chain(wait(90)).collect();
	let paced: Vec<_> = ["s", "e", "t", " ", "2"].into_iter().flat_map(|letter| std::iter::once(Some(letter)).chain(std::iter::repeat_n(None, 5))).chain(wait(60)).chain(backspaces(3)).chain(wait(90)).collect();
	let ends: Vec<_> = ["practice set 1", "x"].into_iter().map(Some).chain(wait(30)).chain(backspaces(3)).chain(wait(100)).collect();
	vec![("a letter a frame", fast), ("six frames a letter", paced), ("a word, an x and Backspace", ends)]
}

/// One move of a row: where it starts, the most it goes in one frame, how far it walks in all
/// (up and down both count), and each frame's step.
pub(super) struct Run {
	pub(super) start: usize,
	pub(super) id: String,
	most: f32,
	total: f32,
	pub(super) steps: Vec<f32>,
	/// Whether the row was in the sheet's view on some frame of the move.
	seen: bool,
}

/// A row's moves while its words show, each a run of frames it moves in with no more than two
/// still frames between. A move is smooth when no one frame is a large share of the whole.
fn moves(looks: &[Look]) -> Vec<Run> {
	let mut ids: Vec<&String> = looks.iter().flat_map(|look| look.rows.iter().map(|row| &row.id)).collect();
	ids.sort();
	ids.dedup();
	let series = |id: &String| -> Vec<Option<(f32, bool)>> { looks.iter().map(|look| look.rows.iter().find(|row| row.id == *id && row.shown > 8. && row.words.is_none_or(|words| words > 0.15)).map(|row| (row.top, row.inside))).collect() };
	ids.into_iter().flat_map(|id| walks(id, &series(id))).collect()
}

/// The moves in one row's `series` (where it stands, and whether that is in the view, on each frame
/// it shows).
pub(super) fn walks(id: &str, series: &[Option<(f32, bool)>]) -> Vec<Run> {
	let mut found = Vec::new();
	let (mut run, mut still): (Option<Run>, usize) = (None, 0);
	for frame in 1..=series.len() {
		let now = series.get(frame).copied().flatten();
		// A row that fades away or leaves the sheet while it moves is seen no more: its move is
		// not judged, since the part of it that shows is cut short.
		if series[frame - 1].is_some() && now.is_none() {
			run = None;
			still = 0;
			continue;
		}
		let step = now.zip(series[frame - 1]).map(|((now, _), (was, _))| now - was).filter(|step| step.abs() > 0.3);
		match (step, run.as_mut()) {
			(Some(step), Some(run)) => {
				run.total += step.abs();
				run.most = run.most.max(step.abs());
				run.steps.push(step);
				run.seen |= now.is_some_and(|(_, inside)| inside);
				still = 0;
			}
			(Some(step), None) => run = Some(Run { start: frame, id: id.to_owned(), most: step.abs(), total: step.abs(), steps: vec![step], seen: now.is_some_and(|(_, inside)| inside) || series[frame - 1].is_some_and(|(_, inside)| inside) }),
			(None, Some(_)) if still < 2 => still += 1,
			(None, _) => {
				found.extend(run.take());
				still = 0;
			}
		}
	}
	found
}

/// How far a row that stays may go one way and then back inside one change, in points: a device
/// pixel or two of rounding.
pub(super) const MOST_BACK: f32 = 2.;

impl Run {
	/// How far the row went the way it went least: nothing for a move that goes one way only.
	pub(super) fn back(&self) -> f32 {
		let (up, down) = self.steps.iter().fold((0_f32, 0_f32), |(up, down), step| if *step > 0. { (up + step, down) } else { (up, down - step) });
		up.min(down)
	}
}

/// The frames a fill may share with a row whose words are not there yet: the row and the fill
/// come in together.
const EMPTY_FRAMES: usize = 3;

/// The most of a move one frame may take: a quick ease takes a tenth in its quickest frame.
const MOST_OF_A_MOVE: f32 = 0.2;

/// However fast it is typed, no row jumps, vanishes in one frame, or has the fill on it while its
/// words are not there.
#[test]
fn no_row_jumps_or_vanishes_and_the_fill_never_lights_an_empty_row() {
	let mut breaches = Vec::new();
	for (what, script) in scripts() {
		let looks = film(&script, what == "six frames a letter");
		for (frame, pair) in looks.windows(2).enumerate() {
			for now in &pair[1].rows {
				let Some(was) = pair[0].rows.iter().find(|row| row.id == now.id) else { continue };
				if was.words.is_some_and(|words| words > 0.5) && now.words.is_some_and(|words| words < was.words.unwrap() - 0.45) {
					breaches.push(format!("{what}, frame {frame}: {} went from {:.2} to {:.2} of its words in one frame", now.id, was.words.unwrap(), now.words.unwrap()));
				}
			}
			for was in pair[0].rows.iter().filter(|row| row.words.is_some_and(|words| words > 0.5)) {
				if !pair[1].rows.iter().any(|row| row.id == was.id) {
					breaches.push(format!("{what}, frame {frame}: {} vanished with its words showing", was.id));
				}
			}
		}
		for Run { start, id, most, total, steps, seen } in moves(&looks) {
			if seen && most > MOST_OF_A_MOVE * total.abs() + 3. {
				breaches.push(format!("{what}, frame {start}: {id} walked {:.0} points, {most:.0} of them in one frame; steps {:?}", total.abs(), steps.iter().map(|step| step.round()).collect::<Vec<_>>()));
			}
		}
		let mut empty_for = 0;
		for (frame, look) in looks.iter().enumerate() {
			let on_empty = look.fill.and_then(|(fill, share)| {
				let under = look.rows.iter().filter(|row| row.shown > 8.).max_by(|a, b| overlap(a, fill).partial_cmp(&overlap(b, fill)).unwrap());
				under.filter(|row| share >= 0.5 && overlap(row, fill) > 0.5 && row.words.is_some_and(|words| words < 0.1)).map(|row| (row.id.clone(), share))
			});
			empty_for = if on_empty.is_some() { empty_for + 1 } else { 0 };
			if let (true, Some((id, share))) = (empty_for == EMPTY_FRAMES, on_empty) {
				breaches.push(format!("{what}, frame {frame}: the fill ({share:.1}) has stood on {id} for {EMPTY_FRAMES} frames while none of its words show"));
			}
		}
	}
	let first: Vec<&String> = ["a letter a frame", "six frames a letter", "a word, an x and Backspace"].iter().flat_map(|what| breaches.iter().filter(move |breach| breach.starts_with(what)).take(4)).collect();
	assert!(breaches.is_empty(), "{} faults, the first few of each pace:\n{}", breaches.len(), first.iter().map(|breach| breach.as_str()).collect::<Vec<_>>().join("\n"));
}

/// A row that stays in the list moves by the net change only, one way: the rooms that shut and
/// those that open do so together, after the rows that go have faded, so no staying row goes down
/// and back up as coming rooms open above it while going rows above it are still there.
#[test]
fn a_row_that_stays_never_reverses_within_one_change() {
	let mut breaches = Vec::new();
	for (what, script) in scripts() {
		let looks = film(&script, false);
		for run in moves(&looks).iter().filter(|run| run.seen && run.back() > MOST_BACK) {
			breaches.push(format!("{what}, frame {}: {} went {:.0} points one way and back; steps {:?}", run.start, run.id, run.back(), run.steps.iter().map(|step| step.round()).collect::<Vec<_>>()));
		}
	}
	assert!(breaches.is_empty(), "{} reversals:\n{}", breaches.len(), breaches.iter().take(8).cloned().collect::<Vec<_>>().join("\n"));
}

/// How much of the fill's height `row`'s words stand in, 0 to 1.
fn overlap(row: &RowLook, fill: Bounds<Pixels>) -> f32 {
	let (top, bottom) = (row.top.max(f32::from(fill.top())), (row.top + 24.).min(f32::from(fill.bottom())));
	((bottom - top) / f32::from(fill.size.height)).max(0.)
}

/// The fill goes where its row goes: after a letter it is never off every row's place for longer
/// than its own glide to the new lit row, so it does not trail behind the first result.
#[test]
fn the_lit_fill_stays_on_its_row_as_the_row_glides() {
	let mut breaches = Vec::new();
	for (what, script) in scripts() {
		let looks = film(&script, false);
		let mut off_row = 0;
		for (frame, look) in looks.iter().enumerate() {
			let on_a_row = look.fill.is_none_or(|(fill, share)| share < 0.5 || look.rows.iter().any(|row| row.words.is_none_or(|words| words > 0.5) && (row.room_top - f32::from(fill.top())).abs() < 12.));
			off_row = if on_a_row { 0 } else { off_row + 1 };
			if off_row == FILL_GLIDE {
				breaches.push(format!("{what}, frame {frame}: the fill has stood off every row for {FILL_GLIDE} frames"));
			}
		}
	}
	assert!(breaches.is_empty(), "the fill trailed its row:\n{}", breaches.join("\n"));
}

/// The frames the menu's fill takes to glide to the next row (100 ms at 120 frames a second) and
/// two more.
const FILL_GLIDE: usize = 14;

/// A glide has no stutter: a row that moves a point or more in one frame moves in a frame beside
/// it too, not between frames where it stands still, as the rows below many rooms did when each
/// room rounded its own height on the same frame.
#[test]
fn the_results_never_step_between_still_frames() {
	let mut breaches = Vec::new();
	for (what, script) in scripts() {
		let looks = film(&script, false);
		let top = |frame: usize, id: &str| looks.get(frame).and_then(|look| look.rows.iter().find(|row| row.id == id && row.shown > 8. && row.inside)).map(|row| row.top);
		for (frame, look) in looks.iter().enumerate().skip(2) {
			for row in look.rows.iter().filter(|row| row.shown > 8. && row.inside) {
				let moved = |at: usize| top(at, &row.id).zip(top(at - 1, &row.id)).map(|(now, was)| (now - was).abs());
				let Some(step) = moved(frame).filter(|step| *step >= 1.) else { continue };
				let alone = [moved(frame - 1), moved(frame + 1)].into_iter().all(|beside| beside.is_some_and(|beside| beside < step / 2.));
				if alone {
					breaches.push(format!("{what}, frame {frame}: {} stepped {step:.1} points beside frames where it moves less than half of that", row.id));
				}
			}
		}
	}
	let first: Vec<&String> = ["a letter a frame", "six frames a letter", "a word, an x and Backspace"].iter().flat_map(|what| breaches.iter().filter(move |breach| breach.starts_with(what)).take(3)).collect();
	assert!(breaches.is_empty(), "{} steps, the first few of each pace:\n{}", breaches.len(), first.iter().map(|breach| breach.as_str()).collect::<Vec<_>>().join("\n"));
}
