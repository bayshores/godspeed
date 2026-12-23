//! Pop-ups in a window at its least height: on a space's page the model pop-up and the Ideas list
//! open up from the Ask box toward the top bar, and Search opens from the top bar itself. Each stays
//! inside the window, off its key and under the bars, also when the window shrinks while a floating
//! one is open; one taller than its room is held short and scrolls, and one whose room turns keeps
//! its side until it closes.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, Pixels, ScrollDelta, Size, point, px, size};
use gs_base::clock;

use super::chat_find::ink;
use super::lesson_fixture::{CHAT_ID, SPACE};
use super::lesson_views::load_arrival;
use super::reach::{click_in_sight, press_in_sight};
use super::rules::{self, Found};
use super::screens_fields::open_fields;
use super::screens_files::{LINKED, with_a_linked_file};
use super::screens_ideas::side_at_key;
use super::screens_one_window::{PROB, one_window_snapshot};
use super::{click_and_settle, hide_sidebar, open_in, open_whole_in, resize, settle, show_sidebar, views};
use crate::frame::window::MIN_SIZE;
use crate::headless;
use crate::kit::lesson::more::LESSON_STATS_POPUP;
use crate::kit::popup::{self, Bar};
use crate::kit::{ctl, reg};
use crate::os::menus::ZoomIn;
use crate::pages::{Place, SpacePage};

/// Checks the open `region` against the window's edges and rules 14 and 16, and takes its picture.
fn under_the_bars(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region: ElementId, name: &str) {
	let (shown, view, found) = cx.update_window(window, |_, window, _| (window.try_find(region.clone()).map(|el| el.bounds()), window.viewport_size(), Found::all(&window.elements()))).unwrap();
	let shown = shown.unwrap_or_else(|| panic!("{name} did not open at {view:?}"));
	assert!(shown.left() >= px(0.) && shown.top() >= px(0.) && shown.right() <= view.width && shown.bottom() <= view.height, "{name} runs out of the window: {shown:?} in {view:?}");
	let breaches = [rules::key_in_sight(&found), rules::bars_in_sight(&found)].concat();
	assert!(breaches.is_empty(), "{name} at {view:?}:\n{}", breaches.join("\n"));
	headless::save_picture(cx, window, &format!("short-{name}-{}x{}", f32::from(view.width), f32::from(view.height)));
}

#[test]
fn pop_ups_of_a_short_window_stay_inside_it_and_under_the_bars() {
	for width in [720., 1100.] {
		let shape = size(px(width), px(MIN_SIZE.1));
		let (mut cx, window, frame) = open_in(shape, |_| one_window_snapshot(clock::now_ms(), 0, false, false), Place::Space { id: SPACE.into(), page: SpacePage::Progress });
		settle(&mut cx, window);

		// The Ask box sits low in the page's panel, so its keys are pressed once scrolled into sight.
		press_in_sight(&mut cx, window, ctl("study", "model"));
		under_the_bars(&mut cx, window, reg("menu:study-model"), "model");
		press_in_sight(&mut cx, window, ctl("study", "model"));

		// The space's own rows are the longest list Ideas shows.
		press_in_sight(&mut cx, window, ctl("progress", "ideas"));
		click_and_settle(&mut cx, window, ctl("menu", "progress-ideas-target"));
		let space = (0..).take_while(|index| cx.update_window(window, |_, window, _| window.try_find(ctl("menu", &format!("progress-ideas-target-{index}"))).is_some()).unwrap()).count() - 1;
		click_and_settle(&mut cx, window, ctl("menu", &format!("progress-ideas-target-{space}")));
		under_the_bars(&mut cx, window, reg("menu:progress-ideas"), "ideas-space");
		press_in_sight(&mut cx, window, ctl("progress", "ideas"));

		cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.show_search(window, cx))).unwrap();
		settle(&mut cx, window);
		under_the_bars(&mut cx, window, reg("sheet:search"), "search");
		// Search is a sheet hanging from its key in the top bar, not a pop-up floating off a key, so
		// rule 16 does not see it: its top is checked here.
		let (search, bar) = cx.update_window(window, |_, window, _| (window.find(reg("sheet:search")).bounds().top(), lowest_bar(window))).unwrap();
		assert!(search >= bar, "Search at {width} starts at {search:?}, over the top bar that ends at {bar:?}");
	}
}

/// The lower edge of the lowest bar.
pub(super) fn lowest_bar(window: &gpui_kit::Window) -> Pixels {
	Bar::ALL.iter().filter_map(|bar| window.try_find(reg(bar.name())).map(|el| el.bounds().bottom())).fold(px(0.), Pixels::max)
}

