//! A tab switch's sidebar: its heads hold still, the rows of the space left slide out as the new
//! space's slide in, in lists as tall as them, and only the new rows take a press or the focus.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, HeadlessAppContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, point, px, size};
use gs_base::clock;
use gs_json::json;

use super::reach::click_in_sight;
use super::screens_journey::{open_live, silent_scratch_app, wait_until};
use super::screens_one_window::{OS, PROB, SPAN, one_window_snapshot};
use super::{frames_asked_at_rest, open_in, settle, step_frame};
use crate::frame::Frame;
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};
use crate::records::feed::Snapshot;

fn space(id: &str) -> Place {
	Place::Space { id: id.into(), page: SpacePage::Progress }
}

fn tab(to: &str) -> ElementId {
	ctl("nav", &format!("space-{to}"))
}

/// The fixed spaces' window `width` by `height` at `at`, at rest.
fn window_at(width: f32, height: f32, at: Place) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	window_of(width, height, at, |now| one_window_snapshot(now, 0, false, false))
}

fn window_of(width: f32, height: f32, at: Place, data: impl FnOnce(i64) -> Snapshot + 'static) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(width), px(height)), move |_| data(now), at);
	settle(&mut cx, window);
	(cx, window, frame)
}

/// The parts drawn whose names `keep` takes, with where they are.
fn parts(cx: &mut HeadlessAppContext, window: AnyWindowHandle, keep: impl Fn(&str) -> bool) -> Vec<(String, Bounds<Pixels>)> {
	cx.update_window(window, |_, window, _| {
		window
			.elements()
			.iter()
			.filter_map(|el| match el.path().last() {
				Some(ElementId::Name(name)) if keep(name) => Some((name.to_string(), el.bounds())),
				_ => None,
			})
			.collect()
	})
	.unwrap()
}

/// The sidebar's rows: its chats, file groups, files and what was made.
fn rows(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<(String, Bounds<Pixels>)> {
	parts(cx, window, |name| name.starts_with("ctl:sidebar") && [":chat-", ":group-", ":file-", ":made-"].iter().any(|kind| name.contains(kind)))
}

/// A row's thing, the same on its live and its leaving name.
fn thing(name: &str) -> &str {
	name.split_once(':').and_then(|(_, rest)| rest.split_once(':')).map_or(name, |(_, thing)| thing)
}

/// Where `id` is drawn.
fn drawn_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> Bounds<Pixels> {
	cx.update_window(window, |_, window, _| window.find(id).bounds()).unwrap()
}

/// A press and release at `at`, with the pointer moved there first.
fn press_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();
}

