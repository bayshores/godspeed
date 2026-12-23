//! New spaces: the "+" key and a window with no open space each make a space to type in at once,
//! and an empty space that is the only open one offers the closed spaces and the chats in no space.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, Pixels, SharedString, px};
use gs_base::clock;
use gs_base::time::iso;
use gs_json::json;

use super::progress_views::{self, SPARSE};
use super::hover_contrast::hover_at;
use super::reach::click_in_sight;
use super::screens_journey::{open_live, silent_scratch_app, wait_until};
use super::{check_frame_rules, open, settle, sidebar_shown};
use crate::derive::search::LessonSummary;
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::spaces::Space;

/// Closed spaces whose names are longer than a key has room for at 640.
const LONG_NAMES: [&str; 3] = [
	"Introduction to Probability and Statistics for Engineers",
	"Organic Chemistry II with the Thursday laboratory section",
	"Introduction to Psychology: Memory, Learning and Cognition",
];

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

fn words(page: &str, thing: &str) -> ElementId {
	ElementId::Name(format!("txt:{page}:{thing}").into())
}

/// An empty space's one question.
fn question() -> ElementId {
	ElementId::Name("txt:progress:question".into())
}

/// The one space in `app` that is not `other`.
fn made_space(app: &gs_services::App, other: Option<&str>) -> Option<String> {
	app.stores.spaces.list_spaces().iter().find(|space| space["id"].as_str() != other && !space["closed"].truthy()).map(|space| space["id"].str_or_empty().to_owned())
}

/// Waits until the window shows the page of a new space it made, and gives its id.
fn wait_for_made_space(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, app: &gs_services::App, other: Option<&str>) -> String {
	wait_until(cx, window, "the new space's page", |cx| {
		made_space(app, other).is_some_and(|id| cx.update(|cx| frame.read(cx).place()) == Place::Space { id: id.into(), page: SpacePage::Progress })
	});
	wait_until(cx, window, "the new space's question", |cx| shows(cx, window, question()));
	made_space(app, other).unwrap()
}

fn typing(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) -> bool {
	cx.update_window(window, |_, window, cx| frame.read(cx).ask_page().read(cx).field_focus(window, cx).0).unwrap()
}

/// A window with no space makes one by itself and puts the keys in its Ask box: no page waits with
/// only a key to add a space. The new space shows only its question and Ask box, at every width.
#[test]
fn a_window_with_no_space_makes_one_to_type_in() {
	for (width, shape) in [(720., Width::Narrow), (1440., Width::Wide)] {
		let (_scratch, app) = silent_scratch_app();
		let (mut cx, window, frame) = open_live(app.clone(), width, Place::NewSpace);
		let made = wait_for_made_space(&mut cx, window, &frame, &app, None);
		assert_eq!(app.stores.spaces.get_space(&made).unwrap()["unnamed"].as_bool(), Some(true), "the made space has a name nobody gave it at {width}");
		assert!(typing(&mut cx, window, &frame), "the made space's Ask box does not hold the keys at {width}");
		assert!(!sidebar_shown(&mut cx, window), "the made space opened its sidebar at {width}");
		settle(&mut cx, window);
		let breaches = check_frame_rules(&mut cx, window, shape);
		assert!(breaches.is_empty(), "the space a window with no space made at {width}: {breaches:?}");
		headless::save_picture(&mut cx, window, &format!("plus-no-space-made-{width}"));
	}
}

/// An empty space's box has no Send and keeps no room for it: the model key ends the row. A word
/// typed brings Send in, lit, at the row's end, and the model key slides aside for it.
#[test]
fn a_word_typed_brings_send_in_and_the_model_key_slides_aside() {
	let (_scratch, app) = silent_scratch_app();
	let (mut cx, window, frame) = open_live(app.clone(), 1440., Place::NewSpace);
	wait_for_made_space(&mut cx, window, &frame, &app, None);
	settle(&mut cx, window);
	let model = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.find(ctl("study", "model")).bounds()).unwrap();
	let before = model(&mut cx);
	assert!(!shows(&mut cx, window, ctl("study", "ask")), "an empty box shows Send");
	headless::save_picture(&mut cx, window, "plus-box-empty-1440");
	cx.update_window(window, |_, window, cx| window.input("A test on Friday", cx)).unwrap();
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("study", "ask")), "words typed did not bring Send in");
	let (after, send) = (model(&mut cx), cx.update_window(window, |_, window, _| window.find(ctl("study", "ask")).bounds()).unwrap());
	assert!((send.right() - before.right()).abs() <= px(1.), "the empty box kept room for Send: the model key ended at {:?}, Send ends at {:?}", before.right(), send.right());
	assert!(after.right() < send.left(), "the model key did not slide aside for Send: {after:?} beside {send:?}");
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "the box with words: {breaches:?}");
	headless::save_picture(&mut cx, window, "plus-box-typed-1440");
}