/// The window shrinks to `to` while the floating pop-up `region` is open: it stays inside the
/// window, off its key and under the bars, and its last part comes into sight once its scroll is
/// run to the end: its own, or its list's where only that scrolls. Whether the pop-up was held
/// short of its whole height to fit.
fn shrinks_open(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region: &str, name: &str, to: Size<Pixels>) -> bool {
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg(region)).is_some()).unwrap(), "{name} did not open");
	resize(cx, window, to);
	settle(cx, window);
	under_the_bars(cx, window, reg(region), name);
	let scroll = cx
		.update_window(window, |_, window, _| {
			let elements = window.elements();
			let list = elements.iter().filter(|el| el.path().contains(&reg(region))).filter_map(|el| el.path().last()).find(|id| matches!(id, ElementId::Name(name) if name.starts_with("reg:scroll:") && name.ends_with(":model-list")));
			list.cloned().unwrap_or_else(|| reg(&format!("scroll:{region}")))
		})
		.unwrap();
	let whole = |window: &gpui_kit::Window| window.elements().iter().filter(|el| el.path().contains(&scroll) && el.path().last() != Some(&scroll)).map(|el| el.bounds().bottom()).fold(px(0.), Pixels::max);
	let held = cx.update_window(window, |_, window, _| window.try_find(scroll.clone()).is_some_and(|view| whole(window) > view.bounds().bottom() + px(0.5))).unwrap();
	cx.update_window(window, |_, window, cx| {
		if window.try_find(scroll.clone()).is_some() {
			window.scroll(scroll.clone(), ScrollDelta::Pixels(point(px(0.), px(-20_000.))), cx);
		}
		window.render_frame(cx);
		window.render_frame(cx);
	})
	.unwrap();
	let seen = cx.update_window(window, |_, window, _| window.try_find(scroll.clone()).map(|view| (view.bounds(), whole(window)))).unwrap();
	if let Some((view, last)) = seen {
		assert!(last <= view.bottom() + px(0.5), "{name}: its last part ends at {last:?}, out of sight below {view:?}");
	}
	held
}

/// Each floating pop-up, opened at 1100x800 with the words `larger` steps up (⌘+), as the window
/// shrinks to its least height under it; the model list off the Ask box and a file row's menu at
/// 1600 and 1440 wide. The names of those held short to fit.
fn each_shrinks(larger: usize) -> Vec<&'static str> {
	let tall = size(px(1100.), px(800.));
	let least = size(px(1100.), px(MIN_SIZE.1));
	let wide = |height: f32| size(px(1440.), px(height));
	let words = |cx: &mut HeadlessAppContext, window: AnyWindowHandle| {
		for _ in 0..larger {
			cx.update_window(window, |_, window, cx| window.dispatch_action(Box::new(ZoomIn), cx)).unwrap();
		}
		settle(cx, window);
	};
	let mut held = Vec::new();
	let mut shrink = |cx: &mut HeadlessAppContext, window: AnyWindowHandle, region: &str, name: &'static str, to: Size<Pixels>| {
		if shrinks_open(cx, window, region, &format!("{name}-larger-{larger}"), to) {
			held.push(name);
		}
	};

	// The model list off the Ask box, which sits mid-page at 1600 wide: narrower, a larger text
	// size stands the page in one column, with room for the list above the Ask box.
	let (mut cx, window, _) = open_whole_in(size(px(1600.), px(1000.)), |_| one_window_snapshot(clock::now_ms(), 0, false, false), Place::Space { id: SPACE.into(), page: SpacePage::Progress });
	words(&mut cx, window);
	press_in_sight(&mut cx, window, ctl("study", "model"));
	shrink(&mut cx, window, "menu:study-model", "model", size(px(1600.), px(MIN_SIZE.1)));

	// In the wide chat sheet: the model list off its foot, More, Lesson stats and the check's Stuck?.
	let lesson = || {
		let (mut cx, window, frame) = open_in(tall, |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		load_arrival(&mut cx, &frame);
		words(&mut cx, window);
		(cx, window)
	};
	let (mut cx, window) = lesson();
	click_in_sight(&mut cx, window, ctl("lesson", "model"));
	settle(&mut cx, window);
	shrink(&mut cx, window, "menu:lesson-model", "foot-model", least);
	let (mut cx, window) = lesson();
	click_and_settle(&mut cx, window, ctl("head", "more"));
	shrink(&mut cx, window, "menu:lesson-more", "more", least);
	let (mut cx, window) = lesson();
	assert!(cx.update_window(window, |_, window, cx| popup::open(LESSON_STATS_POPUP, window, cx)).unwrap());
	settle(&mut cx, window);
	shrink(&mut cx, window, "card:lesson-stats", "stats", least);
	let (mut cx, window) = lesson();
	click_in_sight(&mut cx, window, ctl("lesson", "hint"));
	settle(&mut cx, window);
	shrink(&mut cx, window, "menu:lesson-stuck", "stuck", least);

	// A file row's menu in the sidebar, which lies over the Graph in this room.
	let (mut cx, window, _) = open_in(wide(800.), |_| with_a_linked_file(clock::now_ms()), Place::Space { id: PROB.into(), page: SpacePage::Graph });
	// Larger words may leave it no room beside the page, so it opens once they are set.
	words(&mut cx, window);
	show_sidebar(&mut cx, window);
	// A row's ··· shows under the pointer.
	let row = cx.update_window(window, |_, window, _| window.find(ctl("sidebar", &format!("file-{LINKED}"))).bounds()).unwrap();
	super::hover_contrast::hover_at(&mut cx, window, row.center());
	click_in_sight(&mut cx, window, ctl("sidebar", &format!("more-{LINKED}")));
	settle(&mut cx, window);
	shrink(&mut cx, window, &format!("menu:file-menu:{LINKED}"), "file-row", wide(MIN_SIZE.1));

	// A choice list.
	let (mut cx, window, _) = open_fields(1100.);
	words(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("fields", "model"));
	shrink(&mut cx, window, "menu:model-select", "choice", least);
	held
}

