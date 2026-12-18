//! Motion gate: every move kind in `look::moves::Moves` is driven through its start, middle and
//! end, breaking no layout rule at any point, and asking for no frames once it rests.
//!
//! `every_move_kind_in_moves_is_named` destructures `Moves` with no `..`, so adding a new move
//! kind to `look/moves.rs` fails to compile until its start, middle and end are checked here.

use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Context, ElementId, HeadlessAppContext, MouseButton, Pixels, Render, ScrollHandle, SharedString, Size, TestSupportExt as _, Window, div, point, px, size};
use gs_base::clock;
use gs_json::json;

use super::lesson_fixture::{CHAT_ID, REPLY_STREAM, arrival_record, choice_right};
use super::lesson_views::{QUIET, load_arrival, play_for};
use super::progress_views::{FULL, progress_full};
use super::reach::{click_in_sight, sized_up};
use super::rules::{self, Found};
use super::screens_one_window::{SPAN, one_window_snapshot};
use super::screens_bar_lines::{film_the_bar, narrows_to_two_lines_at};
use super::screens_journey::{open_live, silent_scratch_app, wait_until};
use super::screens_tab_row::{bounds_named, resize, resize_now, with_spaces};
use super::{check_sheet, frames_asked_at_rest, open, press_from_keys, settle, views};
use crate::derive::bar_lines::DEAD_BAND;
use crate::derive::lesson::Verdict;
use crate::headless;
use crate::kit::placeholder::{block, part};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, teacher_sheet};
use crate::look::ActiveLook as _;
use crate::look::moves::Moves;
use crate::pages::lesson::Waits;
use crate::pages::lesson_next::NextKey;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::lesson_items::RecordItem;

pub(super) fn draw(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
}

fn step_draw(cx: &mut HeadlessAppContext, window: AnyWindowHandle, ms: u64) {
	cx.background_executor.advance_clock(Duration::from_millis(ms));
	cx.run_until_parked();
	draw(cx, window);
}

fn click(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) {
	cx.update_window(window, |_, window, cx| window.click(id, cx)).unwrap();
}

fn press_key(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: &str) {
	cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
}

/// Rules 1, 2, 3, 8 and hollow boxes, read from one frame's elements: what holds on every frame of
/// a move, its middle too.
pub(super) fn drawn_breaches(found: &[Found], viewport: Size<Pixels>) -> Vec<String> {
	[rules::inside_the_window(found, viewport), rules::not_covered(found), rules::no_text_cut_off(found), rules::choice_tiles_level(found), rules::hollow_boxes(found)].concat()
}

/// Checks rules 1, 2, 3, 8 and hollow boxes on the current frame.
fn check_drawn(cx: &mut HeadlessAppContext, window: AnyWindowHandle, label: &str) {
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let breaches = drawn_breaches(&found, viewport);
	assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
}

/// Checks an overlay that covers the page on purpose (the narrow sidebar, a dialog or a tip).
fn check_overlay(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region: Option<&str>, label: &str) {
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let scope = match region {
		Some(name) => {
			let part = rules::within(found, name);
			assert!(!part.is_empty(), "{label}: region {name} not drawn");
			part
		}
		None => found,
	};
	let mut breaches = [rules::inside_the_window(&scope, viewport), rules::no_text_cut_off(&scope), rules::hollow_boxes(&scope)].concat();
	if region.is_some() {
		breaches.extend(rules::not_covered(&scope));
	}
	assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
}

/// Draws start (0 ms), middle (`half_ms`) and end (`end_ms`), checking `check` at each stage and
/// verifying zero frames asked at rest.
pub(super) fn check_stages(cx: &mut HeadlessAppContext, window: AnyWindowHandle, half_ms: u64, end_ms: u64, name: &str, check: impl Fn(&mut HeadlessAppContext, AnyWindowHandle, &str)) {
	draw(cx, window);
	check(cx, window, &format!("{name} (start)"));
	step_draw(cx, window, half_ms);
	check(cx, window, &format!("{name} (middle)"));
	step_draw(cx, window, end_ms.saturating_sub(half_ms));
	settle(cx, window);
	check(cx, window, &format!("{name} (end)"));
	let asked = frames_asked_at_rest(cx, window);
	assert_eq!(asked, 0, "{name} at rest still asked for {asked} frames");
}

/// Exhaustively names every field of `look::moves::Moves` with no `..`, so adding a new move kind
/// does not compile until a test in this file exercises its start, middle and end.
fn every_move_kind_in_moves_is_named(moves: &Moves) -> usize {
	let Moves {
		hover, press, page, next, placeholder, reading, fill, column_open, meter, done, glide, focus, key, arrive,
		rise, turn, lesson, pop, dialog, column_close, tint, backdrop, bar_lines, restack,
	} = moves;
	[
		hover.enter.length, hover.leave.length, press.down.length, page.enter.length, next.enter.length,
		placeholder.reveal.length, reading.period, fill.length, column_open.length,
		meter.first.length, done.check.length, glide.length, focus.length, key.length, arrive.length, rise.enter.length,
		turn.length, lesson.wait.length, pop.enter.length, dialog.enter.length, column_close.length, tint.length,
		backdrop.length, bar_lines.length, restack.length,
	]
	.len()
}

/// Covers `hover`, `press` and `focus` on a space's page, on its own open tab.
#[test]
fn hover_press_and_focus_break_no_rule_and_rest_quietly() {
	let (mut cx, window, frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	assert_eq!(cx.update(|cx| every_move_kind_in_moves_is_named(&cx.look().moves)), 25);
	settle(&mut cx, window);
	let center = cx.update_window(window, |_, window, _| window.find(ctl("nav", "space-spc_prob")).bounds().center()).unwrap();
	cx.update_window(window, |_, window, cx| window.pointer_move(center, None, cx)).unwrap();
	check_stages(&mut cx, window, 40, 200, "hover enter", check_drawn);
	cx.update_window(window, |_, window, cx| window.pointer_move(point(px(1.), px(1.)), None, cx)).unwrap();
	check_stages(&mut cx, window, 60, 200, "hover leave", check_drawn);
	cx.update_window(window, |_, window, cx| window.pointer_down(center, MouseButton::Left, cx)).unwrap();
	check_stages(&mut cx, window, 30, 120, "press down", check_drawn);
	cx.update_window(window, |_, window, cx| window.pointer_up(center, MouseButton::Left, cx)).unwrap();
	check_stages(&mut cx, window, 100, 500, "press back", check_drawn);
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.take_keys(window, cx))).unwrap();
	press_key(&mut cx, window, "tab");
	check_stages(&mut cx, window, 60, 200, "focus ring", check_drawn);
}

/// Covers `key`: Send comes into the space's Ask box as the first letter is typed and leaves as
/// the box is cleared, breaking no rule on its way and resting quietly.
#[test]
fn send_comes_into_the_box_and_leaves_breaking_no_rule() {
	let (mut cx, window, frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let input = cx.update(|cx| frame.read(cx).ask_page().read(cx).writing().read(cx).input().clone());
	cx.update_window(window, |_, window, cx| {
		input.update(cx, |input, cx| input.focus(window, cx));
		window.input("A", cx);
	})
	.unwrap();
	check_stages(&mut cx, window, 120, 400, "Send coming in", check_drawn);
	press_key(&mut cx, window, "backspace");
	check_stages(&mut cx, window, 120, 400, "Send leaving", check_drawn);
}

/// Covers `tint`: the window's tint glides from one space's color to another's through a middle of
/// its own, and the words follow it; under Reduce Motion it is a 0.1 s fade.
#[test]
fn the_tint_glides_between_spaces_and_fades_under_reduced_motion() {
	for reduced in [false, true] {
		// A chat in no space has the tint of no space.
		let (mut cx, window, frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::SavedLesson("chat_loose".into()));
		cx.update(|cx| cx.set_reduce_motion(reduced));
		settle(&mut cx, window);
		let from = cx.update(|cx| cx.look().tokens.tint);
		assert_eq!(from, crate::look::tint::space_color(None));
		cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: "spc_span".into(), page: SpacePage::Progress }, cx)));
		cx.run_until_parked();
		draw(&mut cx, window);
		// Spanish is stored as color 6.
		let target = crate::look::tint::space_color(Some(5));
		assert_ne!(from, target, "the fixture's space must have its own color");
		step_draw(&mut cx, window, if reduced { 50 } else { 300 });
		let middle = cx.update(|cx| cx.look().tokens.tint);
		assert!(middle != from && middle != target, "reduced {reduced}: the tint is between the two colors in the middle");
		check_stages(&mut cx, window, 150, 700, "tint glide", check_drawn);
		let (end, words) = cx.update(|cx| (cx.look().tokens.tint, cx.look().tokens.text.max));
		assert_eq!(end, target);
		assert_eq!(words, crate::look::tint::words(target), "the words take the space's color");
		cx.update(|cx| {
			let kit = gpui_kit::component::Theme::global(cx);
			assert_eq!(kit.foreground, cx.look().tokens.text.one, "the Kit's words follow the tint");
			let bars = gpui_kit::base::Theme::global(cx).scrollbar.mode();
			assert!(matches!(bars, gpui_kit::base::ScrollbarMode::Always), "the scroll bars stay the app's, always shown");
		});
	}
}