/// The typing hint draws its words exactly where, and as, the field draws its own hint.
#[test]
fn the_typing_hint_draws_as_the_fields_own_hint() {
	let (_scratch, app) = silent_scratch_app();
	let (mut cx, window, frame) = open_live(app.clone(), 1440., Place::NewSpace);
	wait_for_made_space(&mut cx, window, &frame, &app, None);
	settle(&mut cx, window);
	let writing = cx.update(|cx| frame.read(cx).ask_page().read(cx).writing().clone());
	// Drawn twice with the clock held, so the box's own typing does not move on between them.
	let shot = |cx: &mut HeadlessAppContext, typed: Option<&str>| {
		cx.update(|cx| {
			writing.update(cx, |box_, cx| {
				box_.set_state("A new langu".into(), true, cx);
				box_.set_typed(typed.map(SharedString::from), cx);
			})
		});
		for _ in 0..2 {
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		}
		let well = cx.update_window(window, |_, window, _| window.find(reg("study:writing")).bounds()).unwrap();
		let picture = headless::picture(cx, window, "plus-typing-hint-1440");
		let at = |value: Pixels| (f32::from(value) * picture.scale) as u32;
		image::imageops::crop_imm(&picture.image, at(well.left()), at(well.top()), at(well.size.width), at(well.size.height)).to_image()
	};
	let own = shot(&mut cx, None);
	let typed = shot(&mut cx, Some("A new langu"));
	let differ = own.pixels().zip(typed.pixels()).filter(|(a, b)| a != b).count();
	assert_eq!(differ, 0, "the typing hint is not drawn as the field's own hint: {differ} pixels differ");
}

/// With every space closed, the space the window makes offers each closed space to reopen and the
/// chats in no space under its Ask box. Unsorted chats opens their list, and a reopened space opens
/// while the untouched new space goes.
#[test]
fn with_every_space_closed_the_made_space_offers_to_reopen_them_and_the_unsorted_chats() {
	let (_scratch, app) = silent_scratch_app();
	let algebra = app.stores.spaces.create_space(&json!({ "name": "Linear Algebra" })).unwrap()["id"].as_str().unwrap().to_owned();
	app.stores.spaces.update_space(&algebra, &json!({ "closed": true })).unwrap();
	let loose = app.stores.chats.create_chat("Logarithms", Some("study"), None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
	let (mut cx, window, frame) = open_live(app.clone(), 1440., Place::NewSpace);
	let made = wait_for_made_space(&mut cx, window, &frame, &app, Some(&algebra));
	let reopen = ctl("progress", &format!("reopen-{algebra}"));
	wait_until(&mut cx, window, "the keys under the Ask box", |cx| shows(cx, window, reopen.clone()) && shows(cx, window, ctl("progress", "unsorted-chats")));
	settle(&mut cx, window);
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "the made space with keys under its Ask box: {breaches:?}");
	headless::save_picture(&mut cx, window, "plus-all-closed-starts-1440");

	click_in_sight(&mut cx, window, ctl("progress", "unsorted-chats"));
	let row = ctl("search", &format!("lesson-{loose}"));
	wait_until(&mut cx, window, "the Unsorted chats list", |cx| shows(cx, window, reg("sheet:search")) && shows(cx, window, row.clone()));
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);

	click_in_sight(&mut cx, window, reopen);
	let opened = Place::Space { id: algebra.clone().into(), page: SpacePage::Progress };
	wait_until(&mut cx, window, "the reopened space", |cx| cx.update(|cx| frame.read(cx).place()) == opened);
	assert!(!app.stores.spaces.get_space(&algebra).unwrap()["closed"].truthy(), "the space opened but stayed closed");
	wait_until(&mut cx, window, "the untouched new space to go", |_| app.stores.spaces.get_space(&made).is_none());
}

