//! Search under the top bar's magnifier: what it finds and opens, the keys and the pointer on its
//! one lit row, its layout in short and long windows with short and long lists, and its drop,
//! leave and recede.

use std::time::{Duration, Instant};

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, FocusHandle, HeadlessAppContext, MouseMoveEvent, Pixels, PlatformInput, point, px, size};
use gs_base::clock;

use super::motion::{check_stages, draw};
use super::{SHEET_SIZES, check_sheet, click_and_settle, frames_asked_at_rest, hide_sidebar, open, open_in, sample_pixel, settle, tab_order, views};
use crate::derive::search::{LessonSummary, search_groups};
use crate::headless;
use crate::kit::words::{Role, bar_width_of};
use crate::kit::{ctl, reg, search};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::spaces::Space;

/// A chat title of 200 characters, cut at its row's end.
const LONG_TITLE: &str = "Conditional probability, Bayes' rule and the base rate fallacy, worked through with medical tests, spam filters, courtroom evidence and the Monty Hall problem until every step of each one reads clearly";

fn press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: &str) {
	cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
}

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

fn bounds(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> Bounds<Pixels> {
	cx.update_window(window, |_, window, _| window.find(id).bounds()).unwrap()
}

fn focused_handle(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Option<FocusHandle> {
	cx.update_window(window, |_, window, cx| window.focused(cx)).unwrap()
}

fn row(id: &str) -> ElementId {
	ctl("search", &format!("lesson-{id}"))
}

/// `views::with_data` with `count` more chats in Probability, the first with a 200-character title.
pub(super) fn with_chats(count: usize) -> impl FnOnce(Instant) -> Snapshot {
	move |_| {
		let mut snap = views::with_data(clock::now_ms());
		if let Read::Ready(lessons) = &mut snap.lessons {
			for at in 0..count {
				let title = if at == 0 { LONG_TITLE.to_owned() } else { format!("Practice set {at}") };
				lessons.push(LessonSummary { id: format!("chat_many_{at}").into(), title: title.into(), space_id: Some("spc_prob".into()), updated_at: "2026-12-01T12:00:00Z".into(), folder: None });
			}
		}
		snap
	}
}

/// The chat ids an empty Search lists for `snap`, in its order.
fn probability() -> Place {
	Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }
}

pub(super) fn listed(snap: &Snapshot) -> Vec<String> {
	let (Some(lessons), Some(spaces)) = (snap.lessons.ready(), snap.spaces.ready()) else { return Vec::new() };
	search_groups(lessons, spaces, ("", false), clock::now_ms()).into_iter().flat_map(|group| group.lessons.into_iter().map(|lesson| lesson.id.to_string())).collect()
}

#[test]
fn search_chats_matches_in_order_groups_by_space_and_enter_opens_place() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), probability());
	settle(&mut cx, window);
	let before = focused_handle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("nav", "search"));
	assert!(shows(&mut cx, window, reg("sheet:search")), "the magnifier did not open Search");
	// Type "bayes" to match the lesson in Probability.
	cx.update_window(window, |_, window, cx| window.input("bayes", cx)).unwrap();
	settle(&mut cx, window);
	headless::save_picture(&mut cx, window, "popups-search-1500");
	assert!(shows(&mut cx, window, row("chat_bayes")), "matching lesson not shown");
	assert!(!shows(&mut cx, window, row("chat_loose")), "non-matching lesson still shown");
	// Esc closes and restores focus.
	press(&mut cx, window, "escape");
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, reg("sheet:search")), "Esc did not close Search");
	assert_eq!(focused_handle(&mut cx, window), before, "Esc did not restore focus after Search");
	// Open via shortcut, search for a saved chat and press Enter to open it.
	press(&mut cx, window, "secondary-shift-f");
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.input("syllabus", cx)).unwrap();
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, row("talk_syllabus")), "matching session not shown");
	press(&mut cx, window, "enter");
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson("talk_syllabus".into()), "Enter on a saved chat did not open it");
	// Open via shortcut, navigate with Down and press Enter to open the second lesson.
	press(&mut cx, window, "secondary-shift-f");
	settle(&mut cx, window);
	press(&mut cx, window, "down");
	press(&mut cx, window, "enter");
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, reg("sheet:search")), "Enter did not close Search");
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson("chat_bayes".into()), "Down + Enter did not open the second lesson");
}

