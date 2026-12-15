//! The "+" page, where the window is while no space is open: the sign-in card a learner may still
//! need, the chats in no space, and the closed spaces to reopen.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, ElementId, HeadlessAppContext};
use gs_base::clock;
use gs_json::json;

use super::reach::click_in_sight;
use super::screens_ask::{sample_models, unhealthy_setup};
use super::screens_journey::{open_live, silent_scratch_app, wait_until};
use super::{check_frame_rules, open, settle, views};
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::pages::ask::AskFixture;
use crate::pages::{Place, SpacePage};
use crate::records::Read;

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

fn words(page: &str, thing: &str) -> ElementId {
	ElementId::Name(format!("txt:{page}:{thing}").into())
}

/// The sign-in card a space's Ask box shows sits on the "+" page too, so a learner with no space
/// can still sign in.
#[test]
fn the_plus_page_shows_the_sign_in_card() {
	for width in [720., 1440.] {
		let (mut cx, window, frame) = open(width, |_| views::new_learner(), Place::NewSpace);
		cx.update(|cx| {
			let ask = frame.read(cx).ask_page().clone();
			ask.update(cx, |page, cx| page.set_fixture(AskFixture { models: sample_models(), health: unhealthy_setup() }, cx));
		});
		settle(&mut cx, window);
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, reg("study:setup-foot")), "the \"+\" page has no sign-in card while the teacher needs one at {width}");
		assert!(!shows(&mut cx, window, ctl("new-space", "unsorted-chats")), "Unsorted chats shows with no chat in no space at {width}");
		let breaches = check_frame_rules(&mut cx, window, Width::of(gpui_kit::px(width)));
		assert!(breaches.is_empty(), "the \"+\" page with the sign-in card at {width}: {breaches:?}");
		headless::save_picture(&mut cx, window, &format!("plus-page-sign-in-{width}"));
	}
}

/// A released learner whose chats are all in no space opens on the "+" page, and its Unsorted
/// chats key opens the same list as the Menu's row.
#[test]
fn a_folder_with_only_chats_in_no_space_opens_on_the_plus_page_with_unsorted_chats() {
	let (_scratch, app) = silent_scratch_app();
	let loose = app.stores.chats.create_chat("Logarithms", Some("study"), None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
	let other = app.stores.chats.create_chat("A question about limits", Some("chat"), None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
	let (mut cx, window, frame) = open_live(app.clone(), 1440., Place::NewSpace);
	let read = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).feed().read(cx).data().lessons.ready().is_some());
	wait_until(&mut cx, window, "the \"+\" page with the chats read", |cx| read(cx) && shows(cx, window, ctl("new-space", "add-space")));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::NewSpace, "with no space the window did not open on the \"+\" page");
	assert!(shows(&mut cx, window, ctl("new-space", "unsorted-chats")), "the \"+\" page has no Unsorted chats key while chats are in no space");
	let breaches = check_frame_rules(&mut cx, window, Width::Wide);
	assert!(breaches.is_empty(), "the \"+\" page with Unsorted chats: {breaches:?}");
	headless::save_picture(&mut cx, window, "plus-page-unsorted-chats-1440");

	click_in_sight(&mut cx, window, ctl("new-space", "unsorted-chats"));
	let row = |id: &str| ctl("search", &format!("lesson-{id}"));
	wait_until(&mut cx, window, "the Unsorted chats list", |cx| shows(cx, window, reg("sheet:search")) && shows(cx, window, row(&loose)) && shows(cx, window, row(&other)));
}

/// With every space closed, the "+" page does not say there is no space: it lists the closed ones
/// to reopen, at every width.
#[test]
fn the_plus_page_lists_the_closed_spaces_to_reopen() {
	let now = clock::now_ms();
	for width in [720., 1440.] {
		let every_space_closed = move |_| {
			let mut snap = views::with_data(now);
			if let Read::Ready(spaces) = &mut snap.spaces {
				spaces.iter_mut().for_each(|space| space.closed = true);
			}
			snap
		};
		let (mut cx, window, frame) = open(width, every_space_closed, Place::NewSpace);
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::NewSpace, "with every space closed the window left the \"+\" page at {width}");
		assert!(!shows(&mut cx, window, words("new-space", "line")), "the \"+\" page says there is no space yet while closed spaces exist at {width}");
		assert!(shows(&mut cx, window, ctl("new-space", "reopen-spc_prob")), "a closed space is not listed to reopen at {width}");
		let breaches = check_frame_rules(&mut cx, window, Width::of(gpui_kit::px(width)));
		assert!(breaches.is_empty(), "the \"+\" page with closed spaces at {width}: {breaches:?}");
		headless::save_picture(&mut cx, window, &format!("plus-page-closed-spaces-{width}"));
	}
}