/// An empty space beside three closed spaces under long names and a chat in no space, at 640 and
/// 1100 wide: each name is cut on its Reopen key, and nothing leaves the window or overlaps.
#[test]
fn long_closed_space_names_fit_under_the_ask_box() {
	let now = clock::now_ms();
	let data = move |_| {
		let mut snap = progress_views::new_space(now);
		let closed = |(at, name): (usize, &&str)| Space::from_summary(&json!({ "id": format!("spc_old_{at}"), "name": *name, "color": at + 1, "closed": true }));
		if let Read::Ready(spaces) = &mut snap.spaces {
			spaces.retain(|space| space.id.as_ref() == SPARSE);
			spaces.extend(LONG_NAMES.iter().enumerate().map(closed));
		}
		if let Read::Ready(chats) = &mut snap.lessons {
			chats.push(LessonSummary { id: "chat_loose".into(), title: "Logarithms".into(), space_id: None, updated_at: iso(now).into(), folder: None });
		}
		snap
	};
	for width in [640., 1100.] {
		let (mut cx, window, _) = open(width, data, Place::Space { id: SPARSE.into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, ctl("progress", "reopen-spc_old_0")) && shows(&mut cx, window, ctl("progress", "unsorted-chats")), "the keys under the Ask box at {width}");
		let breaches = check_frame_rules(&mut cx, window, Width::of(px(width)));
		assert!(breaches.is_empty(), "long closed names under the Ask box at {width}: {breaches:?}");
		headless::save_picture(&mut cx, window, &format!("plus-long-closed-names-{width}"));
	}
}

/// The Move to a space dialog of a chat in no space says every space is closed, not that there is
/// none, and where to reopen one.
#[test]
fn the_move_dialog_says_every_space_is_closed() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = app.stores.spaces.create_space(&json!({ "name": "Linear Algebra" })).unwrap()["id"].as_str().unwrap().to_owned();
	app.stores.spaces.update_space(&space_id, &json!({ "closed": true })).unwrap();
	let chat_id = app.stores.chats.create_chat("Logarithms", Some("study"), None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
	let (mut cx, window, _frame) = open_live(app.clone(), 1440., Place::SavedLesson(chat_id.into()));
	wait_until(&mut cx, window, "the unsorted chat's foot", |cx| shows(cx, window, ctl("lesson", "move-to-space")));
	click_in_sight(&mut cx, window, ctl("lesson", "move-to-space"));
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, words("move-lesson", "no-spaces")), "the Move dialog says there is no space while a closed one exists");
	assert!(shows(&mut cx, window, words("move-lesson", "all-closed")), "the Move dialog does not say every space is closed");
}