fn place(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Place {
	cx.update(|cx| frame.read(cx).place())
}

/// From Probability (many chats, files in groups, much made) to Operating Systems (two chats, two
/// files): the Chats head holds still, every row moves at most 6 points a frame sideways and 12 up
/// or down, the chats list's edge moves at most a tenth of its whole way in a frame, the rows of the
/// space left are drawn for several frames after the new ones come, each named as leaving, none
/// that was out of sight comes into it, and once all rests nothing leaving is drawn and no frame is
/// asked.
#[test]
fn the_sidebar_rows_slide_with_the_page_on_a_tab_switch() {
	let (mut cx, window, _frame) = window_at(1440., 900., space(PROB));
	let at_rest = rows(&mut cx, window);
	let old: Vec<String> = at_rest.iter().map(|(name, _)| thing(name).to_owned()).collect();
	let sight = drawn_at(&mut cx, window, reg("scroll:sidebar"));
	let seen: Vec<String> = at_rest.iter().filter(|(_, at)| at.intersects(&sight)).map(|(name, _)| thing(name).to_owned()).collect();
	let chats_head = ElementId::Name("txt:sidebar:chats-head".into());
	let (head, list) = (drawn_at(&mut cx, window, chats_head.clone()), reg("clip:sidebar:chats-list"));
	let mut edges = vec![f32::from(drawn_at(&mut cx, window, list.clone()).size.height)];
	click_in_sight(&mut cx, window, tab(OS));
	let mut film = Vec::new();
	for at in 0..60 {
		step_frame(&mut cx, window);
		assert_eq!(drawn_at(&mut cx, window, chats_head.clone()), head, "frame {at}: the Chats head moved");
		edges.push(f32::from(drawn_at(&mut cx, window, list.clone()).size.height));
		film.push(rows(&mut cx, window));
	}
	let rest = film.last().cloned().unwrap_or_default();
	assert!(rest.iter().all(|(name, _)| name.starts_with("ctl:sidebar:") && !old.contains(&thing(name).to_owned())), "at rest the sidebar draws only the new space's rows: {rest:?}");
	let came = film.iter().position(|frame| frame.iter().any(|(name, _)| !old.contains(&thing(name).to_owned()))).expect("the new rows come");
	let old_drawn = film[came..].iter().take_while(|frame| frame.iter().any(|(name, _)| old.contains(&thing(name).to_owned()))).count();
	assert!(old_drawn >= 6, "the old rows went {old_drawn} frames after the new ones came");
	for (name, _) in film.iter().flatten().filter(|(name, _)| old.contains(&thing(name).to_owned())) {
		assert!(name.starts_with("ctl:sidebar-leaving-"), "a row of the space left is drawn under a live name: {name}");
	}
	for (name, at) in film.iter().flatten().filter(|(name, _)| name.starts_with("ctl:sidebar-leaving-")) {
		assert!(!at.intersects(&sight) || seen.contains(&thing(name).to_owned()), "a row of the space left that was out of sight came into it: {name} at {at:?}");
	}
	let mut names: Vec<&String> = film.iter().flatten().map(|(name, _)| name).collect();
	names.sort();
	names.dedup();
	for name in names {
		let path: Vec<(f32, f32)> = film.iter().filter_map(|frame| frame.iter().find(|(n, _)| n == name).map(|(_, at)| (f32::from(at.left()), f32::from(at.top())))).collect();
		for pair in path.windows(2) {
			let (across, down) = (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1);
			assert!(across.abs() <= 6. && down.abs() <= 12., "the row {name} moves {across:.1} across and {down:.1} down in a frame: {path:?}");
		}
	}
	let way = (edges[edges.len() - 1] - edges[0]).abs();
	for pair in edges.windows(2) {
		assert!((pair[1] - pair[0]).abs() <= 0.1 * way, "the chats list's edge moves {:.1} of its {way:.0} points in a frame: {edges:?}", pair[1] - pair[0]);
	}
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the sidebar asks frames once the switch rests");
}

/// A press on a new row or on the page's new words lands from the first frames of a switch, though
/// the rows and words of the space left still lie under it as they leave.
#[test]
fn a_press_on_the_new_space_mid_switch_lands() {
	for (wait, id, to) in [(3, ctl("sidebar", "chat-chat_vm"), Place::SavedLesson("chat_vm".into())), (20, ctl("sidebar", "chat-chat_vm"), Place::SavedLesson("chat_vm".into())), (8, ctl("progress", "nearest"), Place::Deadline("dl_lab4".into()))] {
		let (mut cx, window, frame) = window_at(1440., 900., space(PROB));
		click_in_sight(&mut cx, window, tab(OS));
		for _ in 0..wait {
			step_frame(&mut cx, window);
		}
		let at = drawn_at(&mut cx, window, id.clone()).center();
		press_at(&mut cx, window, at);
		settle(&mut cx, window);
		assert_eq!(place(&mut cx, &frame), to, "{wait} frames into a switch, a press on {id:?} did nothing");
	}
}

/// The keys of the space left take no focus while they leave: Shift-Tab from the sidebar's edge
/// reaches none of them.
#[test]
fn the_rows_of_the_space_left_take_no_focus() {
	let (mut cx, window, _frame) = window_at(1440., 900., space(OS));
	click_in_sight(&mut cx, window, tab(PROB));
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.press("cmd-[", cx)).unwrap();
	step_frame(&mut cx, window);
	for _ in 0..4 {
		cx.update_window(window, |_, window, cx| window.press("shift-tab", cx)).unwrap();
		step_frame(&mut cx, window);
		let focused: Vec<String> = cx.update_window(window, |_, window, _| window.elements().iter().filter(|el| el.focused() == Some(true)).filter_map(|el| el.path().last().map(|id| format!("{id:?}"))).collect()).unwrap();
		assert!(!focused.iter().any(|name| name.contains("leaving")), "the focus went to a key of the space left: {focused:?}");
	}
}

