//! A space's page (`SpacePage::Progress`) keys, pressed as a learner would: the lesson tile, the
//! nearest deadline and the rows under it, "2 more", Quick check, and the space's
//! sidebar with its chats, its files, Find, Esc and a press outside; and live
//! `try_again_reads_the_space_again`.

use std::sync::LazyLock;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, Entity, Focusable as _, HeadlessAppContext, SharedString, px, size};
use gs_base::config::Paths;
use gs_base::{clock, fsx, ids};
use gs_json::json;

use super::progress_views::{FULL, ON_A_PATH, SPARSE, many_deadlines, new_space, no_topics, progress_full};
use super::reach::click_in_sight;
use super::{HEIGHT, WIDE, label_of, open, place, settle, sidebar_shown, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::keymap::Back;
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::view_state::RightTab;
use crate::records::feed::Snapshot;
use crate::records::feed::tests::RUNTIME;


type Data = fn(i64) -> Snapshot;

fn progress(id: &str) -> Place {
	Place::Space { id: id.into(), page: SpacePage::Progress }
}

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

fn press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, thing: &str) {
	click_in_sight(cx, window, ctl("progress", thing));
	settle(cx, window);
}

fn lands(data: Data, space: &str, keys: &[(&str, Place)]) {
	for (thing, wanted) in keys {
		let (mut cx, window, frame) = open(WIDE, |_| data(clock::now_ms()), progress(space));
		settle(&mut cx, window);
		press(&mut cx, window, thing);
		assert_eq!(&place(&mut cx, &frame), wanted, "{thing} on {space}'s Space landing");
	}
}

#[test]
fn every_key_of_the_full_space_page_goes_where_it_says() {
	let space = |page| Place::Space { id: FULL.into(), page };
	lands(
		progress_full,
		FULL,
		&[
			("lesson", Place::SavedLesson("chat_trees".into())),
			("nearest", Place::Deadline("dl_mid".into())),
			("deadline-dl_quiz4", Place::Deadline("dl_quiz4".into())),
			("quick-check", space(SpacePage::Progress)),
		],
	);
}

#[test]
fn the_no_deadline_keys_go_where_they_say() {
	lands(views::no_deadlines, ON_A_PATH, &[("lesson", Place::SavedLesson("chat_new".into()))]);
}

/// A space that holds nothing shows only its one question over the Ask box: no keys between them,
/// no Add a folder in the bar, and its sidebar shut until the learner opens it.
#[test]
fn an_empty_space_shows_only_its_question_and_ask_box() {
	let (mut cx, window, _) = open(WIDE, |_| new_space(clock::now_ms()), progress(SPARSE));
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, ctl("head", "add-folder")), "an empty space shows Add a folder");
	assert!(!sidebar_shown(&mut cx, window), "an empty space opened its sidebar before any pick");
	assert!(shows(&mut cx, window, ctl("head", "sidebar")), "an empty space has no key to open its sidebar");
	headless::save_picture(&mut cx, window, "progress-empty-only-the-box-1500");
}

#[test]
fn more_than_four_deadlines_fold_behind_n_more_and_unfold_in_place() {
	let (mut cx, window, frame) = open(WIDE, |_| many_deadlines(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	let row = |id: &str| ctl("progress", &format!("deadline-{id}"));
	assert!(shows(&mut cx, window, row("dl_reading1")) && !shows(&mut cx, window, row("dl_reading2")), "three rows show under the nearest");
	press(&mut cx, window, "more-deadlines");
	assert!(shows(&mut cx, window, row("dl_reading2")) && shows(&mut cx, window, row("dl_reading3")), "2 more did not unfold the rest");
	assert_eq!(place(&mut cx, &frame), progress(FULL), "2 more left the space's page");
	press(&mut cx, window, "more-deadlines");
	assert!(!shows(&mut cx, window, row("dl_reading3")), "Show fewer did not fold them again");
}

/// The sidebar's Find field says "Find" on a space's page and beside a chat of the space, and no
/// frame of the trip between them leaves its well without its words: the sidebar stays through it.
#[test]
fn the_find_field_keeps_its_words_from_a_spaces_page_to_a_chat() {
	let (mut cx, window, frame) = open(WIDE, |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	// The words the Find well shows and its field is called aloud by, while it is drawn.
	let says = |cx: &mut HeadlessAppContext| {
		cx.update_window(window, |_, window, _| {
			let inside: Vec<_> = window.elements().into_iter().filter(|el| el.path().contains(&reg("sidebar:find"))).collect();
			let shown = inside.iter().any(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.ends_with(":find-words")));
			let label = inside.iter().find_map(|el| el.label().map(ToOwned::to_owned));
			(!inside.is_empty()).then_some((shown, label))
		})
		.unwrap()
	};
	assert_eq!(says(&mut cx), Some((true, Some("Find".to_owned()))), "the sidebar's Find field finds chats and files");
	cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::SavedLesson("chat_trees".into()), cx)));
	for frame in 0..20 {
		cx.background_executor.advance_clock(Duration::from_millis(30));
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let said = says(&mut cx);
		assert!(said.as_ref().is_some_and(|(shown, _)| *shown), "frame {frame}: the Find well was gone or showed no words: {said:?}");
	}
	settle(&mut cx, window);
	assert_eq!(says(&mut cx), Some((true, Some("Find".to_owned()))), "beside a chat the Find field is the same one");
}