/// The Menu's Unsorted chats shows while a chat is in no space and opens Search on those chats
/// alone without a redundant Unsorted group head; the magnifier then opens on every chat again,
/// grouped under their spaces with Unsorted last. With no such chat the row is gone.
#[test]
fn unsorted_chats_in_the_menu_opens_search_on_the_chats_in_no_space() {
	let probability = Place::Space { id: "spc_prob".into(), page: crate::pages::SpacePage::Progress };
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), probability.clone());
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	assert!(shows(&mut cx, window, ctl("menu", "unsorted-chats")), "the Menu has no Unsorted chats row though a chat is in no space");
	click_and_settle(&mut cx, window, ctl("menu", "unsorted-chats"));
	assert!(shows(&mut cx, window, reg("sheet:search")), "Unsorted chats did not open Search");
	assert!(shows(&mut cx, window, row("chat_loose")), "the chat in no space is not listed");
	assert!(!shows(&mut cx, window, row("chat_bayes")), "a chat in a space is listed with the unsorted ones");
	let group = |space: &str| ElementId::Name(format!("cut:search:group-{space}").into());
	assert!(!shows(&mut cx, window, group("none")), "unsorted-only Search showed a redundant Unsorted group head");
	headless::save_picture(&mut cx, window, "popups-search-unsorted-1500");
	press(&mut cx, window, "enter");
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson("chat_loose".into()), "Return did not open the unsorted chat");

	click_and_settle(&mut cx, window, ctl("nav", "search"));
	assert!(shows(&mut cx, window, row("chat_bayes")) && shows(&mut cx, window, row("chat_loose")), "the magnifier did not open on every chat again");
	assert!(shows(&mut cx, window, group("none")), "all-chats Search did not show its group headers");
	press(&mut cx, window, "escape");
	settle(&mut cx, window);

	let (mut cx, window, _) = open(
		1500.,
		|_| {
			let mut snap = views::with_data(clock::now_ms());
			if let Read::Ready(lessons) = &mut snap.lessons {
				lessons.retain(|lesson| lesson.space_id.is_some());
			}
			snap
		},
		probability,
	);
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	assert!(!shows(&mut cx, window, ctl("menu", "unsorted-chats")), "Unsorted chats stays in the Menu with no chat in no space");
}

/// A chat of a closed space is on no rail, but Search still finds it under its space's name, and
/// opening it shows the chat.
#[test]
fn search_finds_a_chat_of_a_closed_space_and_opens_it() {
	let (mut cx, window, frame) = open(
		1500.,
		|_| {
			let mut snap = views::with_data(clock::now_ms());
			if let Read::Ready(spaces) = &mut snap.spaces {
				spaces.push(Space { id: "spc_hist".into(), name: "World history".into(), color_index: 4, tint: None, closed: true, found: Vec::new(), file_count: 0, linked_folder: None, fits: None, unnamed: false });
			}
			if let Read::Ready(lessons) = &mut snap.lessons {
				lessons.push(LessonSummary { id: "chat_rome".into(), title: "Why Rome fell".into(), space_id: Some("spc_hist".into()), updated_at: "2026-12-01T12:00:00Z".into(), folder: None });
			}
			snap
		},
		probability(),
	);
	settle(&mut cx, window);
	press(&mut cx, window, "secondary-shift-f");
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.input("rome", cx)).unwrap();
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, row("chat_rome")), "Search did not find the chat of a closed space");
	press(&mut cx, window, "enter");
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson("chat_rome".into()), "Enter did not open the chat of a closed space");
	assert!(!shows(&mut cx, window, ctl("page", "leave")), "the chat of a closed space opened as a page that is gone");
	assert!(shows(&mut cx, window, ctl("lesson", "writing")), "the chat of a closed space did not draw its foot");
	headless::save_picture(&mut cx, window, "popups-closed-space-chat-1500");
}

