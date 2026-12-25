//! The layout check: one exhaustive screen list (`screens`), drawn off screen by the Mac's text
//! system in four windows whose pages land in the four width classes, with the rules of `rules`
//! (including hollow box) and `tab_order` (Tab reach) checked on each frame. Set `GS_LAYOUT_PICTURES` to also save each screen's frame as a picture in the
//! tests' temporary folder. Rule 7, every place reached from a control, is walked in `reach`;
//! a space page's keys are pressed in `progress_keys` and the lesson's in `lesson_keys`. `motion` checks every move kind's start, middle and end and zero frames at rest;
//! `reduced_motion` walks every screen and interactive flow with Reduce motion on.

mod chat_find;
mod chat_selection;
mod hover_contrast;
mod key_look;
mod latest_key;
mod lesson_fixture;
mod lesson_keys;
mod lesson_views;
mod list_fades;
mod looks;
mod looks_screens;
mod looks_sweep;
mod motion;
mod motion_perf;
mod motion_qa;
mod perf;
pub(crate) use perf::GS_PERF_MS;
mod pixels;
mod plan_card_motion;
mod press_answers;
mod progress_keys;
mod progress_views;
mod random_presses;
mod reach;
mod reading_place;
mod reduced_motion;
mod resize_sweep;
mod restack;
mod rounded_corners;
mod rules;
mod screens;
mod screens_appearance;
mod screens_approvals;
mod screens_ask;
mod screens_bar_lines;
mod screens_box_keeps;
mod screens_calc;
mod screens_chat_first_shots;
mod screens_corner_cards;
mod screens_corner_fit;
mod screens_corner_title;
mod screens_deadlines;
mod screens_diagrams;
mod screens_dup_title;
mod screens_fields;
mod screens_files;
mod screens_ideas;
mod screens_inline_plan_map;
mod screens_first_run;
mod screens_graph;
mod screens_graph_facts;
mod screens_graph_feel;
mod screens_graph_find;
mod screens_graph_shapes;
mod screens_graph_spaces;
mod screens_dock_edge;
mod screens_haptics;
mod screens_held_short;
mod screens_journey;
mod screens_lesson_close;
mod screens_lesson_layout;
mod screens_lesson_sheets;
mod screens_lesson_panels;
mod screens_live_lesson;
mod screens_long_formulas;
mod screens_magnified;
mod screens_menu_row;
mod screens_mock;
mod screens_one_window;
mod screens_one_window_p2;
mod screens_one_window_p35;
mod screens_phase3_regressions;
mod screens_os_menus;
mod screens_pan_zoom;
mod screens_plan_resize;
mod screens_plugins_demos;
mod screens_move_offer;
mod screens_moves;
mod screens_plus_page;
mod screens_model_card;
mod screens_popup_motion;
mod screens_switch;
mod screens_popups;
mod screens_problem_choices;
mod screens_search;
mod screens_search_motion;
mod screens_questions;
mod screens_reading;
mod screens_reading_code;
mod screens_reading_tables;
mod screens_settings;
mod screens_settings_agent;
mod screens_short_pop_ups;
mod screens_sidebar;
mod screens_sidebar_head;
mod screens_sidebar_rows;
mod screens_sound;
mod screens_space_dialogs;
mod screens_space_sky;
mod screens_state;
mod screens_study;
mod screens_sync;
mod screens_tab_names;
mod screens_tab_row;
mod screens_teacher;
mod screens_tool_rows;
mod screens_top_bar;
mod screens_unsaved_edits;
mod screens_unsorted;
mod screens_ux_stress;
mod screens_verdict;
mod screens_writing;
mod scroll_edge_fades;
mod scroll_glides;
mod scroll_glides_lesson;
mod scroll_perf;
mod see_through_parts;
mod shortcuts;
mod sidebar_switch;
mod space_page_looks;
mod space_page_motion;
mod tab_order;
mod views;
mod window_drag;

use std::time::{Duration, Instant};

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, Bounds, ElementId, EmptyView, Entity, HeadlessAppContext, Pixels, Size, px, size};
use gs_base::clock;

use self::pixels::{differing_from, max_channel_diff, sample_pixel};
use self::rules::Found;
use crate::frame::Frame;
use crate::headless::{self, GS_LAYOUT_PICTURES};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::Width;
use crate::os::menus::CloseWindow;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::view_state::ViewStateStore;