/// The "+" key makes a space with no name and the window goes to it with no dialog; left as it
/// was made it is removed, and one with a chat in it stays. A space with another open beside it
/// offers nothing under its Ask box.
#[test]
fn the_plus_key_makes_a_space_to_type_in_and_an_untouched_one_goes_when_left() {
	let (_scratch, app) = silent_scratch_app();
	let algebra = app.stores.spaces.create_space(&json!({ "name": "Linear Algebra" })).unwrap()["id"].as_str().unwrap().to_owned();
	let (mut cx, window, frame) = open_live(app.clone(), 1440., Place::Space { id: algebra.clone().into(), page: SpacePage::Progress });
	let algebra_tab = ctl("nav", &format!("space-{algebra}"));
	wait_until(&mut cx, window, "the first space's tab", |cx| shows(cx, window, algebra_tab.clone()));
	let press_plus = |cx: &mut HeadlessAppContext| {
		click_in_sight(cx, window, ctl("nav", "add-space"));
		wait_for_made_space(cx, window, &frame, &app, Some(&algebra))
	};

	let left = press_plus(&mut cx);
	assert!(!shows(&mut cx, window, reg("dialog:space-dialog")), "the \"+\" key opened a dialog");
	assert_eq!(app.stores.spaces.get_space(&left).unwrap()["name"].as_str(), Some("New space"));
	assert!(!shows(&mut cx, window, reg("progress:starts")), "a new space beside an open one offers keys under its Ask box");
	headless::save_picture(&mut cx, window, "plus-new-space-1440");
	assert!(typing(&mut cx, window, &frame), "the new space's Ask box does not hold the keys");
	click_in_sight(&mut cx, window, algebra_tab.clone());
	wait_until(&mut cx, window, "the untouched new space to go", |_| app.stores.spaces.get_space(&left).is_none());

	let used = press_plus(&mut cx);
	gs_services::turns::lessons::create_chat(&app, "What is a vector space?", Some(&used)).unwrap().unwrap();
	click_in_sight(&mut cx, window, algebra_tab);
	wait_until(&mut cx, window, "the first space's page", |cx| cx.update(|cx| frame.read(cx).place()) == Place::Space { id: algebra.clone().into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	assert!(app.stores.spaces.get_space(&used).is_some(), "a new space with a chat in it was removed");
}

/// The "+" key moves aside for the tab of the space it makes. A tip that waits or shows as it does
/// goes with it: with the pointer still, none stays up under the new tab, naming a key that is no
/// longer there.
#[test]
fn no_tip_of_the_plus_key_stays_under_the_tab_that_took_its_place() {
	let (_scratch, app) = silent_scratch_app();
	let algebra = app.stores.spaces.create_space(&json!({ "name": "Linear Algebra" })).unwrap()["id"].as_str().unwrap().to_owned();
	let (mut cx, window, frame) = open_live(app.clone(), 1440., Place::Space { id: algebra.clone().into(), page: SpacePage::Progress });
	let plus = ctl("nav", "add-space");
	// The key stands after the tabs, so it moves as the first one comes.
	let algebra_tab = ctl("nav", &format!("space-{algebra}"));
	wait_until(&mut cx, window, "the first space's tab", |cx| shows(cx, window, algebra_tab.clone()));
	let tip = ElementId::Name("bar-tip:card".into());
	let at = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.find(plus.clone()).bounds()).unwrap();
	let pointer = at(&mut cx).center();
	hover_at(&mut cx, window, pointer);
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, tip.clone()), "the \"+\" key shows no tip");

	click_in_sight(&mut cx, window, plus.clone());
	// A hand moves a little after a press, which asks for the tip again.
	hover_at(&mut cx, window, pointer + gpui_kit::point(px(1.), px(0.)));
	wait_for_made_space(&mut cx, window, &frame, &app, Some(&algebra));
	settle(&mut cx, window);
	assert!(!at(&mut cx).contains(&pointer), "the \"+\" key did not move aside");
	assert!(!shows(&mut cx, window, tip), "the tip of the \"+\" key stayed under the new tab");
}

/// How far `send`'s look has come from `from` toward `to`: 0 for `from` itself, then each of
/// `shots`, up to 1, by the mean brightness of its room.
fn shares(shots: &[headless::Picture], from: &headless::Picture, to: &headless::Picture, send: gpui_kit::Bounds<Pixels>) -> Vec<f64> {
	let mean = |shot: &headless::Picture| {
		let at = |value: Pixels| (f32::from(value) * shot.scale) as u32;
		let (left, top, right, bottom) = (at(send.left()), at(send.top()), at(send.right()), at(send.bottom()));
		let sum: f64 = (top..bottom).flat_map(|y| (left..right).map(move |x| (x, y))).map(|(x, y)| shot.image.get_pixel(x, y).0[..3].iter().map(|&c| f64::from(c)).sum::<f64>()).sum();
		sum / f64::from((right - left) * (bottom - top))
	};
	let (start, end) = (mean(from), mean(to));
	// The look before the change starts the line, so a jump on the first frame counts too.
	std::iter::once(0.).chain(shots.iter().map(|shot| (mean(shot) - start) / (end - start))).collect()
}