#[test]
fn the_sidebar_lists_every_chat_and_opens_one() {
	let (mut cx, window, frame) = open(WIDE, |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	assert!(sidebar_shown(&mut cx, window), "the sidebar stands beside a wide space's page");
	assert!(shows(&mut cx, window, ctl("sidebar", "all-sessions")), "the sidebar's Show all row is missing");
	assert!(!shows(&mut cx, window, ctl("sidebar", "chat-chat_old10")), "older chat should be folded at rest");
	click_in_sight(&mut cx, window, ctl("sidebar", "all-sessions"));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("sidebar", "chat-chat_old10")), "Show all did not unfold the chats");
	click_in_sight(&mut cx, window, ctl("sidebar", "chat-chat_a"));
	settle(&mut cx, window);
	assert_eq!(place(&mut cx, &frame), Place::SavedLesson("chat_a".into()), "a chat in the sidebar did not open");
	assert!(sidebar_shown(&mut cx, window), "the sidebar stays beside the chat it opened");
	let said = ["chat_a", "chat_old10"].map(|chat| label_of(&mut cx, window, ctl("sidebar", &format!("chat-{chat}"))).is_some_and(|name| name.ends_with(", open")));
	assert_eq!(said, [true, false], "the open chat's row does not say that it is the one open");
}

/// One way to close the sidebar.
type Close = fn(&mut HeadlessAppContext, AnyWindowHandle);

/// In a window too narrow to hold it beside the page, the sidebar lies over the page.
const NARROW: f32 = 900.;

#[test]
fn the_sidebar_over_a_narrow_page_closes_by_its_key_by_esc_and_by_a_press_outside() {
	let (mut cx, window, frame) = open(NARROW, |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	assert!(!sidebar_shown(&mut cx, window), "over a narrow page the sidebar starts closed");
	let key: Close = |cx, window| cx.update_window(window, |_, window, cx| window.click(ctl("head", "sidebar"), cx)).unwrap();
	let closes: [(&str, Close); 3] = [
		("its key", key),
		("Esc", |cx, window| cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap()),
		// The lesson tile stands outside the sidebar: the press closes the sidebar and opens nothing.
		("a press outside", |cx, window| cx.update_window(window, |_, window, cx| window.click(ctl("progress", "lesson"), cx)).unwrap()),
	];
	for (how, close) in closes {
		key(&mut cx, window);
		settle(&mut cx, window);
		assert!(sidebar_shown(&mut cx, window), "the sidebar did not open before {how}");
		close(&mut cx, window);
		settle(&mut cx, window);
		assert!(!sidebar_shown(&mut cx, window), "{how} did not close the sidebar");
		assert_eq!(place(&mut cx, &frame), progress(FULL), "{how} left the space's page");
	}
}

#[test]
fn a_chat_pressed_in_the_sidebar_over_a_narrow_page_opens_and_closes_the_sidebar() {
	let (mut cx, window, frame) = open(NARROW, |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("head", "sidebar"), cx)).unwrap();
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("sidebar", "chat-chat_a"));
	settle(&mut cx, window);
	assert_eq!(place(&mut cx, &frame), Place::SavedLesson("chat_a".into()), "a chat in the sidebar did not open");
	assert!(!sidebar_shown(&mut cx, window), "picking a chat did not close the sidebar over the page");
}