/// Covers `backdrop`: a change to another kind of background fades from the old one, a new value
/// of the same kind is there at once, and under Reduce Motion the fade is a 0.1 s one.
#[test]
fn the_background_fades_to_another_kind_and_follows_a_drag_at_once() {
	use crate::look::ground::Backdrop;
	use crate::records::settings_page::{AppearanceSettingsRecord, Background};

	for reduced in [false, true] {
		let (mut cx, window, frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		cx.update(|cx| cx.set_reduce_motion(reduced));
		settle(&mut cx, window);
		let leaving = |cx: &mut HeadlessAppContext| cx.update(|cx| cx.look().leaving.as_ref().map(|leaving| leaving.backdrop.clone()));
		assert!(leaving(&mut cx).is_none(), "the window's first background is simply there");
		let show = |cx: &mut HeadlessAppContext, record: AppearanceSettingsRecord| cx.update(|cx| frame.update(cx, |frame, cx| frame.apply_appearance(record, cx)));

		show(&mut cx, AppearanceSettingsRecord::default().showing(Background::Color(0x1d2a3f)));
		draw(&mut cx, window);
		assert!(matches!(leaving(&mut cx), Some(Backdrop::Fog(_))), "reduced {reduced}: the fog fades out over the plain color");
		step_draw(&mut cx, window, if reduced { 50 } else { 200 });
		assert!(leaving(&mut cx).is_some(), "reduced {reduced}: still fading in the middle");
		check_stages(&mut cx, window, if reduced { 30 } else { 100 }, 500, "background fade", check_drawn);
		assert!(leaving(&mut cx).is_none(), "reduced {reduced}: the fade ends and lets the old background go");

		// Another color and another darkness, as a strip or the slider being dragged sends them.
		show(&mut cx, AppearanceSettingsRecord { darkness: 0.5, ..AppearanceSettingsRecord::default() }.showing(Background::Color(0x3f1d2a)));
		draw(&mut cx, window);
		assert!(leaving(&mut cx).is_none(), "reduced {reduced}: a new value of the same kind is there at once");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0);

		// A second change right after the first keeps fading from the first background, and one
		// late in a fade starts a new fade from the background then shown.
		show(&mut cx, AppearanceSettingsRecord::default());
		draw(&mut cx, window);
		show(&mut cx, AppearanceSettingsRecord::default().showing(Background::SeeThrough));
		draw(&mut cx, window);
		assert!(matches!(leaving(&mut cx), Some(Backdrop::Color(_))), "reduced {reduced}: an early second change keeps the first background fading");
		step_draw(&mut cx, window, if reduced { 80 } else { 380 });
		show(&mut cx, AppearanceSettingsRecord::default().showing(Background::Color(0x1d2a3f)));
		draw(&mut cx, window);
		assert!(matches!(leaving(&mut cx), Some(Backdrop::SeeThrough)), "reduced {reduced}: a late second change fades from the background shown");
		step_draw(&mut cx, window, 500);
		settle(&mut cx, window);
		assert!(leaving(&mut cx).is_none());
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0);
	}
}

/// Covers `page`, `fill`, `slide`, the teacher's sheet dropping from its key, and `arrive`.
#[test]
fn frame_page_fill_slide_teachers_sheet_and_arrive_break_no_rule_and_rest_quietly() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: "spc_span".into(), page: SpacePage::Progress }, cx)));
	// During the 420 ms directional Page Travel, outgoing and incoming pages slide across the
	// clipped page canvas; verify full layout rules once settled and zero frames at rest.
	let check_travel = |cx: &mut HeadlessAppContext, window: AnyWindowHandle, label: &str| {
		if label.ends_with("(end)") {
			check_drawn(cx, window, label);
		}
	};
	check_stages(&mut cx, window, 210, 500, "page and fill", check_travel);
	click(&mut cx, window, ctl("head", "space-graph"));
	check_stages(&mut cx, window, 210, 500, "tab fill", check_travel);
	// The sheet floats over the page on purpose: while it drops it stays in the window and hangs
	// from the bar, and once down what it holds passes every rule.
	let check_drop = |cx: &mut HeadlessAppContext, window: AnyWindowHandle, label: &str| {
		let breaches = if label.ends_with("(end)") {
			check_sheet(cx, window, teacher_sheet::SHEET)
		} else {
			let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
			[rules::inside_the_window(&found, viewport), rules::hanging(&found, viewport)].concat()
		};
		assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
	};
	click(&mut cx, window, ctl("nav", "teacher"));
	check_stages(&mut cx, window, 120, 400, "the teacher's sheet drops", check_drop);
	let (mut cx, window, _frame) = open(720., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	click(&mut cx, window, ctl("nav", "teacher"));
	check_stages(&mut cx, window, 140, 400, "the teacher's sheet drops at 720", check_drop);
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	super::reach::open_the_corner_card(&mut cx, window);
	click(&mut cx, window, ctl("gap-notice", "update"));
	// The key opens the teacher's sheet over the page to watch its rows arrive.
	check_stages(&mut cx, window, 60, 3500, "the watched rows arrive", check_drop);
	let arrived = cx.update_window(window, |_, window, _| ["txt:teacher:row-0", "txt:teacher:row-1"].map(|row| window.try_find(ElementId::Name(row.into())).is_some())).unwrap();
	assert_eq!(arrived, [true, true], "the sheet does not list what was asked and the teacher's step");
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }, "asking from the gap card left the space's page");
}