const HEIGHT: f32 = 900.;
/// The wide window the keys and performance checks open.
const WIDE: f32 = 1500.;
/// One frame of a 120 Hz screen, as the checks that step frames move the clock.
const FRAME: Duration = Duration::from_micros(8_333);
const WIDTHS: [(f32, Width); 4] = [(720., Width::Narrow), (1100., Width::Medium), (WIDE, Width::Wide), (2200., Width::VeryWide)];
/// The four window sizes a sheet under the top bar is drawn and pictured at.
const SHEET_SIZES: [(f32, f32); 4] = [(720., 900.), (1100., 800.), (1440., 900.), (2200., 1100.)];

/// A frame `width` wide drawing `data` at `place`, with no change of page in motion. The records are
/// made with the time on the test's clock, which moves only when the test moves it.
fn open(width: f32, data: impl FnOnce(Instant) -> Snapshot, place: Place) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	open_in(size(px(width), px(HEIGHT)), data, place)
}

/// One frame of a 120 Hz screen: the clock moves a frame, what it woke runs and the window draws.
fn step_frame(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.background_executor.advance_clock(FRAME);
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
}

/// One frame of a 120 Hz screen in a quiet window: the clock moves a frame and the window draws
/// only if the frame before asked for one. Whether it drew.
fn step_asked(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> bool {
	cx.background_executor.advance_clock(FRAME);
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| {
		let asked = window.simulate_next_frame(cx) > 0;
		if asked {
			window.draw(cx).clear(cx);
		}
		asked
	})
	.unwrap()
}

/// As `open`, in a window of `window`.
fn open_in(window: Size<Pixels>, data: impl FnOnce(Instant) -> Snapshot, place: Place) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	open_frame(window, data, place, true)
}

/// As `open_in`, with the sidebar of every space closed: for a check that measures pages at the
/// window's whole width, from one space to the next.
fn open_whole_in(window: Size<Pixels>, data: impl FnOnce(Instant) -> Snapshot, place: Place) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	open_frame(window, data, place, false)
}

fn open_frame(window: Size<Pixels>, data: impl FnOnce(Instant) -> Snapshot, place: Place, sidebars: bool) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let mut cx = headless::context();
	let data = data(cx.background_executor.now());
	let mut seen = ViewStateStore::in_memory();
	if !sidebars {
		let shown = match &place {
			Place::Space { id, .. } => Some(id.clone()),
			_ => None,
		};
		for space in data.spaces.ready().into_iter().flatten().map(|space| space.id.clone()).chain(shown) {
			seen.set_sidebar_open(&space, false);
		}
	}
	let (window, frame) = headless::open(&mut cx, window, |window, cx| {
		cx.new(|cx| {
			let mut frame = Frame::fixed_with_state(data, seen, window, cx);
			frame.open_at(place, cx);
			frame
		})
	});
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	(cx, window, frame)
}

/// Clicks `control` and lets every move it starts end.
fn click_and_settle(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: ElementId) {
	let control = reach_tab(cx, window, control);
	cx.update_window(window, |_, window, cx| window.click(control, cx)).unwrap();
	settle(cx, window);
}

/// What to click for `control`: a top-bar tab folded into "N more" is reached as a learner
/// reaches it, by opening that menu and taking its row.
fn reach_tab(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: ElementId) -> ElementId {
	let ElementId::Name(name) = &control else { return control };
	let key = match name.strip_prefix("ctl:nav:space-") {
		Some(id) if !id.starts_with("more-") => format!("space-{id}"),
		_ => return control,
	};
	if cx.update_window(window, |_, window, _| window.try_find(control.clone()).is_some()).unwrap() {
		return control;
	}
	click_and_settle(cx, window, ctl("nav", "more-spaces"));
	ctl("menu", &format!("open-{key}"))
}

/// Lets every move end: the test clock moves past the longest, and the frame is drawn twice, since
/// a sliding fill is measured on one frame and drawn on the next. That is done three times: a
/// height glide starts only once its content has been laid out at its new height, and the tab row
/// travels to its new room only as the top bar's move between its one line and its two gives it.
fn settle(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	for _ in 0..3 {
		cx.background_executor.advance_clock(Duration::from_millis(500));
		cx.update_window(window, |_, window, cx| {
			window.render_frame(cx);
			window.render_frame(cx);
		})
		.unwrap();
	}
}

/// Brings `window` to the front, as a click on it does, and lets it settle.
fn bring_to_front(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.update_window(window, |_, window, _| window.activate_window()).unwrap();
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.simulate_next_frame(cx)).unwrap();
	settle(cx, window);
}

/// Puts another window in front of `window`, as when the learner goes to another app.
fn go_to_another_app(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	let (other, _) = headless::open(cx, size(px(200.), px(100.)), |_, cx| cx.new(|_| EmptyView));
	bring_to_front(cx, other);
	settle(cx, window);
	assert!(!cx.update_window(window, |_, window, _| window.is_window_active()).unwrap(), "the window is still in front");
}