#[test]
fn back_closes_the_sidebar_over_a_narrow_page() {
	let (mut cx, window, frame) = open(NARROW, |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	for key in ["secondary-g", "secondary-b"] {
		cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(&mut cx, window);
	}
	assert!(sidebar_shown(&mut cx, window), "the sidebar did not open over the Graph");
	cx.update_window(window, |_, window, cx| window.dispatch_action(Box::new(Back), cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(place(&mut cx, &frame), progress(FULL), "Back did not go to the space's page");
	assert!(!sidebar_shown(&mut cx, window), "Back left the sidebar over the page");
}

/// The Files head in the sidebar holds its Add files key with room above and below it, on a space
/// with files and on one with none.
#[test]
fn files_head_holds_its_add_key_with_room() {
	let spaces: [(Data, &str); 2] = [(progress_full, FULL), (no_topics, SPARSE)];
	for (data, space) in spaces {
		let (mut cx, window, _frame) = open(WIDE, move |_| data(clock::now_ms()), progress(space));
		settle(&mut cx, window);
		super::show_sidebar(&mut cx, window);
		let (head, add) = cx.update_window(window, |_, window, _| (window.find(reg("sidebar:head")).bounds(), window.find(ctl("sidebar", "add")).bounds())).unwrap();
		assert!(add.top() >= head.top() + px(4.) && add.bottom() <= head.bottom() - px(4.), "{space}: the Add files key {add:?} is not inside the Files head {head:?} with room");
	}
}

#[test]
fn a_file_pressed_in_the_sidebar_opens_in_a_pane_beside_the_page() {
	let (mut cx, window, frame) = open(WIDE, |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	let file = cx.update(|cx| frame.read(cx).feed().read(cx).data().progress.get(FULL).and_then(|read| read.ready()).and_then(|p| p.space_files.first().map(|f| f.id.clone())));
	let file = file.expect("the full space has files");
	click_in_sight(&mut cx, window, ctl("sidebar", &format!("file-{file}")));
	settle(&mut cx, window);
	assert!(sidebar_shown(&mut cx, window), "the sidebar beside the page stays when a file opens");
	assert!(shows(&mut cx, window, ElementId::Name("reg:ow-file:view".into())), "the file did not open in the pane");
	assert_eq!(place(&mut cx, &frame), progress(FULL), "pressing a file left the space's page");
}

#[test]
fn the_file_pane_shows_only_while_the_spaces_file_tab_is_the_one_shown() {
	let (mut cx, window, frame) = open(WIDE, |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	let file = cx.update(|cx| frame.read(cx).feed().read(cx).data().progress.get(FULL).and_then(|read| read.ready()).and_then(|p| p.space_files.first().map(|f| f.id.clone())));
	click_in_sight(&mut cx, window, ctl("sidebar", &format!("file-{}", file.expect("the full space has files"))));
	settle(&mut cx, window);
	let pane = || ElementId::Name("reg:ow-file:view".into());
	assert!(shows(&mut cx, window, pane()), "the file did not open in the pane");
	// Beside a chat of the space the learner shows Deadlines in the right column instead.
	cx.update(|cx| frame.update(cx, |f, cx| f.select_right_tab(FULL.into(), RightTab::Deadlines, cx)));
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, pane()), "the space's page showed a file its right column no longer shows");
	cx.update(|cx| frame.update(cx, |f, cx| f.select_right_tab(FULL.into(), RightTab::File, cx)));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, pane()), "the file did not come back with its tab");
	// With no plan, a Plan tab shows the file beside a chat, and here the same.
	cx.update(|cx| frame.update(cx, |f, cx| f.select_right_tab(FULL.into(), RightTab::Plan, cx)));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, pane()), "the page and the column beside a chat disagree on a Plan tab with no plan");
}

#[test]
fn command_f_opens_the_sidebar_with_its_find_field_focused() {
	for width in [WIDE, NARROW] {
		let (mut cx, window, frame) = open(width, |_| progress_full(clock::now_ms()), progress(FULL));
		settle(&mut cx, window);
		// Closed first where it starts open, so the key has a sidebar to open.
		if sidebar_shown(&mut cx, window) {
			cx.update_window(window, |_, window, cx| window.press("secondary-b", cx)).unwrap();
			settle(&mut cx, window);
		}
		assert!(!sidebar_shown(&mut cx, window), "⌘B did not close the sidebar at {width}");
		cx.update_window(window, |_, window, cx| window.press("secondary-f", cx)).unwrap();
		settle(&mut cx, window);
		assert!(sidebar_shown(&mut cx, window), "⌘F did not open the sidebar at {width}");
		let focused = cx.update_window(window, |_, window, cx| frame.read(cx).progress().read(cx).find.read(cx).focus_handle(cx).is_focused(window)).unwrap();
		assert!(focused, "⌘F did not put the keyboard in the sidebar's Find field at {width}");
	}
}