/// Covers a deadline's strength-ramp `meter`, the space's sidebar (`⌘B`)
/// and its Find (`⌘F`), `Earlier` expansion, and Sync checkbox `done.check`.
#[test]
fn progress_meter_done_glide_and_turn_break_no_rule_and_rest_quietly() {
	// A deadline's topic meter fills cleanly on its first draw.
	{
		let detail = super::screens_deadlines::sample_exam_detail(clock::now_ms());
		let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Deadline(detail.deadline.id.clone()));
		cx.update(|cx| {
			let page = frame.read(cx).deadline_detail().clone();
			page.update(cx, |p, cx| p.set_fixture(detail, cx));
		});
		check_stages(&mut cx, window, 150, 500, "a deadline's meter", check_drawn);
	}
	// A space's page: Files ⌘B slides the sidebar out and in, ⌘F finds in it, and Earlier expands.
	let (mut cx, window, frame) = open(1500., |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	// While the sidebar slides, its rows move with it; verify full layout rules once settled.
	let check_sidebar_moving = |cx: &mut HeadlessAppContext, w: AnyWindowHandle, label: &str| {
		if label.ends_with("(end)") {
			check_drawn(cx, w, label);
			return;
		}
		let (found, viewport) = cx.update_window(w, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
		let breaches = [rules::inside_the_window(&found, viewport), rules::hollow_boxes(&found)].concat();
		assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
	};
	click(&mut cx, window, ctl("head", "sidebar"));
	check_stages(&mut cx, window, 110, 350, "sidebar leave", check_sidebar_moving);
	click(&mut cx, window, ctl("head", "sidebar"));
	check_stages(&mut cx, window, 110, 350, "sidebar come", check_sidebar_moving);
	press_key(&mut cx, window, "cmd-f");
	cx.update_window(window, |_, window, cx| window.input("Bayes", cx)).unwrap();
	check_stages(&mut cx, window, 80, 350, "find type", check_drawn);
	click(&mut cx, window, ctl("sidebar", "find-clear"));
	check_stages(&mut cx, window, 80, 350, "find clear", check_drawn);
	click_in_sight(&mut cx, window, ctl("sidebar", "all-sessions"));
	check_stages(&mut cx, window, 100, 350, "earlier sessions expand", check_drawn);
	// Sync files dialog checkbox exercises `moves.done.check`.
	let sample = vec![gs_core::spaces::sync_overview::SpaceSyncStatus {
		space_id: FULL.into(),
		space_name: "Probability".into(),
		color_index: 2,
		mode: gs_core::spaces::sync_overview::SpaceSyncMode::LinkedFolder,
		linked_folder: Some("/tmp/prob".into()),
		folder_problem: None,
		items: vec![gs_core::spaces::sync_overview::SyncFileItem {
			file_id: "f_lec1".into(),
			name: "Lecture 1.pdf".into(),
			kind: gs_core::spaces::sync_overview::SyncItemKind::WaitingApproval,
			error: None,
			estimated_tokens: 1200,
			size_label: "4 pages (~1.2k)".into(),
		}],
		manual_reminder: None,
		muted: false,
		snoozed: false,
	}];
	cx.update(|cx| {
		let feed = frame.read(cx).feed().clone();
		feed.update(cx, |feed, cx| feed.set_sync_overview(sample, cx));
	});
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.show_sync_dialog(window, cx))).unwrap();
	settle(&mut cx, window);
	click(&mut cx, window, ctl("sync-dialog", &format!("file-cb-{FULL}-f_lec1")));
	check_stages(&mut cx, window, 60, 260, "sync checkbox done", |cx, w, label| check_overlay(cx, w, Some("reg:dialog:sync-files"), label));
}

/// Covers `lesson` (`wait`, `rise`, `sentence`, `verdict`, `lit_in`, `lit_held`, `lit_out`, `turn`), `next`,
/// plus right-column glide, switcher swap, and check-card `Answer` / `Skip` collapse.
#[test]
fn lesson_moves_break_no_rule_and_rest_quietly() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let lesson = load_arrival(&mut cx, &frame);
	play_for(&mut cx, window, 400);
	// Right-column collapse/reopen glide and Plan <-> Deadlines tab swap rest at 0 frames.
	let check_col_glide = |cx: &mut HeadlessAppContext, w: AnyWindowHandle, label: &str| {
		if label.ends_with("(end)") {
			check_drawn(cx, w, label);
			return;
		}
		let (found, viewport) = cx.update_window(w, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
		let breaches = [rules::inside_the_window(&found, viewport), rules::hollow_boxes(&found)].concat();
		assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
	};
	click(&mut cx, window, ctl("head", "right-col"));
	check_stages(&mut cx, window, 110, 350, "lesson right column collapse", check_col_glide);
	click(&mut cx, window, ctl("head", "right-col"));
	check_stages(&mut cx, window, 110, 350, "lesson right column reopen", check_col_glide);
	click(&mut cx, window, ctl("ow-right", "tab-deadlines"));
	check_stages(&mut cx, window, 110, 350, "lesson right tab deadlines", check_drawn);
	click(&mut cx, window, ctl("ow-right", "tab-plan"));
	check_stages(&mut cx, window, 110, 350, "lesson right tab plan", check_drawn);

	let wrong = (choice_right() + 2) % 4;
	cx.update(|cx| {
		lesson.update(cx, |page, cx| {
			page.pick(wrong, cx);
			page.rate(3, cx);
		});
	});
	check_stages(&mut cx, window, 80, 300, "lesson pick turn", check_drawn);
	click_in_sight(&mut cx, window, ctl("lesson", "answer"));
	draw(&mut cx, window);
	check_drawn(&mut cx, window, "lesson wait (start)");
	play_for(&mut cx, window, 90);
	check_drawn(&mut cx, window, "lesson wait (middle)");
	cx.update(|cx| lesson.update(cx, |page, cx| page.push_fixture_text(REPLY_STREAM, cx)));
	play_for(&mut cx, window, 80);
	check_drawn(&mut cx, window, "lesson sentence (middle)");
	cx.update(|cx| lesson.update(cx, |page, cx| page.apply_fixture_verdict(Verdict::Wrong, Some(1), cx)));
	play_for(&mut cx, window, 80);
	check_drawn(&mut cx, window, "lesson verdict and lit_in (middle)");
	play_for(&mut cx, window, QUIET + 2500);
	check_drawn(&mut cx, window, "lesson lit_out (middle)");
	play_for(&mut cx, window, 1500);
	settle(&mut cx, window);
	check_drawn(&mut cx, window, "lesson moves (end)");
	let asked = frames_asked_at_rest(&mut cx, window);
	assert_eq!(asked, 0, "lesson at rest after verdict and lit_out asked for {asked} frames");

	// Skipping an active in-stream check glides cleanly and rests at 0 frames once the turn finishes.
	let (mut cx_s, win_s, frame_s) = open(1500., |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let lesson_s = load_arrival(&mut cx_s, &frame_s);
	play_for(&mut cx_s, win_s, 400);
	click_in_sight(&mut cx_s, win_s, ctl("lesson", "skip"));
	draw(&mut cx_s, win_s);
	check_drawn(&mut cx_s, win_s, "lesson check skip (start)");
	step_draw(&mut cx_s, win_s, 110);
	check_drawn(&mut cx_s, win_s, "lesson check skip (middle)");
	cx_s.update(|cx| lesson_s.update(cx, |page, cx| page.set_fixture_work(None, Vec::new(), cx)));
	step_draw(&mut cx_s, win_s, 300);
	settle(&mut cx_s, win_s);
	check_drawn(&mut cx_s, win_s, "lesson check skip (end)");
	let asked = frames_asked_at_rest(&mut cx_s, win_s);
	assert_eq!(asked, 0, "lesson check skip at rest still asked for {asked} frames");

	// The foot's go-ahead key swaps its words (`next`) when Continue becomes Next problem.
	let (mut cx_n, win_n, frame_n) = open(1500., |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let lesson_n = load_arrival(&mut cx_n, &frame_n);
	let go_ahead = |words: &str| NextKey::Go(words.to_owned().into());
	cx_n.update(|cx| lesson_n.update(cx, |page, cx| page.set_fixture_waits(Waits::Nothing(Some(go_ahead("Continue"))), cx)));
	play_for(&mut cx_n, win_n, 400);
	cx_n.update(|cx| lesson_n.update(cx, |page, cx| page.set_fixture_waits(Waits::Nothing(Some(go_ahead("Next problem"))), cx)));
	// While the old words leave and the new ones arrive they share the key, so the full rules run
	// once the swap has settled.
	check_stages(&mut cx_n, win_n, 80, 300, "lesson go-ahead next", |cx, w, label| {
		if label.ends_with("(end)") {
			check_drawn(cx, w, label);
		}
	});
}

/// How far down the lesson's column content `id` sits, so the view's glide does not count.
fn down_the_column(cx: &mut HeadlessAppContext, window: AnyWindowHandle, column: &ScrollHandle, id: &str) -> f32 {
	cx.update_window(window, |_, window, _| f32::from(window.find(reg(id)).bounds().top() - column.offset().y)).unwrap()
}

/// A block that comes during the visit rises 4 points into its place, while the blocks read with
/// the lesson stand still; one that comes below letters still showing waits until they have begun.
#[test]
fn a_block_that_comes_rises_in_and_waits_for_the_letters_above_it() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let lesson = load_arrival(&mut cx, &frame);
	play_for(&mut cx, window, 400);
	let (column, read) = cx.update(|cx| (lesson.read(cx).column.clone(), lesson.read(cx).blocks.len()));
	assert!(cx.update(|cx| (0..read).all(|at| lesson.read(cx).moves.arrivals.of(at).is_none())), "a block read with the lesson rose in");

	let mut record = arrival_record();
	record.items.push(RecordItem::Aside("Problem 2 discarded".into()));
	cx.update(|cx| lesson.update(cx, |page, cx| page.apply_record(record.clone(), false, cx)));
	draw(&mut cx, window);
	let aside = format!("lesson:aside-{read}");
	let start = down_the_column(&mut cx, window, &column, &aside);
	play_for(&mut cx, window, 300);
	let rested = down_the_column(&mut cx, window, &column, &aside);
	assert!((start - rested - 4.).abs() < 0.5, "the aside rose {} pt, not 4", start - rested);

	// The teacher writes on, and another aside comes under letters still waiting to show.
	cx.update(|cx| lesson.update(cx, |page, cx| page.push_fixture_text(REPLY_STREAM, cx)));
	play_for(&mut cx, window, 100);
	record.items.push(RecordItem::Teacher(REPLY_STREAM.into()));
	record.items.push(RecordItem::Aside("Problem 3 discarded".into()));
	cx.update(|cx| lesson.update(cx, |page, cx| page.apply_record(record, false, cx)));
	let under = format!("lesson:aside-{}", read + 2);
	play_for(&mut cx, window, 100);
	let waiting = down_the_column(&mut cx, window, &column, &under);
	play_for(&mut cx, window, 400);
	let risen = waiting - down_the_column(&mut cx, window, &column, &under);
	assert!((risen - 4.).abs() < 0.5, "the aside under the letters had risen {} of its 4 pt before they began", 4. - risen);
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the column asked for frames once its blocks had risen");
}

/// Covers `bar_lines`: the top bar moves from its one line to its two as the window narrows a point
/// past where one line holds a space page that offers "Add a folder".
#[test]
fn the_bars_move_to_two_lines_breaks_no_rule_and_rests_quietly() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open(1000., move |_| one_window_snapshot(now, 0, false, false), Place::Space { id: SPAN.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let at = narrows_to_two_lines_at(&mut cx, window);
	resize(&mut cx, window, at + 1. + DEAD_BAND);
	resize(&mut cx, window, at + 1.);
	resize_now(&mut cx, window, at);
	let half = cx.update(|cx| cx.look().moves.bar_lines.length.as_millis() as u64);
	check_stages(&mut cx, window, half, 2 * half, "bar lines", check_drawn);
}

/// Covers `pop` (app menu enter, travel and leave) and `dialog` (shortcuts card enter and leave).
#[test]
fn pop_and_dialog_moves_break_no_rule_and_rest_quietly() {
	let (mut cx, window, _frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::Graph);
	settle(&mut cx, window);
	click(&mut cx, window, ctl("nav", "app"));
	draw(&mut cx, window);
	check_overlay(&mut cx, window, Some("reg:menu:app-menu"), "pop enter (start)");
	step_draw(&mut cx, window, 70);
	check_overlay(&mut cx, window, Some("reg:menu:app-menu"), "pop enter (middle)");
	settle(&mut cx, window);
	check_overlay(&mut cx, window, Some("reg:menu:app-menu"), "pop enter (end)");
	press_key(&mut cx, window, "escape");
	draw(&mut cx, window);
	check_overlay(&mut cx, window, Some("reg:menu:app-menu"), "pop leave (start)");
	step_draw(&mut cx, window, 45);
	check_overlay(&mut cx, window, Some("reg:menu:app-menu"), "pop leave (middle)");
	step_draw(&mut cx, window, 150);
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "pop at rest asked for frames");
	press_key(&mut cx, window, "?");
	let check_hanging_dialog = |cx: &mut HeadlessAppContext, w: AnyWindowHandle, label: &str| {
		if label.ends_with("(end)") {
			check_overlay(cx, w, Some("reg:dialog:shortcuts"), label);
			return;
		}
		// While the hanging sheet clip-reveals top-down, inner rows are intentionally clipped by height.
		let (found, viewport) = cx.update_window(w, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
		let part = rules::within(found, "reg:dialog:shortcuts");
		assert!(!part.is_empty(), "{label}: region reg:dialog:shortcuts not drawn");
		let breaches = [rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::hollow_boxes(&part)].concat();
		assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
	};
	check_stages(&mut cx, window, 100, 300, "dialog enter", check_hanging_dialog);
	press_key(&mut cx, window, "escape");
	draw(&mut cx, window);
	check_hanging_dialog(&mut cx, window, "dialog leave (start)");
	step_draw(&mut cx, window, 70);
	check_hanging_dialog(&mut cx, window, "dialog leave (middle)");
	step_draw(&mut cx, window, 200);
	settle(&mut cx, window);
	check_drawn(&mut cx, window, "dialog leave (end)");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "dialog leave at rest asked for frames");
}

/// Covers `rise`: the space dialog's "Discard your changes?" rises 4 px into its place as it fades
/// in, and under reduced motion it is in its place at once.
#[test]
fn rise_breaks_no_rule_rests_quietly_and_is_skipped_under_reduced_motion() {
	let (mut cx, window, _frame) = open(1500., |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("nav", &format!("space-more-{FULL}")));
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("menu", "edit-space"));
	settle(&mut cx, window);
	let foot_top = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| f32::from(window.find(reg("space-dialog:discard")).bounds().top())).unwrap();
	// A changed name is what Edit space asks about before it closes.
	click(&mut cx, window, ctl("space-dialog", "name"));
	cx.update_window(window, |_, window, cx| window.input("Bayes", cx)).unwrap();
	settle(&mut cx, window);
	let ask = |cx: &mut HeadlessAppContext| {
		press_key(cx, window, "escape");
		draw(cx, window);
	};
	ask(&mut cx);
	let start = foot_top(&mut cx);
	check_stages(&mut cx, window, 80, 300, "rise", |cx, w, label| check_overlay(cx, w, Some("reg:dialog:space-dialog"), label));
	let rested = foot_top(&mut cx);
	assert!((start - rested - 4.).abs() < 0.5, "the question rose {} px, not 4", start - rested);

	click(&mut cx, window, ctl("space-dialog", "discard-keep"));
	settle(&mut cx, window);
	cx.update(|cx| cx.set_reduce_motion(true));
	ask(&mut cx);
	assert!((foot_top(&mut cx) - rested).abs() < 0.5, "under reduced motion the question did not start in its place");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the question under reduced motion asked for frames");
}