/// The frames of the next `count` at 120 a second, each drawn.
fn film(cx: &mut HeadlessAppContext, window: AnyWindowHandle, count: usize) -> Vec<headless::Picture> {
	(0..count)
		.map(|_| {
			super::step_frame(cx, window);
			headless::picture(cx, window, "plus-send-frame")
		})
		.collect()
}

/// Send fades in as the first letter is typed, once its room is nearly open, and out as the box is
/// cleared, evenly: no frame at 120 a second moves its look by more than a tenth, and it is whole
/// within half a second.
/// The model key slides over to make Send's room, so the look is read from the model key's place
/// with Send there to Send's end, which holds the model key all the way and changes only by Send.
#[test]
fn send_fades_in_and_out_evenly() {
	let (_scratch, app) = silent_scratch_app();
	let (mut cx, window, frame) = open_live(app.clone(), 1440., Place::NewSpace);
	wait_for_made_space(&mut cx, window, &frame, &app, None);
	settle(&mut cx, window);
	let empty = headless::picture(&mut cx, window, "plus-send-empty");
	cx.update_window(window, |_, window, cx| window.input("A", cx)).unwrap();
	let coming = film(&mut cx, window, 60);
	settle(&mut cx, window);
	let send = cx
		.update_window(window, |_, window, _| {
			let (model, send) = (window.find(ctl("study", "model")).bounds(), window.find(ctl("study", "ask")).bounds());
			gpui_kit::Bounds::from_corners(gpui_kit::point(model.left(), send.top().min(model.top())), gpui_kit::point(send.right(), send.bottom().max(model.bottom())))
		})
		.unwrap();
	let whole = headless::picture(&mut cx, window, "plus-send-whole");
	cx.update_window(window, |_, window, cx| window.press("backspace", cx)).unwrap();
	let going = film(&mut cx, window, 60);
	for (name, shots, from, to) in [("in", &coming, &empty, &whole), ("out", &going, &whole, &empty)] {
		let line = shares(shots, from, to, send);
		let step = line.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0., f64::max);
		assert!(step <= 0.1, "Send fading {name} moves {step:.2} of its look in one frame: {line:.2?}");
		assert!(line.last().is_some_and(|last| (last - 1.).abs() < 0.02), "Send fading {name} is not done in half a second: {line:.2?}");
	}
}

/// How many of the space page's words are drawn.
fn page_words(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> usize {
	cx.update_window(window, |_, window, _| {
		let words = |name: &str| name.starts_with("txt:progress") || name.starts_with("cut:progress");
		window.elements().iter().filter(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if words(name))).count()
	})
	.unwrap()
}

/// A space the "+" key makes comes in whole: the list of spaces names it a moment before its page
/// is read, and the window waits for the page, so on no frame between the press and the new page is
/// the page without its words. A frame is drawn after every step of the work.
#[test]
fn a_new_space_from_the_plus_key_comes_in_with_no_empty_frame() {
	let (_scratch, app) = silent_scratch_app();
	let algebra = app.stores.spaces.create_space(&json!({ "name": "Linear Algebra" })).unwrap()["id"].as_str().unwrap().to_owned();
	app.stores.spaces.add_deadline(&algebra, &json!({ "name": "Midterm 1", "kind": "exam", "date": "2099-05-01" })).unwrap();
	let (mut cx, window, frame) = open_live(app.clone(), 1440., Place::Space { id: algebra.clone().into(), page: SpacePage::Progress });
	wait_until(&mut cx, window, "the first space's tab", |cx| shows(cx, window, ctl("nav", &format!("space-{algebra}"))));
	click_in_sight(&mut cx, window, ctl("nav", "add-space"));
	let arrived = |cx: &mut HeadlessAppContext| made_space(&app, Some(&algebra)).is_some_and(|id| cx.update(|cx| frame.read(cx).place()) == Place::Space { id: id.into(), page: SpacePage::Progress });
	let mut step = 0;
	while !(arrived(&mut cx) && shows(&mut cx, window, question())) {
		assert!(step < 5000, "the new space's page never came");
		if !cx.background_executor.tick() {
			cx.background_executor.advance_clock(std::time::Duration::from_micros(8333));
		}
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		assert!(page_words(&mut cx, window) > 0, "step {step}: the space page was drawn with none of its words");
		step += 1;
	}
}