/// Find typed while the rows change shows only the new space's rows at once: none of the space
/// left lies over the Files head or the files.
#[test]
fn find_typed_mid_switch_shows_only_the_new_rows() {
	let (mut cx, window, _frame) = window_at(1440., 900., space(PROB));
	click_in_sight(&mut cx, window, tab(OS));
	for at in 0..30 {
		if at == 3 {
			cx.update_window(window, |_, window, cx| window.press("cmd-f", cx)).unwrap();
			cx.update_window(window, |_, window, cx| window.input("zzz", cx)).unwrap();
		}
		step_frame(&mut cx, window);
		let leaving: Vec<String> = rows(&mut cx, window).into_iter().map(|(name, _)| name).filter(|name| name.contains("leaving")).collect();
		assert!(at < 4 || leaving.is_empty(), "frame {at}: Find shows rows of the space left: {leaving:?}");
	}
}

/// Lists scrolled down as a switch begins glide to their top with it, and on when the switch goes
/// back mid-slide: the Files head moves at most 12 points a frame, or 16 going back, as the chats
/// list grows back with the same move, and the lists come to rest at their top.
#[test]
fn a_scrolled_sidebar_scrolls_to_its_top_with_the_switch() {
	for (back, most) in [(None, 12.), (Some(6), 16.)] {
		let (mut cx, window, frame) = window_at(1440., 560., space(PROB));
		let progress = cx.update(|cx| frame.read(cx).progress().clone());
		cx.update(|cx| progress.read(cx).files_scroll.set_offset(point(px(0.), px(-250.))));
		cx.update_window(window, |_, window, cx| {
			window.refresh();
			window.render_frame(cx);
		})
		.unwrap();
		settle(&mut cx, window);
		click_in_sight(&mut cx, window, tab(SPAN));
		let files_head = ElementId::Name("txt:sidebar:heading".into());
		let mut path = Vec::new();
		for at in 0..60 {
			if Some(at) == back {
				click_in_sight(&mut cx, window, tab(PROB));
			}
			step_frame(&mut cx, window);
			path.push(f32::from(drawn_at(&mut cx, window, files_head.clone()).top()));
		}
		for pair in path.windows(2) {
			assert!((pair[1] - pair[0]).abs() <= most, "back at frame {back:?}, the Files head moves {:.1} points in a frame: {path:?}", pair[1] - pair[0]);
		}
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| progress.read(cx).files_scroll.offset().y), px(0.), "back at frame {back:?}, the lists did not come to their top");
	}
}

/// The Made head holds still on a switch between two spaces that made something, and as a second
/// switch goes on to one that made nothing it fades where it stands: no copy of it moves.
#[test]
fn the_made_head_holds_still_through_a_second_switch() {
	let two_made = |now: i64| {
		let mut snap = one_window_snapshot(now, 0, false, false);
		let made = snap.progress.get(PROB).cloned().expect("Probability's progress");
		snap.progress.insert(OS.into(), made);
		snap
	};
	let (mut cx, window, _frame) = window_of(1440., 1400., space(PROB), two_made);
	let head = |cx: &mut HeadlessAppContext| parts(cx, window, |name| name.ends_with(":made-head"));
	let still = head(&mut cx).first().map(|(_, at)| at.origin).expect("the Made head");
	click_in_sight(&mut cx, window, tab(OS));
	for at in 0..60 {
		if at == 10 {
			click_in_sight(&mut cx, window, tab(SPAN));
		}
		step_frame(&mut cx, window);
		let drawn = head(&mut cx);
		assert!(drawn.len() <= 1, "frame {at}: the Made head is drawn twice: {drawn:?}");
		assert!(drawn.iter().all(|(_, at)| (at.origin.x - still.x).abs() < px(0.5)), "frame {at}: the Made head moved sideways: {drawn:?}");
	}
}