struct RevealProbe {
	frame: gpui_kit::Entity<crate::frame::Frame>,
	read: Read<SharedString>,
}

impl Render for RevealProbe {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let color = cx.look().tokens.text.one;
		let body = part(
			("probe", "item"),
			&self.read,
			|cx| block(px(200.), px(28.), cx),
			|words, _, _| Some(Words::new(words.clone(), Role::Body, color).named("probe", "ready").into_any_element()),
			("Failed.", &self.frame),
			window,
			cx,
		);
		div().id(reg("reveal-probe")).p(px(16.)).children(body).test_support()
	}
}

/// Covers `placeholder` (pulse and reveal).
#[test]
fn placeholder_reveal_breaks_no_rule_and_rests_quietly() {
	let (mut cx, _page_window, frame) = open(400., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	let since = cx.background_executor.now() - Duration::from_secs(1);
	let (window, probe) = headless::open(&mut cx, size(px(400.), px(120.)), |_, cx| cx.new(|_| RevealProbe { frame: frame.clone(), read: Read::Waiting { since } }));
	draw(&mut cx, window);
	check_drawn(&mut cx, window, "placeholder pulse (start)");
	step_draw(&mut cx, window, 600);
	check_drawn(&mut cx, window, "placeholder pulse (middle)");
	cx.update(|cx| {
		probe.update(cx, |probe, cx| {
			probe.read = Read::Ready("Loaded".into());
			cx.notify();
		});
	});
	check_stages(&mut cx, window, 60, 250, "placeholder reveal", check_drawn);
}

/// Covers `reading`: the wash on the sidebar's file the teacher reads breathes while it reads,
/// stands still under Reduce Motion, and asks for no frame once the reading ends.
#[test]
fn the_reading_wash_breathes_breaks_no_rule_and_rests_once_read() {
	let now = clock::now_ms();
	for reduced in [false, true] {
		let (mut cx, window, frame) = open(1440., move |_| one_window_snapshot(now, 0, false, false), Place::SavedLesson("chat_bayes".into()));
		cx.update(|cx| cx.set_reduce_motion(reduced));
		settle(&mut cx, window);
		let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
		let read = |file: Option<&str>, cx: &mut HeadlessAppContext| {
			cx.update(|cx| {
				lesson.update(cx, |page, cx| {
					page.reading_file_id = file.map(SharedString::from);
					cx.notify();
				});
			});
		};
		read(Some("f_l1"), &mut cx);
		draw(&mut cx, window);
		let wash = reg("sidebar:reading-f_l1");
		assert!(cx.update_window(window, |_, w, _| w.try_find(wash.clone()).is_some()).unwrap(), "the file read has no wash");
		for at in ["start", "middle", "end"] {
			check_drawn(&mut cx, window, &format!("reading wash ({at})"));
			step_draw(&mut cx, window, 600);
		}
		let asked = frames_asked_at_rest(&mut cx, window);
		assert_eq!(asked == 0, reduced, "reduced {reduced}: the wash asked {asked} frames while it reads");
		read(None, &mut cx);
		draw(&mut cx, window);
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the wash asked for frames once the reading ended");
	}
}

/// Covers Wave P2 chrome geometry: exact top bar, hanging bar-dark dialogs/menus, and Space
/// Progress with the teacher's sheet.
#[test]
fn wave_p2_chrome_layouts_and_hanging_popups() {
	let pictures = std::env::var_os(super::GS_LAYOUT_PICTURES).is_some();

	// 1. A space's page at 1500x900 and 1100x800: unified top bar (no Study or Ask tab) & backdrop.
	for (w, h, tag) in [(1500., 900., "p2-space-1500"), (1100., 800., "p2-space-1100")] {
		let (mut cx, window, _) = super::open_in(size(px(w), px(h)), |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		let (has_study_tab, has_ask_tab) = cx
			.update_window(window, |_, window, _| (window.try_find(ctl("nav", "study")).is_some(), window.try_find(ctl("nav", "ask")).is_some()))
			.unwrap();
		assert!(!has_study_tab && !has_ask_tab, "One Window top bar hides Study and Ask tabs at {w}x{h}");
		check_drawn(&mut cx, window, tag);
		if pictures {
			headless::save_picture(&mut cx, window, tag);
		}
	}

	// 2. A space's Graph with the sidebar beside it, at the window's left.
	{
		let (mut cx, window, _) = open(1500., |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Graph });
		settle(&mut cx, window);
		let sidebar = cx.update_window(window, |_, window, _| super::reach::region_bounds(window, "reg:sidebar")).unwrap().expect("the sidebar is not beside the Graph");
		assert!(f32::from(sidebar.left()) < 16., "the sidebar must stand at the window's left, got x={:?}", sidebar.left());
		if pictures {
			headless::save_picture(&mut cx, window, "p2-graph-sidebar-1500");
		}
	}

	// 3. Space Progress with its sliding lit tab, and the teacher's sheet under its key.
	{
		let (mut cx, window, _) = open(1500., |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		check_drawn(&mut cx, window, "p2-space-progress-1500");
		if pictures {
			headless::save_picture(&mut cx, window, "p2-space-progress-1500");
		}
		press_from_keys(&mut cx, window, ctl("nav", "teacher"));
		check_overlay(&mut cx, window, Some("reg:sheet:teacher"), "p2-space-progress-teacher-1500");
		if pictures {
			headless::save_picture(&mut cx, window, "p2-space-progress-teacher-1500");
		}
	}

	// 4. The hanging dialog.
	{
		let (mut cx, window, _) = open(1500., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		press_key(&mut cx, window, "escape");
		press_key(&mut cx, window, "?");
		settle(&mut cx, window);
		let top = cx.update_window(window, |_, window, _| f32::from(window.find(reg("dialog:shortcuts")).bounds().top())).unwrap();
		assert!((top - 48.).abs() < 0.5, "the hanging dialog must pin at y=48, got {top}");
		check_overlay(&mut cx, window, Some("reg:dialog:shortcuts"), "p2-hanging-dialog-1500");
		if pictures {
			headless::save_picture(&mut cx, window, "p2-hanging-dialog-1500");
		}
	}
}

/// Summed per-channel difference between two pictures of one window inside `bounds`.
fn summed_difference(a: &headless::Picture, b: &headless::Picture, bounds: gpui_kit::Bounds<Pixels>) -> u64 {
	let to_pixel = |at: Pixels| (f32::from(at) * a.scale).round().max(0.) as u32;
	let (left, top) = (to_pixel(bounds.left()), to_pixel(bounds.top()));
	let right = to_pixel(bounds.right()).min(a.image.width());
	let bottom = to_pixel(bounds.bottom()).min(a.image.height());
	(top..bottom)
		.flat_map(|y| (left..right).map(move |x| (x, y)))
		.map(|(x, y)| a.image.get_pixel(x, y).0.iter().zip(b.image.get_pixel(x, y).0).take(3).map(|(p, q)| u64::from(p.abs_diff(q))).sum::<u64>())
		.sum()
}

/// The Graph dims for the topic under the pointer on the 100 ms hover tone (a space with 538 facts,
/// 1264 by 800): nothing yet on the frame the pointer comes onto a topic, part of the way at 50 ms,
/// all of it by 100; still all of it from one topic to the next; none within 100 ms of the pointer
/// leaving the topics. The dim is read off a far topic's stars, every 10 ms.
#[test]
fn graph_hover_dims_over_the_hover_tone() {
	use super::screens_graph::large_space_graph_fixture;
	use super::screens_graph_shapes::topic_on_screen;

	let place = Place::Space { id: "spc_prob".into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = super::open_in(size(px(1264.), px(800.)), |_| views::with_data(clock::now_ms()), place);
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.set_fixture(Some("spc_prob".into()), large_space_graph_fixture(), cx));
	});
	settle(&mut cx, window);
	// Topics 39 to 44 have no links, so pointing at one lights no line toward another.
	let spot = |cx: &mut HeadlessAppContext, at: usize| topic_on_screen(cx, &frame, &format!("t_{at:02}")).0;
	let (lead, next) = (spot(&mut cx, 39), spot(&mut cx, 41));
	let far_at = [40, 42, 43, 44].into_iter().max_by_key(|&at| {
		let p = spot(&mut cx, at);
		(f32::from(p.x - lead.x).hypot(f32::from(p.y - lead.y)).min(f32::from(p.x - next.x).hypot(f32::from(p.y - next.y)))) as i64
	});
	let far = spot(&mut cx, far_at.unwrap());
	let far_box = gpui_kit::Bounds::new(far - point(px(28.), px(28.)), size(px(56.), px(56.)));
	// The pointer leaves the topics for the picture's emptiest spot, the farthest from every topic.
	let topics: Vec<_> = (0..45).map(|at| spot(&mut cx, at)).collect();
	let canvas = cx.update(|cx| frame.read(cx).graph().read(cx).last_canvas_bounds.get());
	let grid = (0..40).flat_map(|i| (0..40).map(move |j| (i, j))).map(|(i, j)| canvas.origin + point(canvas.size.width * ((i as f32 + 0.5) / 40.), canvas.size.height * ((j as f32 + 0.5) / 40.)));
	let clearance = |p: gpui_kit::Point<Pixels>| topics.iter().map(|t| f32::from(t.x - p.x).hypot(f32::from(t.y - p.y))).fold(f32::INFINITY, f32::min);
	let empty = grid.max_by(|a, b| clearance(*a).total_cmp(&clearance(*b))).unwrap();
	draw(&mut cx, window);
	let rest = headless::picture(&mut cx, window, "graph-hover-rest-1264");

	// Each frame's dim, as the far topic's difference from rest; scaled to the full dim at the end.
	// Only the frames worth looking at are kept as pictures.
	let film = |cx: &mut HeadlessAppContext, t: u64, name: &str| {
		draw(cx, window);
		let shot = if [0, 50, 150].contains(&t) { headless::picture(cx, window, &format!("graph-hover-{name}-{t}ms-1264")) } else { headless::Picture { image: cx.capture_screenshot(window).unwrap(), scale: rest.scale } };
		(t, summed_difference(&shot, &rest, far_box))
	};
	let mut frames: Vec<(u64, u64)> = Vec::new();
	cx.update_window(window, |_, window, cx| window.pointer_move(lead, None, cx)).unwrap();
	frames.push(film(&mut cx, 0, "enter"));
	for t in (10..=150).step_by(10) {
		step_draw(&mut cx, window, 10);
		frames.push(film(&mut cx, t, "enter"));
	}
	let full = frames.last().unwrap().1 as f32;
	assert!(full > 2_000., "pointing at a topic does not dim a far topic at all (difference {full})");
	let share = |d: u64| d as f32 / full;
	let shares: Vec<(u64, f32)> = frames.iter().map(|&(t, d)| (t, share(d))).collect();
	let shown = shares.iter().map(|(t, s)| format!("{t} ms {s:.2}")).collect::<Vec<_>>().join(", ");
	assert!(shares[0].1 < 0.05, "the picture dims on the frame the pointer comes onto a topic: {shown}");
	for pair in shares.windows(2) {
		assert!(pair[1].1 >= pair[0].1 - 0.03, "the dim turns back as it comes in: {shown}");
	}
	let at = |t: u64| shares.iter().find(|(at, _)| *at == t).unwrap().1;
	assert!((0.15..=0.85).contains(&at(50)), "the dim is not part of the way at 50 ms: {shown}");
	assert!(shares.iter().filter(|(t, _)| *t >= 100).all(|(_, s)| *s > 0.95), "the dim is not whole by 100 ms: {shown}");

	// From one topic to the next the picture stays dimmed on every frame.
	frames.clear();
	cx.update_window(window, |_, window, cx| window.pointer_move(next, None, cx)).unwrap();
	frames.push(film(&mut cx, 0, "next"));
	for t in (10..=100).step_by(10) {
		step_draw(&mut cx, window, 10);
		frames.push(film(&mut cx, t, "next"));
	}
	let next_shares: Vec<String> = frames.iter().map(|&(t, d)| format!("{t} ms {:.2}", share(d))).collect();
	assert!(frames.iter().all(|&(_, d)| share(d) > 0.95), "the dim lifts between two topics: {}", next_shares.join(", "));

	// Leaving the topics, the dim goes in 100 ms, one way.
	frames.clear();
	cx.update_window(window, |_, window, cx| window.pointer_move(empty, None, cx)).unwrap();
	frames.push(film(&mut cx, 0, "leave"));
	for t in (10..=150).step_by(10) {
		step_draw(&mut cx, window, 10);
		frames.push(film(&mut cx, t, "leave"));
	}
	let leave: Vec<(u64, f32)> = frames.iter().map(|&(t, d)| (t, share(d))).collect();
	let shown = leave.iter().map(|(t, s)| format!("{t} ms {s:.2}")).collect::<Vec<_>>().join(", ");
	assert!(leave[0].1 > 0.95, "the dim is gone on the frame the pointer leaves the topics: {shown}");
	for pair in leave.windows(2) {
		assert!(pair[1].1 <= pair[0].1 + 0.03, "the dim turns back as it goes: {shown}");
	}
	assert!(leave.iter().filter(|(t, _)| *t >= 100).all(|(_, s)| *s < 0.05), "the dim is not gone within 100 ms: {shown}");
	settle(&mut cx, window);
	let asked = frames_asked_at_rest(&mut cx, window);
	assert_eq!(asked, 0, "the Graph at rest after a hover still asked for {asked} frames");
}


/// Where the field of a chat's Find starts on each frame of `film` it shows on.
fn field_starts(film: &super::screens_bar_lines::Film) -> Vec<f32> {
	film.frames.iter().filter_map(|parts| parts.iter().find(|(name, _)| name == "ctl:head:find-field").map(|(_, at)| f32::from(at.left()))).collect()
}

/// Whether `starts` move one way, toward `way` (-1 left, 1 right), never back by more than a
/// quarter point.
fn one_way(starts: &[f32], way: f32) -> bool {
	starts.windows(2).all(|pair| (pair[1] - pair[0]) * way > -0.25)
}

/// Checks that `ctl:head:find-field` is never clipped narrower than its own laid-out rounded box on
/// any frame of `film`.
fn find_field_clip_breaches(film: &super::screens_bar_lines::Film) -> Vec<String> {
	let mut breaches = Vec::new();
	for (at, (laid, shown)) in film.frames.iter().zip(&film.shown).enumerate() {
		let Some((_, box_)) = laid.iter().find(|(name, _)| name == "ctl:head:find-field") else { continue };
		let vis = shown.iter().find(|(name, _)| name == "ctl:head:find-field").map_or(px(0.), |(_, b)| b.size.width);
		if (box_.size.width - vis).abs() > px(0.5) {
			breaches.push(format!("frame {at}: find-field laid out {:.1} wide but clipped to {:.1}", f32::from(box_.size.width), f32::from(vis)));
		}
	}
	breaches
}

/// Find in a chat grows out of its key into its field and shrinks back into it, with eight spaces
/// of long names and a teacher's name 40 letters long, at 720 and 1264 points: no bar part jumps
/// or overlaps another, the field's rounded box is never clipped narrower than its layout, its
/// start moves one way as it opens and back as it closes, and the key is where it was; under Reduce
/// Motion the field is whole on the first frame and the key back in its place on the first frame
/// after Close.
#[test]
fn find_grows_out_of_its_key_and_back() {
	let now = clock::now_ms();
	let mut breaches = Vec::new();
	for width in [720., 1264.] {
		for reduced in [false, true] {
			let (mut cx, window, frame) = open(
				width,
				move |_| {
					let mut snap = with_spaces(8, now);
					snap.teacher = Read::Ready("Dr. Wilhelmina Featherstonehaugh-Bramble".into());
					snap
				},
				Place::SavedLesson(CHAT_ID.into()),
			);
			let page = load_arrival(&mut cx, &frame);
			settle(&mut cx, window);
			cx.update(|cx| cx.set_reduce_motion(reduced));
			let case = format!("{width} pt{}", if reduced { ", Reduce Motion" } else { "" });
			let finding = |cx: &mut HeadlessAppContext| cx.update(|cx| page.read(cx).find.is_some());
			let key = bounds_named(&mut cx, window, "ctl:head:find").expect("the chat's bar has Find");
			let shot = |end: &str| (!reduced).then(|| format!("find-{end}-{width}"));
			let opened = film_the_bar(&mut cx, window, |cx| click(cx, window, ctl("head", "find")), finding, shot("opens").as_deref());
			let field = bounds_named(&mut cx, window, "ctl:head:find-field").expect("Find opened its field");
			let closed = film_the_bar(&mut cx, window, |cx| click(cx, window, ctl("head", "find-close")), |cx| !finding(cx), shot("closes").as_deref());
			let key_after = bounds_named(&mut cx, window, "ctl:head:find");
			for (film, end) in [(&opened, "opening"), (&closed, "closing")] {
				breaches.extend(film.overlaps.iter().map(|breach| format!("{case}, {end}: {breach}")));
				breaches.extend(find_field_clip_breaches(film).into_iter().map(|breach| format!("{case}, {end}: {breach}")));
				if !reduced {
					breaches.extend(film.breaches.iter().map(|breach| format!("{case}, {end}: {breach}")));
				}
			}
			let (opening, closing) = (field_starts(&opened), field_starts(&closed));
			if !reduced && !(one_way(&opening, -1.) && one_way(&closing, 1.)) {
				breaches.push(format!("{case}: the field's start went {opening:?} opening and {closing:?} closing"));
			}
			if key_after.is_none_or(|after| (after.left() - key.left()).abs() > px(1.) || (after.top() - key.top()).abs() > px(1.)) {
				breaches.push(format!("{case}: Find's key was at {:?} and came back at {key_after:?}", key.origin));
			}
			if reduced {
				let first = opened.frames.first().and_then(|parts| parts.iter().find(|(name, _)| name == "ctl:head:find-field")).map(|(_, at)| at.size.width);
				if first.is_none_or(|first| (first - field.size.width).abs() > px(0.5)) {
					breaches.push(format!("{case}: the field was {first:?} wide on the first frame and rests {:?} wide", field.size.width));
				}
				let first_key = closed.frames.first().and_then(|parts| parts.iter().find(|(name, _)| name == "ctl:head:find")).map(|(_, at)| at.origin);
				if first_key.is_none_or(|first| key_after.is_none_or(|after| (first.x - after.left()).abs() > px(0.5))) {
					breaches.push(format!("{case}: on the first frame after Close the key was at {first_key:?}, and rests at {:?}", key_after.map(|after| after.origin)));
				}
			}
		}
	}
	let shown: Vec<&String> = breaches.iter().take(40).collect();
	assert!(breaches.is_empty(), "Find did not grow out of its key and back, {} times; the first {}:\n{}", breaches.len(), shown.len(), shown.iter().map(|b| b.as_str()).collect::<Vec<_>>().join("\n"));
}

/// On a depth transition (`Space -> Graph`), the rising sheet draws the window's backdrop inside
/// itself so the Space page's cards and text never bleed through behind the rising Graph.
#[test]
fn rising_sheet_covers_lower_page_without_bleed_through() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open(840., move |_| one_window_snapshot(now, 0, false, false), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	// Locate the Space page's glass panel, which sits in the lower half of the 840 pt view.
	let panel = bounds_named(&mut cx, window, "reg:progress:panel").expect("Space page has its glass panel");
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: "spc_prob".into(), page: SpacePage::Graph }, cx)));
	super::screens_graph::prepare_empty_graph(&mut cx, window, &frame, Some("spc_prob"));
	// Go back to Space, settle, then navigate to the now-empty Graph so the rising sheet is clean
	// fog where the Space page's panel stood underneath.
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }, cx)));
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: "spc_prob".into(), page: SpacePage::Graph }, cx)));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	cx.background_executor.advance_clock(Duration::from_millis(108));
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let rising = bounds_named(&mut cx, window, "travel-in").expect("rising Graph sheet present at 108 ms");
	let covered = panel.intersect(&rising);
	assert!(covered.size.width > px(20.) && covered.size.height > px(20.), "rising sheet ({rising:?}) did not reach Space panel ({panel:?}) at 108 ms");
	let mid = headless::picture(&mut cx, window, "page-change-cover-840-108ms");
	settle(&mut cx, window);
	let settled = headless::picture(&mut cx, window, "page-change-cover-840-rest");
	// Sample inside the covered region where the Space panel was: because the rising sheet paints
	// the window's backdrop aligned to the viewport, its pixels match the settled empty Graph fog
	// rather than bleeding the Space panel through.
	let sx = (f32::from(covered.left() + px(16.)) * mid.scale).round() as u32;
	let sy = (f32::from(covered.bottom() - px(12.)) * mid.scale).round() as u32;
	let (a, b) = (mid.image.get_pixel(sx, sy), settled.image.get_pixel(sx, sy));
	let diff = a.0.iter().zip(b.0).map(|(x, y)| x.abs_diff(y)).max().unwrap_or(0);
	assert!(diff <= 6, "Space page bled through the rising Graph sheet at ({sx}, {sy}): mid={a:?}, settled_fog={b:?} (diff={diff})");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "asked frames at rest after Space -> Graph travel");
}