/// Closes the window, or quits the app with it open.
fn close_or_quit(cx: &mut HeadlessAppContext, window: AnyWindowHandle, close: bool) {
	if close {
		cx.update_window(window, |_, window, cx| window.dispatch_action(Box::new(CloseWindow), cx)).unwrap();
		cx.run_until_parked();
	} else {
		cx.update(|cx| cx.shutdown());
	}
}

/// Opens the space's sidebar by its key in the bar, where the window did not open it.
fn show_sidebar(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	if !sidebar_shown(cx, window) {
		click_and_settle(cx, window, ctl("head", "sidebar"));
	}
}

/// Saves the space's sidebar shut, so it stays shut at any width and text size, for a check of the
/// top bar alone: beside the page the sidebar takes the bar's room as well. Shut where it stands
/// beside the page, then back to the window's width.
fn shut_sidebar(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	let width = cx.update_window(window, |_, window, _| window.viewport_size()).unwrap();
	resize(cx, window, size(px(2400.), width.height));
	settle(cx, window);
	hide_sidebar(cx, window);
	resize(cx, window, width);
	settle(cx, window);
}

/// Closes the space's sidebar by its keys, for a check that measures the page at the window's
/// whole width. The sidebar's own checks (`screens_sidebar.rs`) hold it open at every width.
fn hide_sidebar(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	if sidebar_shown(cx, window) {
		cx.update_window(window, |_, window, cx| window.press("secondary-b", cx)).unwrap();
		settle(cx, window);
	}
}

/// Whether the space's sidebar is drawn, beside the page or over it.
fn sidebar_shown(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> bool {
	cx.update_window(window, |_, window, _| reach::region_bounds(window, "reg:sidebar").is_some()).unwrap()
}

/// Gives the window the size `to`, and fails unless it took it. A headless window takes a new size
/// only through a change of scale, so the same scale is set again once the size is in place; a
/// gpui update that stopped that would leave every check that resizes measuring the old size.
fn resize(cx: &mut HeadlessAppContext, window: AnyWindowHandle, to: Size<Pixels>) {
	let scale = cx
		.update_window(window, |_, window, _| {
			window.resize(to);
			window.scale_factor()
		})
		.unwrap();
	cx.simulate_window_scale_factor_change(window, scale);
	let took = cx.update_window(window, |_, window, _| window.viewport_size()).unwrap();
	assert_eq!(took, to, "the window did not take its new size");
}

/// Whether the check box or on-off key `control` says it is ticked, as VoiceOver reads it.
fn ticked(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: ElementId) -> Option<bool> {
	cx.update_window(window, |_, window, _| window.find(control).checked()).unwrap()
}

/// The name `control` says to a screen reader, or None when it is not drawn or has none.
fn label_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: ElementId) -> Option<String> {
	cx.update_window(window, |_, window, _| window.try_find(control).and_then(|found| found.label().map(str::to_owned))).unwrap()
}

/// What a screen reader reads for `control`: the name it was given and the words drawn in it.
fn heard(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: &ElementId) -> Option<String> {
	cx.update_window(window, |_, window, _| rules::heard(window, control)).unwrap()
}