/// The magnifier opens Search as a sheet under it with the keys in its field, and a press on a
/// chat of the receded page only closes it and hands the keys back.
#[test]
fn the_magnifier_opens_search_under_it_and_a_press_outside_closes_it() {
	let (mut cx, window, frame) = open(1440., |_| views::with_data(clock::now_ms()), probability());
	settle(&mut cx, window);
	let before = focused_handle(&mut cx, window);
	// The nearest deadline opens its page, so a press that reached it would change the place.
	let under = ctl("progress", "nearest");
	assert!(shows(&mut cx, window, under.clone()), "the space's page has no nearest deadline to press under the sheet");
	click_and_settle(&mut cx, window, ctl("nav", "search"));
	assert!(shows(&mut cx, window, reg("sheet:search")), "the magnifier did not open Search");
	assert!(shows(&mut cx, window, row("chat_trees")), "Search does not list Recursion trees before typing");
	cx.update_window(window, |_, window, cx| window.input("bayes", cx)).unwrap();
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, row("chat_trees")), "typing did not reach Search's field");
	let pressed_at = bounds(&mut cx, window, under.clone()).origin + point(px(12.), px(12.));
	assert!(!bounds(&mut cx, window, reg("sheet:search")).contains(&pressed_at), "the nearest deadline lies under the sheet, so the press would not reach the veil");
	cx.update_window(window, |_, window, cx| window.click_at(under, point(px(12.), px(12.)), cx)).unwrap();
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, reg("sheet:search")), "a press on the page did not close Search");
	assert_eq!(cx.update(|cx| frame.read(cx).place()), probability(), "the press that closed Search also pressed the deadline under it");
	assert_eq!(focused_handle(&mut cx, window), before, "closing Search did not hand the keys back");
	click_and_settle(&mut cx, window, ctl("nav", "search"));
	click_and_settle(&mut cx, window, ctl("nav", "search"));
	assert!(!shows(&mut cx, window, reg("sheet:search")), "the magnifier did not close its own sheet");
}

/// Search under its magnifier at the four sheet sizes, with results and with none, passes every
/// frame rule and Tab reach (its field is its one stop) and rests at zero frames.
#[test]
fn the_search_sheet_passes_layout_with_results_and_with_none_at_the_four_sizes() {
	for (typed, shows_now, what) in [("bayes", row("chat_bayes"), "results"), ("zzqx", ElementId::Name("txt:search:empty-match".into()), "empty")] {
		for (width, height) in SHEET_SIZES {
			let (mut cx, window, frame) = open_in(size(px(width), px(height)), |_| views::with_data(clock::now_ms()), probability());
			settle(&mut cx, window);
			click_and_settle(&mut cx, window, ctl("nav", "search"));
			cx.update_window(window, |_, window, cx| window.input(typed, cx)).unwrap();
			settle(&mut cx, window);
			let at = format!("Search {what} at {width}x{height}");
			assert!(shows(&mut cx, window, shows_now.clone()), "{at}: {shows_now:?} missing");
			headless::save_picture(&mut cx, window, &format!("search-{what}-{width}x{height}"));
			let mut breaches = check_sheet(&mut cx, window, search::SHEET);
			breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
			assert!(breaches.is_empty(), "{at}:\n{}", breaches.join("\n"));
			settle(&mut cx, window);
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "{at}: asked for frames at rest");
		}
	}
}

/// The sheet's glass casts its shadow past its foot at rest; a clip around the glass would cut it
/// and leave only square dark corners.
#[test]
fn the_search_sheet_casts_its_shadow_past_its_foot() {
	let (mut cx, window, _) = open_in(size(px(1440.), px(900.)), |_| views::new_learner(), Place::NewSpace);
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("nav", "search"));
	cx.update_window(window, |_, window, cx| window.input("bayes", cx)).unwrap();
	settle(&mut cx, window);
	let sheet = bounds(&mut cx, window, reg("sheet:search"));
	let picture = headless::picture(&mut cx, window, "search-shadow-1440x900");
	// Under the sheet's left half lies the "+" page's empty top, whose fog grows lighter downward:
	// measured 49 levels apart with the shadow and 16 with the glass clipped.
	let light = |below: f32| {
		let at = |step: usize| sample_pixel(&picture, sheet.left() + sheet.size.width * (0.25 + 0.025 * step as f32), sheet.bottom() + px(below));
		(0..9).map(|step| at(step).0.iter().take(3).map(|channel| u32::from(*channel)).sum::<u32>()).sum::<u32>() / 9
	};
	let (near, far) = (light(4.), light(48.));
	assert!(near + 30 < far, "no shadow under the sheet: {near} just under its foot, {far} further down");
}