/// Stepping between a space overview and a chat inside that space cross-fades both layers on the
/// Zen spring: overview -> chat lifts gently up, chat -> overview settles gently down, neither
/// passes through an empty frame, reduced motion cuts cleanly, and both rest at 0 frames.
#[test]
fn space_overview_and_chat_cross_fade_with_lift_and_settle() {
	let now = clock::now_ms();
	let space_place = Place::Space { id: FULL.into(), page: SpacePage::Progress };
	let chat_place = Place::SavedLesson(CHAT_ID.into());
	let (mut cx, window, frame) = open(1440., move |_| progress_full(now), space_place.clone());
	settle(&mut cx, window);
	let rest_top = bounds_named(&mut cx, window, "travel-in").expect("rest travel-in").top();
	headless::save_picture(&mut cx, window, "space-chat-00-overview");

	// Overview -> Chat (`StepIn`): incoming lifts from below while outgoing drifts gently up.
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(chat_place.clone(), cx)));
	step_draw(&mut cx, window, 40);
	let early_in = bounds_named(&mut cx, window, "travel-in").expect("StepIn travel-in at 40 ms").top();
	let early_out = bounds_named(&mut cx, window, "travel-out").expect("StepIn travel-out at 40 ms").top();
	assert!(early_in > rest_top + px(1.), "StepIn incoming did not lift from below: {early_in:?} vs rest {rest_top:?}");
	assert!(early_out < rest_top - px(1.), "StepIn outgoing did not drift upward: {early_out:?} vs rest {rest_top:?}");
	headless::save_picture(&mut cx, window, "space-chat-01-step-in-40ms");

	step_draw(&mut cx, window, 40);
	let mid_in = bounds_named(&mut cx, window, "travel-in").expect("StepIn travel-in at 80 ms").top();
	assert!(mid_in < early_in && mid_in > rest_top, "StepIn did not move monotonically toward rest: {early_in:?} -> {mid_in:?} -> {rest_top:?}");
	let mid_pic = headless::picture(&mut cx, window, "space-chat-02-step-in-80ms");
	let body_bounds = gpui_kit::Bounds::new(point(px(60.), px(80.)), size(px(1320.), px(760.)));
	assert!(headless::ink_in(&mid_pic, body_bounds) > 500, "StepIn mid-transition frame looked empty");

	settle(&mut cx, window);
	assert!(bounds_named(&mut cx, window, "travel-out").is_none(), "StepIn travel-out did not clear at rest");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "asked frames at rest after StepIn");
	headless::save_picture(&mut cx, window, "space-chat-03-chat");

	// Chat -> Overview (`StepOut`): incoming settles from above while outgoing drifts gently down.
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(space_place.clone(), cx)));
	step_draw(&mut cx, window, 40);
	let out_in = bounds_named(&mut cx, window, "travel-in").expect("StepOut travel-in at 40 ms").top();
	let out_out = bounds_named(&mut cx, window, "travel-out").expect("StepOut travel-out at 40 ms").top();
	assert!(out_in < rest_top - px(1.), "StepOut incoming did not settle from above: {out_in:?} vs rest {rest_top:?}");
	assert!(out_out > rest_top + px(1.), "StepOut outgoing did not drift downward: {out_out:?} vs rest {rest_top:?}");
	headless::save_picture(&mut cx, window, "space-chat-04-step-out-40ms");

	step_draw(&mut cx, window, 40);
	let out_mid_pic = headless::picture(&mut cx, window, "space-chat-05-step-out-80ms");
	assert!(headless::ink_in(&out_mid_pic, body_bounds) > 500, "StepOut mid-transition frame looked empty");

	settle(&mut cx, window);
	assert!(bounds_named(&mut cx, window, "travel-out").is_none(), "StepOut travel-out did not clear at rest");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "asked frames at rest after StepOut");

	// Reduce Motion: switches cleanly on frame 0 with no travel-out layer, then rests quietly once
	// the top bar's 100 ms reduced-motion opacity fade finishes.
	cx.update(|cx| cx.set_reduce_motion(true));
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(chat_place, cx)));
	draw(&mut cx, window);
	assert!(bounds_named(&mut cx, window, "travel-out").is_none(), "Reduce Motion must not draw travel-out on StepIn");
	assert_eq!(bounds_named(&mut cx, window, "travel-in").expect("reduced travel-in").top(), rest_top);
	step_draw(&mut cx, window, 150);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "asked frames at rest under Reduce Motion");
}