/// The page the window shows.
fn place(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Place {
	cx.update(|cx| frame.read(cx).place())
}

/// Presses Tab until `control`, or a part of it, has the focus.
fn tab_to(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: &ElementId) {
	for _ in 0..120 {
		// Only parts on the way to the control are asked: a part laid out but not painted has no
		// focus to tell.
		let there = cx.update_window(window, |_, window, _| window.elements().iter().any(|el| el.path().contains(control) && el.focused() == Some(true))).unwrap();
		if there {
			return;
		}
		cx.update_window(window, |_, window, cx| window.press("tab", cx)).unwrap();
	}
	panic!("Tab never reached {control:?}");
}

/// Tabs to `control`, presses Enter on it and lets the frame settle, as a learner on the keyboard.
fn press_from_keys(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: ElementId) {
	tab_to(cx, window, &control);
	cx.update_window(window, |_, window, cx| window.press("enter", cx)).unwrap();
	settle(cx, window);
}

/// The teacher's key in the top bar, which opens the teacher's sheet.
fn teacher_key() -> ElementId {
	ctl("nav", "teacher")
}

/// How many animation frames the settled window asks for on one fresh draw.
fn frames_asked_at_rest(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> usize {
	cx.update_window(window, |_, window, cx| {
		window.simulate_next_frame(cx);
		window.refresh();
		window.draw(cx).clear(cx);
		window.simulate_next_frame(cx)
	})
	.unwrap()
}

/// The rules a screen with no page keeps (the first-run window, a dialog alone): inside the
/// window, nothing covered, no text cut and no hollow box.
fn window_breaches(found: &[Found], viewport: Size<Pixels>) -> Vec<String> {
	[rules::inside_the_window(found, viewport), rules::not_covered(found), rules::no_text_cut_off(found), rules::hollow_boxes(found)].concat()
}

/// The rules an overlay keeps, read on `region` alone since it covers the page on purpose: inside
/// the window, nothing covered, no text cut, and a pop-up hanging from its key in sight.
fn overlay_breaches(found: Vec<Found>, viewport: Size<Pixels>, region: &str) -> Vec<String> {
	let hanging = [rules::hanging(&found, viewport), rules::key_in_sight(&found)].concat();
	let part = rules::within(found, region);
	if part.is_empty() {
		return vec![format!("the region {region} is not drawn")];
	}
	[rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::no_text_cut_off(&part), hanging].concat()
}

/// Checks `region` alone, an open pop-up, by `overlay_breaches`, and that no control is silent.
fn check_overlay(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region: &str, label: &str) {
	let (found, silent, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), rules::silent_controls(window), window.viewport_size())).unwrap();
	let breaches = [overlay_breaches(found, viewport, region), silent].concat();
	assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
}

/// The frame's elements, read into what the rules check; that no view lights two keys, no corner
/// card holds a lit key, no key is a pill and no control is silent; and the least heights of a key and of a top bar tile.
/// A key's least is its height at the usual text size: a larger one grows keys past it.
fn read_frame(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> (Vec<Found>, Vec<String>, Size<Pixels>, rules::KeyHeights) {
	cx.update_window(window, |_, window, cx| {
		let tokens = &cx.look().tokens;
		let elements = window.elements();
		let lit = [rules::lit_breaches(&elements), rules::no_pills(&elements), rules::silent_controls(window)].concat();
		let least = rules::KeyHeights { key: crate::look::quiet::tokens().size.key, bar: tokens.size.bar_tile_h() };
		(Found::all(&elements), lit, window.viewport_size(), least)
	})
	.unwrap()
}

/// Checks an open sheet that hangs from its key in the top bar: the frame rules on what the sheet
/// holds, and that it hangs from its key (rule 13). The page it floats over is checked closed.
fn check_sheet(cx: &mut HeadlessAppContext, window: AnyWindowHandle, sheet: &str) -> Vec<String> {
	let (found, lit, viewport, least) = read_frame(cx, window);
	let hangs = [rules::hanging(&found, viewport), rules::key_in_sight(&found)].concat();
	let part = rules::within(found, &format!("reg:hang:{sheet}"));
	if part.is_empty() {
		return vec![format!("the sheet {sheet} is not drawn")];
	}
	[part_rules(&part, viewport, least), hangs, lit].concat()
}

/// The frame rules on a part that covers the page on purpose, read alone.
fn part_rules(part: &[Found], viewport: Size<Pixels>, least: rules::KeyHeights) -> Vec<String> {
	[
		rules::inside_the_window(part, viewport),
		rules::not_covered(part),
		rules::no_text_cut_off(part),
		rules::hollow_boxes(part),
		rules::under_the_scrollbar(part),
		rules::almost_fits(part),
		rules::control_over_region(part),
		rules::accessibility(part, least),
	]
	.concat()
}

/// Checks the frame while the open problem shows. Over the chat, opened from the plan bar, it
/// covers the page on purpose, so the rules read it alone; in the right column, the whole frame.
fn check_problem_shown(cx: &mut HeadlessAppContext, window: AnyWindowHandle, class: Width) -> Vec<String> {
	let (found, lit, viewport, least) = read_frame(cx, window);
	let over = rules::within(found, "reg:focus:problem-focus");
	if over.is_empty() {
		return check_frame_rules(cx, window, class);
	}
	[part_rules(&over, viewport, least), lit].concat()
}

/// Checks every geometric rule (rules 1 to 3, 5, 8 to 12 and hollow box), and that no view lights
/// two keys and no corner card holds a lit key, on the current frame. `class` is the window's width
/// class: with the sidebar beside the page, the page is composed for the class of the room left.
fn check_frame_rules(cx: &mut HeadlessAppContext, window: AnyWindowHandle, class: Width) -> Vec<String> {
	let (found, lit, viewport, least) = read_frame(cx, window);
	let mut breaches = [
		rules::inside_the_window(&found, viewport),
		rules::not_covered(&found),
		rules::covers_hide_the_page(&found),
		rules::no_text_cut_off(&found),
		rules::choice_tiles_level(&found),
		rules::plan_cells_level(&found),
		rules::hollow_boxes(&found),
		rules::tabs_in_row(&found),
		rules::under_the_scrollbar(&found),
		rules::almost_fits(&found),
		rules::control_over_region(&found),
		rules::hanging(&found, viewport),
		rules::key_in_sight(&found),
		rules::bars_in_sight(&found),
		rules::accessibility(&found, least),
		lit,
	]
	.concat();
	let room = rules::page_room(&found, viewport.width, cx.update(|cx| cx.look().tokens.bar_grow()));
	breaches.extend(rules::room(&found, room, if room == viewport.width { class } else { Width::of(room) }));
	breaches
}

/// Rules 1 to 3, the hollow box and Tab reach for the dialog `region` alone, since it covers the
/// page on purpose.
fn check_dialog_rules(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region: &str) {
	let found = cx.update_window(window, |_, window, _| Found::all(&window.elements())).unwrap();
	let viewport = cx.update_window(window, |_, window, _| window.viewport_size()).unwrap();
	let card = rules::within(found, region);
	assert!(!card.is_empty(), "{region} did not draw");
	let mut breaches = window_breaches(&card, viewport);
	breaches.extend(tab_order::check_dialog_reach(cx, window, region));
	assert!(breaches.is_empty(), "{region} breaches:\n{}", breaches.join("\n"));
}

/// The key reaches the feed: both failed reads wait again. A failed read of the spaces shows on the
/// "+" page, which makes no space while it cannot tell whether one is open.
#[test]
fn try_again_on_the_plus_page_asks_for_the_failed_reads_again() {
	let (mut cx, window, frame) = open(1100., |_| views::failed(), Place::NewSpace);
	let failed = cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("txt:new-space:spaces-failed".into())).is_some()).unwrap();
	assert!(failed, "the \"+\" page did not say the spaces could not be read");
	cx.update_window(window, |_, window, cx| window.click(ctl("new-space", "spaces-failed-retry"), cx)).unwrap();
	let waiting = cx.update(|cx| {
		let data = frame.read(cx).feed().read(cx).data();
		(matches!(data.spaces, Read::Waiting { .. }), matches!(data.deadlines, Read::Waiting { .. }))
	});
	assert_eq!(waiting, (true, true), "Try again did not read the spaces and the deadlines again");
}