/// Two spaces with no chats say so in the same words, which hold still on a switch between them.
#[test]
fn the_same_no_chats_line_holds_still() {
	let (_scratch, app) = silent_scratch_app();
	let make = |name: &str, deadline: &str| {
		let id = app.stores.spaces.create_space(&json!({ "name": name })).unwrap()["id"].as_str().unwrap().to_owned();
		app.stores.spaces.add_deadline(&id, &json!({ "name": deadline, "kind": "exam", "date": "2099-05-01" })).unwrap();
		id
	};
	let (alpha, beta) = (make("Alpha", "Midterm 1"), make("Beta", "Final"));
	let (mut cx, window, _frame) = open_live(app.clone(), 1440., space(&alpha));
	let empty = |cx: &mut HeadlessAppContext| parts(cx, window, |name| name.ends_with(":empty-chats"));
	// A space that lists nothing opens with its sidebar shut: the learner opens both.
	wait_until(&mut cx, window, "the tabs", |cx| cx.update_window(window, |_, window, _| window.try_find(tab(&beta)).is_some()).unwrap());
	for to in [&beta, &alpha] {
		click_in_sight(&mut cx, window, ctl("head", "sidebar"));
		wait_until(&mut cx, window, "the sidebar", |cx| !empty(cx).is_empty());
		click_in_sight(&mut cx, window, tab(to));
		settle(&mut cx, window);
	}
	wait_until(&mut cx, window, "the sidebar and the tabs", |cx| !empty(cx).is_empty());
	let still = empty(&mut cx)[0].1.origin;
	click_in_sight(&mut cx, window, tab(&beta));
	for at in 0..45 {
		step_frame(&mut cx, window);
		let drawn = empty(&mut cx);
		assert!(drawn.len() == 1 && (drawn[0].1.origin.x - still.x).abs() < px(0.5), "frame {at}: the no-chats line moved or was drawn twice: {drawn:?}");
	}
}

/// Back to the space left a moment after leaving it, mid-slide: its rows and large words turn
/// back from where they are drawn, so on no frame is a row, or the words, drawn twice.
#[test]
fn going_back_mid_slide_turns_the_rows_and_words_back() {
	let (mut cx, window, _frame) = window_at(1440., 900., space(PROB));
	click_in_sight(&mut cx, window, tab(OS));
	for at in 0..60 {
		if at == 6 {
			click_in_sight(&mut cx, window, tab(PROB));
		}
		step_frame(&mut cx, window);
		let mut drawn: Vec<String> = rows(&mut cx, window).iter().map(|(name, _)| thing(name).to_owned()).collect();
		drawn.sort();
		let twice: Vec<&String> = drawn.windows(2).filter(|pair| pair[0] == pair[1]).map(|pair| &pair[0]).collect();
		assert!(twice.is_empty(), "frame {at}: rows drawn twice: {twice:?}");
		let words = parts(&mut cx, window, |name| name.ends_with(":nearest-title"));
		assert!(words.len() <= 2, "frame {at}: the large words are drawn {} times: {words:?}", words.len());
	}
}

/// Every list's head in the sidebar stands as far over its first row, also Made's, which holds no
/// key: from the head's words to the row's top is one distance.
#[test]
fn every_head_of_the_sidebar_stands_as_far_over_its_rows() {
	let (mut cx, window, _frame) = window_at(1440., 1400., space(PROB));
	let mut room = |head: &'static str, row: &'static str| {
		let words = drawn_at(&mut cx, window, ElementId::Name(head.into()));
		let first = parts(&mut cx, window, |name| name.starts_with(row)).iter().map(|(_, at)| at.top()).reduce(Pixels::min);
		f32::from(first.unwrap_or_else(|| panic!("no {row} row")) - words.bottom())
	};
	let (chats, made) = (room("txt:sidebar:chats-head", "ctl:sidebar:chat-"), room("txt:sidebar:made-head", "ctl:sidebar:made-"));
	assert!((chats - made).abs() < 0.5, "Made stands {made} points over its rows, Chats {chats}");
}
