//! The layout check: one exhaustive screen list (`screens`), drawn off screen by the Mac's text
//! system in four windows whose pages land in the four width classes, with the rules of `rules`
//! (including hollow box) and `tab_order` (Tab reach) checked on each frame. Set `GS_LAYOUT_PICTURES` to also save each screen's frame as a picture in the
//! tests' temporary folder. Rule 7, every place reached from a control, is walked in `reach`;
//! a space page's keys are pressed in `progress_keys` and the lesson's in `lesson_keys`. `motion` checks every move kind's start, middle and end and zero frames at rest;
//! `reduced_motion` walks every screen and interactive flow with Reduce motion on.

mod hover_contrast;
mod lesson_fixture;
mod lesson_keys;
mod lesson_views;
mod motion;
mod motion_qa;
mod progress_keys;
mod progress_views;
mod reach;
mod reduced_motion;
mod resize_sweep;
mod rounded_corners;
mod rules;
mod screens;
mod screens_appearance;
mod screens_approvals;
mod screens_ask;
mod screens_bar_lines;
mod screens_calc;
mod screens_chat_first_shots;
mod screens_corner_cards;
mod screens_corner_fit;
mod screens_corner_title;
mod screens_deadlines;
mod screens_diagrams;
mod screens_fields;
mod screens_files;
mod screens_ideas;
mod screens_first_run;
mod screens_graph;
mod screens_graph_facts;
mod screens_graph_shapes;
mod screens_graph_spaces;
mod screens_journey;
mod screens_lesson_close;
mod screens_lesson_layout;
mod screens_lesson_sheets;
mod screens_lesson_panels;
mod screens_live_lesson;
mod screens_magnified;
mod screens_menu_row;
mod screens_mock;
mod screens_one_window;
mod screens_one_window_p2;
mod screens_one_window_p35;
mod screens_phase3_regressions;
mod screens_os_menus;
mod screens_pan_zoom;
mod screens_plugins_demos;
mod screens_plus_page;
mod screens_popups;
mod screens_search;
mod screens_questions;
mod screens_reading;
mod screens_reading_code;
mod screens_settings;
mod screens_settings_agent;
mod screens_short_pop_ups;
mod screens_sound;
mod screens_space_dialogs;
mod screens_state;
mod screens_study;
mod screens_sync;
mod screens_tab_names;
mod screens_tab_row;
mod screens_teacher;
mod screens_top_bar;
mod screens_unsorted;
mod screens_ux_stress;
mod scroll_perf;
mod shortcuts;
mod space_page_looks;
mod space_page_motion;
mod tab_order;
mod views;
mod window_drag;

use std::time::{Duration, Instant};

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, Entity, HeadlessAppContext, Pixels, Size, px, size};

use self::rules::Found;
use crate::frame::Frame;
use crate::headless::{self, Picture};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::Width;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;

const HEIGHT: f32 = 900.;
const WIDTHS: [(f32, Width); 4] = [(720., Width::Narrow), (1100., Width::Medium), (1500., Width::Wide), (2200., Width::VeryWide)];
/// The four window sizes a sheet under the top bar is drawn and pictured at.
const SHEET_SIZES: [(f32, f32); 4] = [(720., 900.), (1100., 800.), (1440., 900.), (2200., 1100.)];
/// When set in the environment, each checked screen also writes a PNG to the temporary folder.
const GS_LAYOUT_PICTURES: &str = "GS_LAYOUT_PICTURES";

/// A frame `width` wide drawing `data` at `place`, with no change of page in motion. The records are
/// made with the time on the test's clock, which moves only when the test moves it.
fn open(width: f32, data: impl FnOnce(Instant) -> Snapshot, place: Place) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	open_in(size(px(width), px(HEIGHT)), data, place)
}