/// A read out for less than 150 ms leaves its part as bare dotted page; one out for longer shows
/// blocks, where the page that lands draws its parts.
#[test]
fn placeholders_show_only_once_a_read_has_waited_150_ms() {
	// The window is fog, not one color, so each picture is held against one of a read that has just
	// begun, which draws no blocks.
	let sample = |waited: Duration, name: &str| {
		let (mut cx, window, _frame) = open(1500., |now| Snapshot::waiting(now - waited), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		let part = cx.update_window(window, |_, window, _| reach::region_bounds(window, "reg:progress:wide")).unwrap().expect("the waiting page");
		(headless::picture(&mut cx, window, name), part)
	};
	let (bare, part) = sample(Duration::ZERO, "placeholders-bare");
	let (unseen_pic, _) = sample(Duration::from_millis(100), "placeholders-unseen");
	let (shown_pic, _) = sample(Duration::from_millis(200), "placeholders-shown");
	let unseen = differing_from(&unseen_pic, &bare, part, 4);
	let shown = differing_from(&shown_pic, &bare, part, 4);
	// At 100 ms the space page's blocks are kept unseen; at 200 ms they fill a much larger area.
	assert!(unseen < 5_000, "unexpected placeholder blocks drawn before 150 ms ({unseen} pixels differ)");
	assert!(shown > unseen + 20_000, "placeholder blocks were not drawn after 150 ms (unseen={unseen}, shown={shown})");
	// Two things in the space would open its sidebar beside the page, which the waiting page has not.
	let landed = |_| Snapshot { lessons: Read::Ready(Default::default()), ..views::no_deadlines(clock::now_ms()) };
	let (mut cx, window, _frame) = open(1500., landed, Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	let panel = cx.update_window(window, |_, window, _| window.find(reg("progress:panel")).bounds()).unwrap();
	let middle = Bounds::centered_at(panel.center(), size(px(80.), px(80.)));
	let there = differing_from(&shown_pic, &bare, middle, 4);
	assert!(there > 1_000, "no block stands where the page draws its panel, {panel:?} ({there} pixels differ)");
}