/// A closed space's row on the "+" page reopens it and opens it, as the Menu's row does, and
/// the Move to a space dialog of a chat in no space says every space is closed, not that there is
/// none.
#[test]
fn a_closed_space_reopens_from_the_plus_page_and_the_move_dialog_says_it_is_closed() {
	let (_scratch, app) = silent_scratch_app();
	let space_id = app.stores.spaces.create_space(&json!({ "name": "Linear Algebra" })).unwrap()["id"].as_str().unwrap().to_owned();
	app.stores.spaces.update_space(&space_id, &json!({ "closed": true })).unwrap();
	let chat_id = app.stores.chats.create_chat("Logarithms", Some("study"), None, None, &[]).unwrap()["id"].as_str().unwrap().to_owned();
	let (mut cx, window, frame) = open_live(app.clone(), 1440., Place::SavedLesson(chat_id.into()));
	wait_until(&mut cx, window, "the unsorted chat's foot", |cx| shows(cx, window, ctl("lesson", "move-to-space")));
	click_in_sight(&mut cx, window, ctl("lesson", "move-to-space"));
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, words("move-lesson", "no-spaces")), "the Move dialog says there is no space while a closed one exists");
	assert!(shows(&mut cx, window, words("move-lesson", "all-closed")), "the Move dialog does not say every space is closed");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);

	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::NewSpace, cx)));
	let reopen = ctl("new-space", &format!("reopen-{space_id}"));
	wait_until(&mut cx, window, "the closed space's row", |cx| shows(cx, window, reopen.clone()));
	click_in_sight(&mut cx, window, reopen);
	let opened = Place::Space { id: space_id.clone().into(), page: SpacePage::Progress };
	wait_until(&mut cx, window, "the reopened space", |cx| cx.update(|cx| frame.read(cx).place()) == opened);
	assert!(!app.stores.spaces.get_space(&space_id).unwrap()["closed"].truthy(), "the space opened but stayed closed");
}

/// The "+" key makes a space with no name and the window goes to it with no dialog; left as it
/// was made it is removed, and one with a chat in it stays.
#[test]
fn the_plus_key_makes_a_space_to_type_in_and_an_untouched_one_goes_when_left() {
	let (_scratch, app) = silent_scratch_app();
	let algebra = app.stores.spaces.create_space(&json!({ "name": "Linear Algebra" })).unwrap()["id"].as_str().unwrap().to_owned();
	let (mut cx, window, frame) = open_live(app.clone(), 1440., Place::Space { id: algebra.clone().into(), page: SpacePage::Progress });
	let algebra_tab = ctl("nav", &format!("space-{algebra}"));
	wait_until(&mut cx, window, "the first space's tab", |cx| shows(cx, window, algebra_tab.clone()));
	let new_space = |app: &gs_services::App| app.stores.spaces.list_spaces().iter().find(|space| space["id"].as_str() != Some(&algebra)).map(|space| space["id"].str_or_empty().to_owned());
	let press_plus = |cx: &mut HeadlessAppContext| {
		click_in_sight(cx, window, ctl("nav", "add-space"));
		wait_until(cx, window, "the new space's page", |cx| new_space(&app).is_some_and(|id| cx.update(|cx| frame.read(cx).place()) == Place::Space { id: id.into(), page: SpacePage::Progress }));
		new_space(&app).unwrap()
	};

	let left = press_plus(&mut cx);
	assert!(!shows(&mut cx, window, reg("dialog:space-dialog")), "the \"+\" key opened a dialog");
	assert_eq!(app.stores.spaces.get_space(&left).unwrap()["name"].as_str(), Some("New space"));
	wait_until(&mut cx, window, "the new space's empty page", |cx| shows(cx, window, ctl("progress", "add-files")));
	headless::save_picture(&mut cx, window, "plus-new-space-1440");
	let typing = cx.update_window(window, |_, window, cx| frame.read(cx).ask_page().read(cx).field_focus(window, cx).0).unwrap();
	assert!(typing, "the new space's Ask box does not hold the keys");
	click_in_sight(&mut cx, window, algebra_tab.clone());
	wait_until(&mut cx, window, "the untouched new space to go", |_| app.stores.spaces.get_space(&left).is_none());

	let used = press_plus(&mut cx);
	gs_services::turns::lessons::create_chat(&app, "What is a vector space?", Some(&used)).unwrap().unwrap();
	click_in_sight(&mut cx, window, algebra_tab);
	wait_until(&mut cx, window, "the first space's page", |cx| cx.update(|cx| frame.read(cx).place()) == Place::Space { id: algebra.clone().into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	assert!(app.stores.spaces.get_space(&used).is_some(), "a new space with a chat in it was removed");
}