#[test]
fn a_floating_pop_up_open_while_the_window_shrinks_stays_off_its_key_and_under_the_bars() {
	// The model list opens below the Ask box at 1600x1000, and the least height leaves less room
	// there than it needs: held short, it scrolls, so the check meets a pop-up taller than its room.
	for larger in [0, 2] {
		let held = each_shrinks(larger);
		assert!(held.contains(&"model"), "no pop-up was taller than its room with the words {larger} steps larger: {held:?}");
	}
}

/// At 1440x800, the words a step larger, the model list opens below the Ask box, its own side. At the
/// window's least height the room below falls short of its need and above has more: the open list
/// keeps its side and its edge at the key, and only a new opening takes the roomier side. Ideas off
/// the same box has more room above at every window shape, so this key is where a real window
/// turns the room under an open pop-up.
#[test]
fn an_open_pop_up_keeps_its_side_when_the_room_turns_and_a_new_opening_takes_the_roomier_side() {
	let (key, list) = (ctl("study", "model"), reg("menu:study-model"));
	let (mut cx, window, _) = open_in(size(px(1440.), px(800.)), |_| one_window_snapshot(clock::now_ms(), 0, false, false), Place::Space { id: SPACE.into(), page: SpacePage::Progress });
	cx.update_window(window, |_, window, cx| window.dispatch_action(Box::new(ZoomIn), cx)).unwrap();
	settle(&mut cx, window);
	hide_sidebar(&mut cx, window);
	press_in_sight(&mut cx, window, key.clone());
	let opened = side_at_key(&mut cx, window, &key, &list);
	assert!(opened.0, "the model list opened above its key at 1440x800, though it fits below, its own side");
	resize(&mut cx, window, size(px(1440.), px(MIN_SIZE.1)));
	settle(&mut cx, window);
	let (below, _, gap) = side_at_key(&mut cx, window, &key, &list);
	assert_eq!((below, gap), (opened.0, opened.2), "a shorter window turned the open model list to the other side of its key, or moved it off its edge");
	press_in_sight(&mut cx, window, key.clone());
	assert!(cx.update_window(window, |_, window, _| window.try_find(list.clone()).is_none()).unwrap(), "the model list did not close");
	press_in_sight(&mut cx, window, key.clone());
	let (below, _, _) = side_at_key(&mut cx, window, &key, &list);
	assert!(!below, "the model list opened again below its key, on the side it was kept on, not the roomier side");
}

/// A pop-up held short fades its rows at the edge that cuts them, so it shows that it goes on: the
/// same rows draw less there than in a window with room for the whole list.
#[test]
fn a_pop_up_held_short_fades_the_rows_at_its_foot() {
	let (mut cx, window, _) = open_whole_in(size(px(1600.), px(1000.)), |_| one_window_snapshot(clock::now_ms(), 0, false, false), Place::Space { id: SPACE.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	press_in_sight(&mut cx, window, ctl("study", "model"));
	let list = reg("menu:study-model");
	let bounds = |cx: &mut HeadlessAppContext, id: &ElementId| cx.update_window(window, |_, window, _| window.find(id.clone()).bounds()).unwrap();
	let whole = bounds(&mut cx, &list);
	let clear = headless::picture(&mut cx, window, "pop-up-whole");
	// A little over the least height, so that a row lies across the edge that cuts the list.
	resize(&mut cx, window, size(px(1600.), px(MIN_SIZE.1 + 20.)));
	settle(&mut cx, window);
	let (short, view) = (bounds(&mut cx, &list), bounds(&mut cx, &reg("scroll:study:model-list")));
	assert!(short.size.height < whole.size.height, "the list was not held short: {short:?}, whole {whole:?}");
	let held = headless::picture(&mut cx, window, "pop-up-held-short");
	// The last band of the rows in sight, and where the same rows are drawn in the whole list.
	let foot = Bounds::from_corners(point(view.left(), view.bottom() - px(24.)), view.bottom_right());
	let same = Bounds::new(foot.origin - short.origin + whole.origin, foot.size);
	let (faded, drawn) = (ink(&held, foot), ink(&clear, same));
	assert!(drawn > 0., "the list draws nothing where the short window cuts it");
	assert!(faded < drawn * 0.85, "the rows end hard at the foot of the short list: {faded} of {drawn}");
}