/// With a few dozen chats in a 560-point-high window, Down walks the lit row through every chat
/// and back to the first, Up from the first goes to the last, and the list scrolls so the lit row
/// is always whole in view. Return opens the lit row.
#[test]
fn the_arrow_keys_keep_the_lit_row_in_view_and_return_opens_it() {
	let ids = listed(&with_chats(40)(Instant::now()));
	let (mut cx, window, frame) = open_in(size(px(720.), px(560.)), with_chats(40), probability());
	settle(&mut cx, window);
	press(&mut cx, window, "secondary-shift-f");
	settle(&mut cx, window);
	let in_view = |cx: &mut HeadlessAppContext, lit: usize, after: &str| {
		let (lit_row, list) = (bounds(cx, window, row(&ids[lit])), bounds(cx, window, reg("scroll:search")));
		assert!(
			lit_row.top() >= list.top() - px(0.5) && lit_row.bottom() <= list.bottom() + px(0.5),
			"after {after} the lit row {} ({:?} to {:?}) is not whole in the list ({:?} to {:?})",
			ids[lit],
			lit_row.top(),
			lit_row.bottom(),
			list.top(),
			list.bottom()
		);
	};
	for step in 1..=ids.len() {
		press(&mut cx, window, "down");
		settle(&mut cx, window);
		in_view(&mut cx, step % ids.len(), &format!("{step} presses of Down"));
	}
	press(&mut cx, window, "up");
	settle(&mut cx, window);
	in_view(&mut cx, ids.len() - 1, "Up from the first row");
	headless::save_picture(&mut cx, window, "search-at-the-end-720x560");
	press(&mut cx, window, "enter");
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(ids[ids.len() - 1].clone().into()), "Return did not open the lit row");
}

/// The chat list changes while Search is open (a turn is saved, a chat moves to the top): the chat
/// the learner walked to stays lit and in view, and Return opens it.
#[test]
fn a_changed_chat_list_keeps_the_lit_chat_and_its_place() {
	let snap = with_chats(40)(Instant::now());
	let ids = listed(&snap);
	let (mut cx, window, frame) = open_in(size(px(720.), px(560.)), with_chats(40), probability());
	settle(&mut cx, window);
	press(&mut cx, window, "secondary-shift-f");
	settle(&mut cx, window);
	let walked = 30;
	for _ in 0..walked {
		press(&mut cx, window, "down");
	}
	settle(&mut cx, window);
	let lit = ids[walked].clone();
	let mut lessons = snap.lessons.ready().cloned().unwrap_or_default();
	let saved = ids[ids.len() - 1].clone();
	if let Some(lesson) = lessons.iter_mut().find(|lesson| lesson.id.as_ref() == saved) {
		lesson.updated_at = "2099-01-01T00:00:00Z".into();
	}
	let feed = cx.update(|cx| frame.read(cx).feed().clone());
	cx.update(|cx| feed.update(cx, |feed, cx| feed.change(|data| data.lessons = Read::Ready(lessons), cx)));
	settle(&mut cx, window);
	let (lit_row, list) = (bounds(&mut cx, window, row(&lit)), bounds(&mut cx, window, reg("scroll:search")));
	assert!(lit_row.top() >= list.top() - px(0.5) && lit_row.bottom() <= list.bottom() + px(0.5), "the lit chat {lit} left the view when {saved} was saved");
	press(&mut cx, window, "enter");
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(lit.into()), "Return opened another chat than the lit one after the list changed");
}