/// As `open`, in a window of `window`.
fn open_in(window: Size<Pixels>, data: impl FnOnce(Instant) -> Snapshot, place: Place) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let mut cx = headless::context();
	let data = data(cx.background_executor.now());
	let (window, frame) = headless::open(&mut cx, window, |window, cx| {
		cx.new(|cx| {
			let mut frame = Frame::fixed(data, window, cx);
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

/// The frame's elements, read into what the rules check; that no view lights two keys, no corner
/// card holds a lit key and no key is a pill; and the least heights of a key and of a top bar tile.
fn read_frame(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> (Vec<Found>, Vec<String>, Size<Pixels>, rules::KeyHeights) {
	cx.update_window(window, |_, window, cx| {
		let tokens = &cx.look().tokens;
		let elements = window.elements();
		let lit = [rules::lit_breaches(&elements), rules::no_pills(&elements)].concat();
		let least = rules::KeyHeights { key: tokens.size.key, bar: tokens.size.bar_tile_h() };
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
	[
		rules::inside_the_window(&part, viewport),
		rules::not_covered(&part),
		rules::no_text_cut_off(&part),
		rules::hollow_boxes(&part),
		rules::under_the_scrollbar(&part),
		rules::almost_fits(&part),
		rules::control_over_region(&part),
		rules::accessibility(&part, least),
		hangs,
		lit,
	]
	.concat()
}

/// Checks every geometric rule (rules 1 to 3, 5, 8 to 12 and hollow box), and that no view lights
/// two keys and no corner card holds a lit key, on the current frame.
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
	breaches.extend(rules::room(&found, viewport.width, class));
	breaches
}

/// Rules 1 to 3, the hollow box and Tab reach for the dialog `region` alone, since it covers the
/// page on purpose.
fn check_dialog_rules(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region: &str) {
	let found = cx.update_window(window, |_, window, _| Found::all(&window.elements())).unwrap();
	let viewport = cx.update_window(window, |_, window, _| window.viewport_size()).unwrap();
	let card = rules::within(found, region);
	assert!(!card.is_empty(), "{region} did not draw");
	let mut breaches = [rules::inside_the_window(&card, viewport), rules::not_covered(&card), rules::no_text_cut_off(&card), rules::hollow_boxes(&card)].concat();
	breaches.extend(tab_order::check_dialog_reach(cx, window, region));
	assert!(breaches.is_empty(), "{region} breaches:\n{}", breaches.join("\n"));
}

/// The key reaches the feed: both failed reads wait again. A failed read of the spaces shows on the
/// "+" page, which must not say there is no space while it cannot tell.
#[test]
fn try_again_on_the_plus_page_asks_for_the_failed_reads_again() {
	let (mut cx, window, frame) = open(1100., |_| views::failed(), Place::NewSpace);
	let line = cx.update_window(window, |_, window, _| (window.try_find(ElementId::Name("txt:new-space:line".into())).is_some(), window.try_find(ElementId::Name("txt:new-space:spaces-failed".into())).is_some())).unwrap();
	assert_eq!(line, (false, true), "the \"+\" page did not say the spaces could not be read, or said there is no space");
	cx.update_window(window, |_, window, cx| window.click(ctl("new-space", "spaces-failed-retry"), cx)).unwrap();
	let waiting = cx.update(|cx| {
		let data = frame.read(cx).feed().read(cx).data();
		(matches!(data.spaces, Read::Waiting { .. }), matches!(data.deadlines, Read::Waiting { .. }))
	});
	assert_eq!(waiting, (true, true), "Try again did not read the spaces and the deadlines again");
}

/// A read out for less than 150 ms leaves its part as bare dotted page; one out for longer shows blocks.
#[test]
fn placeholders_show_only_once_a_read_has_waited_150_ms() {
	// The window is fog, not one color, so each picture is held against one of a read that has just
	// begun, which draws no blocks.
	let sample = |waited: Duration, name: &str| {
		let (mut cx, window, _frame) = open(1500., |now| Snapshot::waiting(now - waited), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		let part = cx.update_window(window, |_, window, _| window.find(reg("progress:wide")).bounds()).unwrap();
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
}

/// How many pixels inside `bounds` differ between two pictures of one window by more than `by`
/// levels in some channel.
pub(super) fn differing_from(a: &Picture, b: &Picture, bounds: gpui_kit::Bounds<Pixels>, by: u8) -> usize {
	let to_pixel = |at: Pixels| (f32::from(at) * a.scale).round() as u32;
	let (left, top) = (to_pixel(bounds.left()), to_pixel(bounds.top()));
	let right = to_pixel(bounds.right()).min(a.image.width()).min(b.image.width());
	let bottom = to_pixel(bounds.bottom()).min(a.image.height()).min(b.image.height());
	(top..bottom).flat_map(|y| (left..right).map(move |x| (x, y))).filter(|&(x, y)| a.image.get_pixel(x, y).0.iter().zip(b.image.get_pixel(x, y).0).any(|(p, q)| p.abs_diff(q) > by)).count()
}

/// Largest per-channel RGB difference between two RGBA pixels.
pub(super) fn max_channel_diff(a: image::Rgba<u8>, b: image::Rgba<u8>) -> u8 {
	a.0.iter().zip(b.0).take(3).map(|(x, y)| x.abs_diff(y)).max().unwrap_or(0)
}

/// Samples a rendered headless `Picture` at logical point `(x, y)`.
pub(super) fn sample_pixel(picture: &Picture, x: Pixels, y: Pixels) -> image::Rgba<u8> {
	let px_x = (f32::from(x) * picture.scale).round().clamp(0., (picture.image.width().saturating_sub(1)) as f32) as u32;
	let px_y = (f32::from(y) * picture.scale).round().clamp(0., (picture.image.height().saturating_sub(1)) as f32) as u32;
	*picture.image.get_pixel(px_x, px_y)
}