/// Where `id` is drawn, its page's size up and all: its left, top and width.
fn spot(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> [f32; 3] {
	cx.update_window(window, |_, window, _| {
		let at = sized_up(window, &id).or_else(|| window.try_find(id).map(|found| found.bounds())).expect("the part is drawn");
		[f32::from(at.left()), f32::from(at.top()), f32::from(at.size.width)]
	})
	.unwrap()
}

/// Covers `restack`. Leaving an untouched new space for a full one, at a width where the full space
/// rests in one column and at one where it rests side by side, the large words and the panel go
/// straight to their places as the sidebar comes in: no frame jumps (moves 12 points more than the
/// frames beside it) and no part goes more than 12 points back against its way, so the page never
/// heads for a layout the sidebar's room will not allow, never goes sideways at the pace of its
/// words' fade, and words that wrap anew on the way never move the page with them. When the sidebar
/// sets out, which waits on the spaces read anew, moves the first frames a few points. The new space's tab, gone
/// with its space, is covered by the "+" key sliding over it, never gone in one frame.
#[test]
fn leaving_a_new_space_carries_the_words_and_panel_straight_to_their_places() {
	for width in [1440., 1800.] {
		let (_scratch, app) = silent_scratch_app();
		let algebra = app.stores.spaces.create_space(&json!({ "name": "Linear Algebra" })).unwrap()["id"].as_str().unwrap().to_owned();
		app.stores.spaces.add_deadline(&algebra, &json!({ "name": "Midterm 1", "kind": "exam", "date": "2099-05-01" })).unwrap();
		gs_services::turns::lessons::create_chat(&app, "What is a vector space?", Some(&algebra)).unwrap().unwrap();
		let fresh = gs_services::spaces::add_new_space(&app).unwrap()["id"].as_str().unwrap().to_owned();
		let (mut cx, window, _frame) = open_live(app.clone(), width, Place::Space { id: fresh.clone().into(), page: SpacePage::Progress });
		let fresh_shown = ElementId::Name(format!("tab-shown:space:{fresh}").into());
		let tab = ctl("nav", &format!("space-{algebra}"));
		wait_until(&mut cx, window, "the tabs", |cx| cx.update_window(window, |_, window, _| window.try_find(tab.clone()).is_some()).unwrap());
		settle(&mut cx, window);
		click_in_sight(&mut cx, window, tab);
		let mut film: Vec<[f32; 6]> = Vec::new();
		let mut fresh_tab: Vec<f32> = Vec::new();
		for _ in 0..70 {
			cx.background_executor.advance_clock(std::time::Duration::from_micros(8333));
			cx.run_until_parked();
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
			let ([wx, wy, ww], [px, py, pw]) = (spot(&mut cx, window, reg("progress:words")), spot(&mut cx, window, reg("progress:panel")));
			film.push([wx, wy, ww, px, py, pw]);
			let tab = cx.update_window(window, |_, window, _| window.try_find(fresh_shown.clone()).map_or(0., |shown| f32::from(shown.bounds().size.width))).unwrap();
			fresh_tab.push(tab);
		}
		eprintln!("{width} new space's tab: {:?}", fresh_tab.iter().map(|v| v.round() as i32).collect::<Vec<_>>());
		assert_eq!(fresh_tab.last(), Some(&0.), "{width} wide, the new space's tab is still drawn once the row rests");
		for (at, pair) in fresh_tab.windows(2).enumerate() {
			assert!(pair[0] - pair[1] <= 16., "{width} wide, the new space's tab loses {:.0} points of its {:.0} on frame {}", pair[0] - pair[1], pair[0], at + 1);
		}
		let names = ["words left", "words top", "words width", "panel left", "panel top", "panel width"];
		let paths: Vec<Vec<f32>> = (0..names.len()).map(|at| film.iter().map(|frame| frame[at]).collect()).collect();
		for (name, path) in names.iter().zip(&paths) {
			eprintln!("{width} {name}: {:?}", path.iter().map(|v| v.round() as i32).collect::<Vec<_>>());
		}
		for (name, path) in names.iter().zip(&paths) {
			let steps: Vec<f32> = path.windows(2).map(|pair| pair[1] - pair[0]).collect();
			for (n, three) in steps.windows(3).enumerate() {
				let jump = three[1] - (three[0] + three[2]) / 2.;
				assert!(jump.abs() <= 12., "{width} wide, the {name} jumps {jump:.1} points on frame {}", n + 2);
			}
			// A width that gives a little as the page narrows under the sidebar is seen only when its
			// words wrap anew, which moves the parts' tops.
			if name.ends_with("width") {
				continue;
			}
			let way = (path[path.len() - 1] - path[0]).signum();
			let back: f32 = steps.iter().filter(|step| step.signum() == -way).map(|step| step.abs()).sum();
			assert!(back <= 12., "{width} wide, the {name} goes {back:.0} points back against its way");
		}
	}
}

/// On a tab switch between two spaces with chats, the sidebar's Chats head holds still and its rows
/// slide with the page's words: from the frame the new rows come in, the old ones are drawn for
/// several more frames, named as leaving (so taking no press), no row moves more than 6 points in a
/// frame at 120 a second, the new rows come in from beside their place, and once they rest no
/// leaving row is drawn.
#[test]
fn the_sidebar_rows_slide_with_the_page_on_a_tab_switch() {
	let (_scratch, app) = silent_scratch_app();
	let space = |name: &str, chats: &[&str]| {
		let id = app.stores.spaces.create_space(&json!({ "name": name })).unwrap()["id"].as_str().unwrap().to_owned();
		for chat in chats {
			gs_services::turns::lessons::create_chat(&app, chat, Some(&id)).unwrap().unwrap();
		}
		id
	};
	let algebra = space("Linear Algebra", &["What is a vector space?", "Eigenvalues by hand"]);
	let discrete = space("Discrete Math", &["Proof by induction"]);
	let (mut cx, window, _frame) = open_live(app.clone(), 1440., Place::Space { id: algebra.into(), page: SpacePage::Progress });
	let tab = ctl("nav", &format!("space-{discrete}"));
	let rows = |cx: &mut HeadlessAppContext| -> Vec<(String, f32)> {
		cx.update_window(window, |_, window, _| {
			let row = |name: &str| name.starts_with("ctl:sidebar") && name.contains(":chat-");
			window.elements().iter().filter_map(|el| match el.path().last() {
				Some(ElementId::Name(name)) if row(name) => Some((name.to_string(), f32::from(el.bounds().left()))),
				_ => None,
			}).collect()
		})
		.unwrap()
	};
	let head_at = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("txt:sidebar:chats-head".into())).map(|el| el.bounds().origin)).unwrap();
	wait_until(&mut cx, window, "the sidebar's chats and the tabs", |cx| rows(cx).len() == 2 && cx.update_window(window, |_, w, _| w.try_find(tab.clone()).is_some()).unwrap());
	settle(&mut cx, window);
	let chat_of = |name: &str| name.rsplit(':').next().unwrap_or_default().to_owned();
	let old: Vec<String> = rows(&mut cx).iter().map(|(name, _)| chat_of(name)).collect();
	let head = head_at(&mut cx);
	click_in_sight(&mut cx, window, tab);
	let mut film = Vec::new();
	for frame in 0..60 {
		cx.background_executor.advance_clock(Duration::from_micros(8333));
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		assert_eq!(head_at(&mut cx), head, "frame {frame}: the sidebar's Chats head moved");
		film.push(rows(&mut cx));
	}
	let rest = film.last().cloned().unwrap_or_default();
	assert!(rest.iter().all(|(name, _)| name.starts_with("ctl:sidebar:") && !old.contains(&chat_of(name))), "at rest the sidebar draws only the new space's rows: {rest:?}");
	let new: Vec<String> = rest.iter().map(|(name, _)| chat_of(name)).collect();
	let came = film.iter().position(|frame| frame.iter().any(|(name, _)| new.contains(&chat_of(name)))).expect("the new rows come");
	let old_drawn = film[came..].iter().take_while(|frame| frame.iter().any(|(name, _)| old.contains(&chat_of(name)))).count();
	assert!(old_drawn >= 6, "the old rows went {old_drawn} frames after the new ones came");
	for frame in &film[came..] {
		for (name, _) in frame.iter().filter(|(name, _)| old.contains(&chat_of(name))) {
			assert!(name.starts_with("ctl:sidebar-leaving-"), "a row of the space left is drawn live: {name}");
		}
	}
	for chat in old.iter().chain(&new) {
		let path: Vec<f32> = film.iter().filter_map(|frame| frame.iter().find(|(name, _)| &chat_of(name) == chat).map(|(_, x)| *x)).collect();
		eprintln!("sidebar row {chat}: {:?}", path.iter().map(|x| x.round() as i32).collect::<Vec<_>>());
		for pair in path.windows(2) {
			assert!((pair[1] - pair[0]).abs() <= 6., "the row {chat} moves {:.1} points in a frame: {path:?}", pair[1] - pair[0]);
		}
	}
	let first_new = film[came].iter().find(|(name, _)| new.contains(&chat_of(name))).map(|(_, x)| *x).unwrap_or_default();
	let rest_new = rest.first().map(|(_, x)| *x).unwrap_or_default();
	assert!((first_new - rest_new).abs() >= 10., "the new rows came in at their place, not from beside it: {first_new} then {rest_new}");
}