/// The pointer crosses a row drawn before the list shortened, before the next frame, and Return
/// then opens one of the chats listed, never one past the list's end.
#[test]
fn a_hover_from_before_the_list_shortened_cannot_send_return_past_its_end() {
	let snap = with_chats(40)(Instant::now());
	let ids = listed(&snap);
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), with_chats(40), probability());
	settle(&mut cx, window);
	press(&mut cx, window, "secondary-shift-f");
	settle(&mut cx, window);
	let gone = bounds(&mut cx, window, row(&ids[8]));
	let kept: Vec<LessonSummary> = snap.lessons.ready().map(|lessons| lessons.iter().filter(|lesson| ids[..3].iter().any(|id| lesson.id.as_ref() == id)).cloned().collect()).unwrap_or_default();
	let feed = cx.update(|cx| frame.read(cx).feed().clone());
	cx.update(|cx| feed.update(cx, |feed, cx| feed.change(|data| data.lessons = Read::Ready(kept), cx)));
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: gone.center(), ..Default::default() }), cx)).unwrap();
	press(&mut cx, window, "enter");
	settle(&mut cx, window);
	let place = cx.update(|cx| frame.read(cx).place());
	assert!(ids[..3].iter().any(|id| place == Place::SavedLesson(id.clone().into())), "Return opened {place:?}, not one of the three chats listed");
}

/// Two hundred chats, one with a 200-character title, in a short window and a large one: the
/// list scrolls inside the sheet, the long title is cut at its row's end, and every rule holds at
/// the top, scrolled a little and at the end.
#[test]
fn a_long_list_scrolls_inside_the_sheet_and_cuts_a_long_title_in_short_and_large_windows() {
	for (width, height) in [(720., 560.), (1440., 900.)] {
		let (mut cx, window, _frame) = open_in(size(px(width), px(height)), with_chats(200), probability());
		settle(&mut cx, window);
		press(&mut cx, window, "secondary-shift-f");
		settle(&mut cx, window);
		let at = format!("Search with 200 chats at {width}x{height}");
		let (title, whole) = cx
			.update_window(window, |_, window, cx| (window.find(ElementId::Name("cut:search:lesson-chat_many_0".into())).bounds(), bar_width_of(LONG_TITLE, Role::Ui, false, window, cx)))
			.unwrap();
		assert!(title.size.width < whole, "{at}: the long title is not cut ({:?} of {whole:?})", title.size.width);
		let sheet = bounds(&mut cx, window, reg("sheet:search"));
		assert!(sheet.bottom() <= px(height), "{at}: the sheet runs past the window's foot to {:?}", sheet.bottom());
		for (presses, key, where_) in [(0, "down", "at the top"), (12, "down", "scrolled a little"), (13, "up", "at the end")] {
			for _ in 0..presses {
				press(&mut cx, window, key);
			}
			settle(&mut cx, window);
			// The rows past the list's foot are there to scroll to until the list is at its end.
			let list = bounds(&mut cx, window, reg("scroll:search"));
			let rows_end = cx.update_window(window, |_, window, _| window.elements().iter().filter(|el| el.path().last().is_some_and(|id| matches!(id, ElementId::Name(name) if name.starts_with("ctl:search:lesson-")))).map(|el| el.bounds().bottom()).fold(px(0.), Pixels::max)).unwrap();
			let past = rows_end - list.bottom();
			if where_ == "at the end" {
				assert!(past.abs() < px(0.5), "{at}, {where_}: the last row ends {past:?} from the list's foot, not at it");
			} else {
				assert!(past > px(0.5), "{at}, {where_}: every row is in view, so the list does not scroll");
			}
			let breaches = check_sheet(&mut cx, window, search::SHEET);
			assert!(breaches.is_empty(), "{at}, {where_}:\n{}", breaches.join("\n"));
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "{at}, {where_}: asked for frames at rest");
		}
		headless::save_picture(&mut cx, window, &format!("search-200-at-the-end-{width}x{height}"));
	}
}