/// A space that could not be read may draw no Find field, and the keys still do their work.
#[test]
fn command_f_on_a_space_that_could_not_be_read_keeps_the_keys_working() {
	let unread = |_| {
		let mut data = progress_full(clock::now_ms());
		data.progress.insert(SPARSE.into(), Read::Failed("The space could not be read.".into()));
		data
	};
	let (mut cx, window, frame) = open(WIDE, unread, progress(SPARSE));
	settle(&mut cx, window);
	for key in ["secondary-f", "secondary-,"] {
		cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(&mut cx, window);
	}
	assert_eq!(place(&mut cx, &frame), Place::Settings, "Open Settings did nothing after ⌘F");
}

/// The Find field leaves the screen with the keys in it, and the page takes them back.
#[test]
fn the_sidebars_key_opens_it_again_after_closing_it_over_its_find_field() {
	let (mut cx, window, _frame) = open(WIDE, |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	for (key, shown) in [("secondary-f", true), ("secondary-b", false), ("secondary-b", true)] {
		cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(&mut cx, window);
		assert_eq!(sidebar_shown(&mut cx, window), shown, "the sidebar after {key}");
	}
}

#[test]
fn quick_check_button_opens_inline_quick_check_in_space() {
	let (mut cx, window, frame) = open(WIDE, |_| progress_full(clock::now_ms()), progress(FULL));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("progress", "quick-check")), "Quick check button missing when due_reviews > 0");
	press(&mut cx, window, "quick-check");
	assert_eq!(place(&mut cx, &frame), progress(FULL), "Quick check button should keep Space open");
	assert!(cx.update(|cx| frame.read(cx).ask_page().read(cx).quick_check.open), "Quick check card did not open");
}

/// Runs the app until `done` holds for the feed, which the services answer from their own threads.
fn until(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, what: &str, done: impl Fn(&Snapshot) -> bool) {
	for _ in 0..500 {
		cx.run_until_parked();
		if cx.update(|cx| done(frame.read(cx).feed().read(cx).data())) {
			return;
		}
		std::thread::sleep(Duration::from_millis(10));
	}
	panic!("waited 5 s for {what}");
}

#[test]
fn try_again_reads_the_space_again() {
	let made = std::env::temp_dir().join(format!("gs-app-{}", ids::uuid()));
	for folder in ["data", "home", "tmp"] {
		std::fs::create_dir_all(made.join(folder)).unwrap();
	}
	let root = std::fs::canonicalize(&made).unwrap();
	LazyLock::force(&RUNTIME);
	let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
	let space = app.stores.spaces.create_space(&json!({ "name": "Calculus" })).unwrap();
	let id = SharedString::from(space["id"].str_or_empty().to_owned());
	// A graph stamped by a newer build refuses every read, until the stamp goes.
	let stamp = root.join("data/spaces").join(&*id).join("graph/format.json");
	fsx::write_text_atomic(&stamp, r#"{ "version": 9999 }"#).unwrap();
	let mut cx = headless::context();
	cx.allow_parking();
	let place = progress(&id);
	let (window, frame) = headless::open(&mut cx, size(px(WIDE), px(HEIGHT)), |window, cx| {
		cx.new(|cx| {
			let mut frame = Frame::new(app, window, cx);
			frame.open_at(place, cx);
			frame
		})
	});
	until(&mut cx, &frame, "the space's progress to fail", |data| matches!(data.progress.get(&id), Some(Read::Failed(_))));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("progress", "page-failed-retry")), "the failed page offers Try again");
	std::fs::remove_file(&stamp).unwrap();
	press(&mut cx, window, "page-failed-retry");
	until(&mut cx, &frame, "the space's progress to be read again", |data| data.progress.get(&id).is_some_and(|read| read.ready().is_some()));
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, ctl("progress", "page-failed-retry")), "the failed line is gone");
	assert!(shows(&mut cx, window, ElementId::Name("txt:progress:question".into())), "the empty space's page is drawn");
	std::fs::remove_dir_all(&root).unwrap();
}