/// How bright the page's left-side deadline row is, far from the right-side sheet: under the veil
/// its bright words recede toward the dark background.
fn page_light(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> u32 {
	let key = bounds(cx, window, ctl("progress", "deadline-dl_ps4"));
	let picture = headless::picture(cx, window, "search-recede-sample");
	let mut best = 0u32;
	let x0 = f32::from(key.origin.x) + 4.;
	let x1 = f32::from(key.right()) - 4.;
	let y = key.center().y;
	let mut x = x0;
	while x <= x1 {
		let sum: u32 = sample_pixel(&picture, px(x), y).0.iter().take(3).map(|channel| u32::from(*channel)).sum();
		best = best.max(sum);
		x += 3.;
	}
	best
}

/// How bright bare fog is at the foot's left, away from any page content: the veil leaves bare
/// background pixels steady so no seam appears where the veil begins.
fn bare_fog_light(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> u32 {
	let at = cx.update_window(window, |_, window, _| window.viewport_size()).unwrap();
	let picture = headless::picture(cx, window, "search-recede-fog");
	sample_pixel(&picture, px(40.), at.height - px(40.)).0.iter().take(3).map(|channel| u32::from(*channel)).sum()
}

/// Search drops from its key while the page recedes, fades out at its full height while the page
/// comes back, and asks no frames once it rests. Under Reduce Motion it is at its full height as
/// soon as it is measured.
#[test]
fn search_drops_and_leaves_while_the_page_recedes_and_comes_back() {
	let (mut cx, window, _frame) = open(1440., |_| views::with_data(clock::now_ms()), probability());
	settle(&mut cx, window);
	hide_sidebar(&mut cx, window);
	let sheet_h = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.try_find(reg("sheet:search")).map(|sheet| f32::from(sheet.bounds().size.height))).unwrap();
	let rest = page_light(&mut cx, window);
	let fog_rest = bare_fog_light(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("nav", "search"));
	let (full, receded) = (sheet_h(&mut cx).expect("Search did not open"), page_light(&mut cx, window));
	let fog_receded = bare_fog_light(&mut cx, window);
	assert!(receded + 6 < rest, "the page did not recede under the open sheet ({receded} against {rest})");
	assert!(fog_receded.abs_diff(fog_rest) <= 4, "the veil shifted bare fog ({fog_receded} against {fog_rest}), which creates a visible seam");
	press(&mut cx, window, "escape");
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("nav", "search"), cx)).unwrap();
	check_stages(&mut cx, window, 60, 400, "Search drops", |cx, window, label| {
		let (height, light) = (sheet_h(cx).unwrap_or(0.), page_light(cx, window));
		if label.ends_with("(start)") {
			assert!(height < 1. && light.abs_diff(rest) <= 2, "{label}: the sheet is {height} tall and the page's light {light}, not shut and at rest ({rest})");
		}
		if label.ends_with("(middle)") {
			assert!(height > 0. && height < full - 1., "{label}: the sheet is {height} tall, not on its way to {full}");
			assert!(light + 2 < rest, "{label}: the page's light is {light}, still at rest ({rest}) while the sheet drops");
		}
		if label.ends_with("(end)") {
			assert!((height - full).abs() < 0.5 && light.abs_diff(receded) <= 2, "{label}: the sheet is {height} of {full} tall and the page's light {light}, not {receded}");
			let breaches = check_sheet(cx, window, search::SHEET);
			assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
		}
	});
	press(&mut cx, window, "escape");
	check_stages(&mut cx, window, 55, 300, "Search leaves", |cx, window, label| {
		let (height, light) = (sheet_h(cx), page_light(cx, window));
		if label.ends_with("(middle)") {
			assert!(height.is_some_and(|h| (h - full).abs() < 0.5), "{label}: the sheet does not fade at its full height ({height:?} of {full})");
			assert!(light + 2 < rest, "{label}: the page's light is {light}, back at rest ({rest}) while the sheet still fades");
		}
		if label.ends_with("(end)") {
			assert!(height.is_none() && light.abs_diff(rest) <= 2, "{label}: the sheet ({height:?}) is still there, or the page's light is {light}, not {rest}");
		}
	});
	cx.update(|cx| cx.set_reduce_motion(true));
	cx.update_window(window, |_, window, cx| window.click(ctl("nav", "search"), cx)).unwrap();
	// Its first frame measures it; the next shows it whole.
	draw(&mut cx, window);
	cx.background_executor.advance_clock(Duration::from_millis(8));
	draw(&mut cx, window);
	assert!(sheet_h(&mut cx).is_some_and(|h| (h - full).abs() < 0.5), "under Reduce Motion the sheet is {:?} tall on its second frame, not {full}", sheet_h(&mut cx));
}
