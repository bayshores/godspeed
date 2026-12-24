//! Layout, interaction, and live-service checks for the unified plain-chat flow (`Place::SavedLesson`
//! without a running plan) and a space page's composer (`Ask` + `Study` keys, model/effort
//! picker with Effort slider, unhealthy setup card, skipped ignorable check card, active tools +
//! background helpers, and real `gs_services` `create_chat` + `all_sessions` + `set_chat_model`
//! round-trip).

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, Context, ElementId, Entity, HeadlessAppContext, Render, SharedString, Window, div, px, size};
use gs_base::clock;
use gs_base::config::Paths;
use gs_core::contracts::chat::ChatKind;
use gs_core::session::turn_cause::TurnCause;
use gs_services::app::agent_models::Model;
use gs_services::turns::lessons::create_chat;
use gs_services::workspace::{all_sessions, set_chat_model};

use super::lesson_fixture;
use super::screens_appearance::{settle_until, settle_until_listed, with_services};
use super::screens_settings_agent::locked;
use super::screens_tab_row::bounds_named;
use super::rules::{self, Found};
use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, tab_order, views};
use crate::derive::settings_agent::{AgentHealthSummary, SetupFix};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::look::quiet::setup_foot;
use crate::pages::{Place, SpacePage};
use crate::pages::ask::{AskFixture, AskPage, SetupCard};
use crate::pages::lesson::Waits;
use crate::derive::lesson_box::BoxAction;
use crate::records::lesson::{BackgroundJob, LessonRecord, LiveWork, WorkStep, read_lesson};

pub(super) fn sample_models() -> Vec<Model> {
	vec![
		// Claude Code's list as the runtime reads it: its own default row, named for the model it
		// runs, then its alias rows.
		Model { id: "default".into(), name: "Default (Opus 5.5)".into(), default: true, efforts: ["low", "medium", "high"].map(str::to_owned).to_vec(), default_effort: None },
		Model { id: "opus".into(), name: "Opus".into(), default: false, efforts: Vec::new(), default_effort: None },
		Model { id: "haiku".into(), name: "Haiku".into(), default: false, efforts: Vec::new(), default_effort: None },
	]
}

/// A space closed after its page was drawn refuses the chat its Ask box starts: the box says why in
/// the services' own words, and no chat is made.
#[test]
fn an_ask_in_a_space_closed_meanwhile_says_why() {
	let (_scratch, app, mut cx, window, frame) = with_services();
	let space = app.stores.spaces.create_space(&gs_json::json!({ "name": "Calculus" })).unwrap()["id"].as_str().unwrap().to_owned();
	settle_until_listed(&mut cx, window, &frame, &[&space]);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: space.clone().into(), page: SpacePage::Progress }, cx)));
	settle(&mut cx, window);
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	let ready = AgentHealthSummary { askable: true, title: None, detail: None, fix: None, ..unhealthy_setup() };
	cx.update(|cx| ask.update(cx, |page, cx| page.set_fixture(AskFixture { models: sample_models(), health: ready }, cx)));
	let writing = cx.update(|cx| ask.read(cx).writing().clone());
	cx.update(|cx| writing.update(cx, |box_, cx| box_.set_text("What is a limit?".to_owned(), cx)));
	// The line is caught as the page shows it: hearing of the close, the window then moves to a new
	// space, whose box starts clean.
	let said = Rc::new(RefCell::new(None));
	let _said = cx.update(|cx| {
		let said = said.clone();
		cx.observe(&ask, move |ask, cx| {
			if let Some(line) = ask.read(cx).failed_line() {
				said.replace(Some(line));
			}
		})
	});
	// Closed in the services before the page hears of it.
	app.stores.spaces.update_space(&space, &gs_json::json!({ "closed": true })).unwrap();
	cx.update(|cx| ask.update(cx, |page, cx| page.submit_box(cx)));
	settle_until(&mut cx, window, |_| said.borrow().is_some());
	assert_eq!(said.take(), Some("That space was closed or deleted.".into()), "the box does not say why the space took no chat");
	assert!(app.stores.chats.list_chats().is_empty(), "a chat was made in a closed space");
}

/// The first message sent from an empty space's box takes the window into its chat with the page
/// still asking its question: the chat, made before the window steps into it, never shows the page
/// as the space's overview, on any frame of the way. The page's box is not held with it: while the
/// chat is made, its Ideas key is inactive.
#[test]
fn the_first_message_steps_into_its_chat_without_showing_the_overview() {
	let (_scratch, app, mut cx, window, frame) = with_services();
	let space = app.stores.spaces.create_space(&gs_json::json!({ "name": "Calculus" })).unwrap()["id"].as_str().unwrap().to_owned();
	settle_until_listed(&mut cx, window, &frame, &[&space]);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: space.clone().into(), page: SpacePage::Progress }, cx)));
	// The page asks once its own read lands, on another thread.
	settle_until(&mut cx, window, |cx| bounds_named(cx, window, "txt:progress:question").is_some());
	assert!(bounds_named(&mut cx, window, "txt:progress:question").is_some(), "the empty space does not ask its question");
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	let ready = AgentHealthSummary { askable: true, title: None, detail: None, fix: None, ..unhealthy_setup() };
	cx.update(|cx| ask.update(cx, |page, cx| page.set_fixture(AskFixture { models: sample_models(), health: ready }, cx)));
	let writing = cx.update(|cx| ask.read(cx).writing().clone());
	cx.update(|cx| writing.update(cx, |box_, cx| box_.set_text("hello".to_owned(), cx)));
	settle(&mut cx, window);
	cx.update(|cx| ask.update(cx, |page, cx| page.submit_box(cx)));
	// Drawn before the window hears back from the thread that makes the chat, so the box is always
	// checked while the chat is still made.
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	assert!(cx.update(|cx| ask.read(cx).sending()), "Send did not start a chat");
	let ideas_off = cx.update_window(window, |_, window, _| window.try_find(ctl("progress", "ideas")).map(|key| key.disabled() == Some(true))).unwrap();
	assert_eq!(ideas_off, Some(true), "the first frame after Send held the box, its Ideas key still active");
	let in_chat = |cx: &mut HeadlessAppContext| matches!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(_));
	// The chat is made on another thread, so the frames are drawn as it is.
	let mut at = 0;
	while !(in_chat(&mut cx) && bounds_named(&mut cx, window, "travel-out").is_none()) {
		assert!(bounds_named(&mut cx, window, "txt:progress:space-name").is_none(), "frame {at} after Send showed the space's overview");
		assert!(at < 3000, "the window did not step into the chat");
		std::thread::sleep(Duration::from_millis(1));
		super::step_frame(&mut cx, window);
		at += 1;
	}
	// Back on the space's page, now holding the chat, the overview names the space.
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: space.clone().into(), page: SpacePage::Progress }, cx)));
	settle(&mut cx, window);
	assert!(bounds_named(&mut cx, window, "txt:progress:space-name").is_some(), "the overview does not name the space, so the check saw nothing");
}

pub(super) fn unhealthy_setup() -> AgentHealthSummary {
	AgentHealthSummary {
		agent: "claude".into(),
		checking: false,
		askable: false,
		title: Some("Sign in to Claude Code to ask.".into()),
		detail: Some("Your session expired. Sign in again to continue asking Quigley.".into()),
		fix: Some(SetupFix::SignIn),
		first: None,
		login_url: None,
		login_takes_code: false,
		login_failed: None,
		updating: None,
		update_line: None,
		update_failed: None,
	}
}

fn open_space_with_fixture(width: f32, fixture: AskFixture) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	cx.update(|cx| {
		let ask = frame.read(cx).ask_page().clone();
		ask.update(cx, |page, cx| page.set_fixture(fixture, cx));
	});
	settle(&mut cx, window);
	settle(&mut cx, window);
	(cx, window, frame)
}

fn open_plain_chat(width: f32, record: LessonRecord) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let now = clock::now_ms();
	let chat_id = record.id.clone();
	let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now), Place::SavedLesson(chat_id));
	cx.update(|cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |page, cx| page.apply_record(record, false, cx));
	});
	settle(&mut cx, window);
	settle(&mut cx, window);
	(cx, window, frame)
}

fn check_space_fixture_across_widths(label: &str, make_fixture: impl Fn() -> AskFixture) {
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_space_with_fixture(width, make_fixture());
		let mut breaches = check_frame_rules(&mut cx, window, class);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		cx.background_executor.advance_clock(Duration::from_secs(4));
		cx.run_until_parked();
		settle(&mut cx, window);
		let asked = frames_asked_at_rest(&mut cx, window);
		if asked > 0 {
			breaches.push(format!("motion at rest: asked for {asked} frames after settling"));
		}
		assert!(breaches.is_empty(), "{label} in {width}x{HEIGHT}:\n{}", breaches.join("\n"));
	}
}

/// A plain chat after a failed turn: the error well with "Try again" over the writing row.
#[test]
fn a_failed_turn_shows_in_the_error_well_at_all_four_widths() {
	for (width, class) in WIDTHS {
		let record = lesson_fixture::plain_chat_record("chat_plain_err", "Prepare me for the Probability midterm", Some("spc_prob"), false);
		let (mut cx, window, frame) = open_plain_chat(width, record);
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |page, cx| page.set_fixture_failure(Some(crate::pages::lesson_state::Failed::line("model error")), cx));
		});
		settle(&mut cx, window);
		let mut breaches = check_frame_rules(&mut cx, window, class);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		cx.background_executor.advance_clock(Duration::from_secs(4));
		cx.run_until_parked();
		settle(&mut cx, window);
		let asked = frames_asked_at_rest(&mut cx, window);
		if asked > 0 {
			breaches.push(format!("motion at rest: asked for {asked} frames after settling"));
		}
		assert!(breaches.is_empty(), "plain-chat-error in {width}x{HEIGHT}:\n{}", breaches.join("\n"));
	}
}

/// Overview composer's model key shows the model list above the Effort line, updates effort
/// live without closing the popover, and hides Effort when the active model takes none.
fn check_effort_menu(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	click_and_settle(cx, window, ctl("study", "model"));
	let item = |cx: &mut HeadlessAppContext, id: &str| cx.update_window(window, |_, window, _| window.try_find(ctl("menu", id)).is_some()).unwrap();
	let open = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.try_find(reg("menu:study-model")).is_some()).unwrap();
	assert!(item(cx, "study-effort-0") && item(cx, "study-effort-3") && !item(cx, "study-effort-4"), "Default, Low, Medium, High");
	assert!(item(cx, "study-model-2") && !item(cx, "study-model-3"), "Claude Code's own default row is the one Default row");
	let heading = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("txt:menu:study-effort-heading".into())).map(|found| found.bounds())).unwrap();
	let (slider, model) = cx.update_window(window, |_, window, _| (window.find(reg("study:effort-slider")).bounds(), window.find(ctl("menu", "study-model-2")).bounds())).unwrap();
	assert!(heading(cx).is_some_and(|word| word.top() > model.bottom() && word.right() <= slider.left()), "Effort stands under the models, beside its slider");
	headless::save_picture(cx, window, "study-model-menu-1500");
	click_and_settle(cx, window, ctl("menu", "study-effort-3"));
	assert!(open(cx), "picking effort on the slider keeps the popover open");
	assert_eq!(
		cx.update(|cx| frame.read(cx).feed().read(cx).data().models.default_effort.clone()),
		Some("high".into()),
		"picking effort updates the sticky default"
	);
	// Switch to Opus, which takes no effort: closes popover, and reopening lists no Effort section.
	click_and_settle(cx, window, ctl("menu", "study-model-1"));
	assert!(!open(cx), "picking a model closes the popover");
	assert_eq!(
		cx.update(|cx| frame.read(cx).feed().read(cx).data().models.default_model.clone()),
		Some("opus".into()),
		"picking a model updates the sticky default"
	);
	click_and_settle(cx, window, ctl("study", "model"));
	assert!(!item(cx, "study-effort-0") && heading(cx).is_none(), "a model that takes no effort lists none, nor its slider");
	click_and_settle(cx, window, ctl("study", "model"));
}

#[test]
fn study_model_popover_renders_compact_with_effort_slider() {
	let five_claude_models = || {
		let all_efforts: Vec<String> = ["low", "medium", "high", "xhigh", "max"].map(str::to_owned).to_vec();
		let std_efforts: Vec<String> = ["low", "medium", "high"].map(str::to_owned).to_vec();
		vec![
			Model { id: "default".into(), name: "Default (Opus 5.5)".into(), default: true, efforts: all_efforts.clone(), default_effort: None },
			Model { id: "opus".into(), name: "Opus 5.5".into(), default: false, efforts: all_efforts, default_effort: None },
			Model { id: "fable".into(), name: "Fable 5.2".into(), default: false, efforts: std_efforts.clone(), default_effort: None },
			Model { id: "sonnet".into(), name: "Sonnet 5.5".into(), default: false, efforts: std_efforts, default_effort: None },
			Model { id: "haiku".into(), name: "Haiku 5.5".into(), default: false, efforts: Vec::new(), default_effort: None },
		]
	};
	{
		let tag = "study-model-popover-dark-1440";
		let fixture = AskFixture { models: five_claude_models(), health: AgentHealthSummary::default() };
		let (mut cx, window, frame) = open_space_with_fixture(1440., fixture);
		cx.update(|cx| {
			let ask = frame.read(cx).ask_page().clone();
			ask.update(cx, |page, cx| page.pick_effort(Some("high".into()), cx));
		});
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("study", "model"));
		let (found, viewport, pop_bounds) = cx
			.update_window(window, |_, window, _| {
				let elements = window.elements();
				let pop = window.find(reg("menu:study-model")).bounds();
				(Found::all(&elements), window.viewport_size(), pop)
			})
			.unwrap();
		let pop_h = f32::from(pop_bounds.size.height);
		assert!((250. ..=290.).contains(&pop_h), "{tag}: expected compact height 250..=290 px, got {pop_h:.1}");
		assert!(f32::from(pop_bounds.top()) > 120., "{tag}: popover top {:.1} should sit well below the top bar", f32::from(pop_bounds.top()));
		let part = rules::within(found, "reg:menu:study-model");
		assert!(!part.is_empty(), "{tag}: popover region not drawn");
		let breaches = [rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::no_text_cut_off(&part)].concat();
		assert!(breaches.is_empty(), "{tag} breaches:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "{tag}: asked for frames at rest");
		headless::save_picture(&mut cx, window, tag);

		// Click Extra high on the slider -> updates live without closing.
		click_and_settle(&mut cx, window, ctl("menu", "study-effort-4"));
		assert_eq!(cx.update(|cx| frame.read(cx).feed().read(cx).data().models.default_effort.clone()), Some("xhigh".into()));
		let still_open = cx.update_window(window, |_, window, _| window.try_find(reg("menu:study-model")).is_some()).unwrap();
		assert!(still_open, "{tag}: Effort slider click must not close the popover");
	}
}

/// Samples the horizontal center (in logical points) of the `14×14 px` square slider thumb from a
/// rendered frame by inspecting a scanline 5 pt above the track center, where only the thumb sits
/// (above both the `2 px` track and the `4×4 px` stop ticks).
fn slider_thumb_center_x(picture: &headless::Picture, track: gpui_kit::Bounds<gpui_kit::Pixels>) -> f32 {
	let y = ((f32::from(track.center().y) - 5.) * picture.scale).round() as u32;
	let x0 = (f32::from(track.left()) * picture.scale).floor().max(0.) as u32;
	let x1 = ((f32::from(track.right()) * picture.scale).ceil() as u32).min(picture.image.width());
	let (mut sum, mut count) = (0f32, 0u32);
	for x in x0..x1 {
		let p = picture.image.get_pixel(x, y);
		if p.0[0] > 140 && p.0[1] > 140 && p.0[2] > 140 {
			sum += (x as f32) / picture.scale;
			count += 1;
		}
	}
	assert!(count > 0, "expected bright slider thumb pixels at y={y} across x={x0}..{x1}");
	sum / (count as f32)
}

#[test]
fn study_effort_slider_glides_monotonically_snaps_under_reduced_motion_and_never_double_jumps() {
	use gpui_kit::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point};

	let all_efforts: Vec<String> = ["low", "medium", "high", "xhigh", "max"].map(str::to_owned).to_vec();
	let std_efforts: Vec<String> = ["low", "medium", "high"].map(str::to_owned).to_vec();
	let models = vec![
		Model { id: "default".into(), name: "Default (Opus 5.5)".into(), default: true, efforts: all_efforts.clone(), default_effort: None },
		Model { id: "opus".into(), name: "Opus 5.5".into(), default: false, efforts: all_efforts, default_effort: None },
		Model { id: "fable".into(), name: "Fable 5.2".into(), default: false, efforts: std_efforts.clone(), default_effort: None },
		Model { id: "sonnet".into(), name: "Sonnet 5.5".into(), default: false, efforts: std_efforts, default_effort: None },
		Model { id: "haiku".into(), name: "Haiku 5.5".into(), default: false, efforts: Vec::new(), default_effort: None },
	];
	let fixture = AskFixture { models, health: AgentHealthSummary::default() };
	let (mut cx, window, _frame) = open_space_with_fixture(1440., fixture);
	click_and_settle(&mut cx, window, ctl("study", "model"));
	let track = cx.update_window(window, |_, window, _| window.find(reg("study:effort-slider")).bounds()).unwrap();

	// 1. At rest on Default (stop 0).
	let pic_start = headless::picture(&mut cx, window, "study-model-popover-glide-start-1440");
	let x_start = slider_thumb_center_x(&pic_start, track);

	// 2. Click Max (stop 5) and advance partway through the 160 ms `moves.turn` curve.
	cx.update_window(window, |_, window, cx| window.click(ctl("menu", "study-effort-5"), cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	cx.background_executor.advance_clock(Duration::from_millis(40));
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let pic_mid1 = headless::picture(&mut cx, window, "study-model-popover-mid-glide-1440");
	let x_mid1 = slider_thumb_center_x(&pic_mid1, track);

	cx.background_executor.advance_clock(Duration::from_millis(45));
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let pic_mid2 = headless::picture(&mut cx, window, "study-model-popover-mid-glide-late-1440");
	let x_mid2 = slider_thumb_center_x(&pic_mid2, track);

	cx.background_executor.advance_clock(Duration::from_millis(180));
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let pic_end = headless::picture(&mut cx, window, "study-model-popover-glide-end-1440");
	let x_end = slider_thumb_center_x(&pic_end, track);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "settled slider must ask for 0 frames");
	assert!(
		x_start + 15. < x_mid1 && x_mid1 + 5. < x_mid2 && x_mid2 + 5. < x_end,
		"expected monotonic thumb glide: start={x_start:.1}, mid1={x_mid1:.1}, mid2={x_mid2:.1}, end={x_end:.1}"
	);

	// 3. Under reduced motion, stepping back to Default snaps immediately with 0 frames at rest.
	cx.update(|cx| cx.set_reduce_motion(true));
	cx.update_window(window, |_, window, cx| window.click(ctl("menu", "study-effort-0"), cx)).unwrap();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let pic_reduced = headless::picture(&mut cx, window, "study-model-popover-reduced-1440");
	let x_reduced = slider_thumb_center_x(&pic_reduced, track);
	assert!((x_reduced - x_start).abs() <= 2.0, "reduced motion should snap thumb immediately ({x_reduced:.1} vs {x_start:.1})");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "reduced-motion slider must be at rest immediately");

	// 4. Hovering a stop brightens its tick smoothly (test on stop 4 while thumb is at stop 0).
	cx.update(|cx| cx.set_reduce_motion(false));
	let stop4 = cx.update_window(window, |_, window, _| window.find(ctl("menu", "study-effort-4")).bounds()).unwrap();
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: stop4.center(), ..Default::default() }), cx)
	})
	.unwrap();
	cx.background_executor.advance_clock(Duration::from_millis(140));
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let pic_hover = headless::picture(&mut cx, window, "study-model-popover-hover-1440");
	let tick_luma = |idx: usize| {
		let w = f32::from(track.size.width);
		// A tick sits where the knob's center rests on its stop.
		let knob = crate::kit::slider::THUMB_SIZE;
		let cx_pt = f32::from(track.left()) + knob / 2. + (w - knob) * (idx as f32 / 5.);
		let px_x = (cx_pt * pic_hover.scale).round() as u32;
		let px_y = (f32::from(track.center().y) * pic_hover.scale).round() as u32;
		pic_hover.image.get_pixel(px_x, px_y).0[0]
	};
	assert!(tick_luma(4) > tick_luma(3) + 20, "hovered stop tick should brighten over unhovered empty tick ({} vs {})", tick_luma(4), tick_luma(3));

	// 5. Boundary click near the inner edge of stop 0 on a 4-stop slider never double-jumps.
	let fixture4 = AskFixture { models: sample_models(), health: AgentHealthSummary::default() };
	let (mut cx4, window4, frame4) = open_space_with_fixture(1440., fixture4);
	click_and_settle(&mut cx4, window4, ctl("study", "model"));
	let track4 = cx4.update_window(window4, |_, window, _| window.find(reg("study:effort-slider")).bounds()).unwrap();
	let boundary_pt = point(track4.left() + px(48.), track4.center().y);
	cx4.update_window(window4, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: boundary_pt, click_count: 1, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: boundary_pt, click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();
	settle(&mut cx4, window4);
	assert_eq!(
		cx4.update(|cx| frame4.read(cx).feed().read(cx).data().models.default_effort.clone()),
		Some("low".into()),
		"boundary click at x=+48 must stay on Low without snapping back to Default"
	);
}

#[test]
pub(super) fn ask_screens_and_interactions_pass_at_all_four_widths() {
	// 1. Plain chat on LessonPage with a skipped ignorable check across all four widths:
	//    verifies Skipped badge renders cleanly and Continue never appears without a running plan.
	for (width, class) in WIDTHS {
		let record = lesson_fixture::plain_chat_record("chat_plain_skip", "Prepare me for the Probability midterm", Some("spc_prob"), true);
		let (mut cx, window, frame) = open_plain_chat(width, record);
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("lesson", "next")).is_none()).unwrap(), "plain chat must never show Continue at {width}");
		assert!(
			cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("txt:lesson:answered-2-verdict".into())).is_some()).unwrap(),
			"skipped ignorable check should show its quiet Skipped badge at {width}"
		);
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("head", "more")).is_some()).unwrap(), "plain chat should show More in top bar at {width}");
		let mut breaches = check_frame_rules(&mut cx, window, class);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		cx.background_executor.advance_clock(Duration::from_secs(4));
		cx.run_until_parked();
		settle(&mut cx, window);
		let asked = frames_asked_at_rest(&mut cx, window);
		if asked > 0 {
			breaches.push(format!("motion at rest: asked for {asked} frames after settling"));
		}
		assert!(breaches.is_empty(), "plain-chat-skipped in {width}x{HEIGHT}:\n{}", breaches.join("\n"));
		if (width - 1500.).abs() < 1. {
			headless::save_picture(&mut cx, window, "plain-chat-skipped-1500");
		}
	}

	// 2. A space page's composer with unhealthy setup card across all four widths.
	check_space_fixture_across_widths("space-unhealthy-setup", || AskFixture { models: sample_models(), health: unhealthy_setup() });
	let (mut cx, window, _) = open_space_with_fixture(1440., AskFixture { models: sample_models(), health: unhealthy_setup() });
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("study:setup-foot")).is_some()).unwrap(), "setup card missing on a space page when agent is unhealthy");
	for opt in ["setup-pick-claude", "setup-pick-codex", "setup-pick-antigravity"] {
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("study", opt)).is_some()).unwrap(), "setup card missing {opt}");
	}

	// 3. Interactive checks: Model/Effort menu, typing + clicking Ask, and a pick from Ideas.
	check_composer_interactions();
}

#[test]
fn ask_setup_foot_three_way_switcher_fits_narrow_and_zoomed() {
	let pictures = std::env::var_os(super::GS_LAYOUT_PICTURES).is_some();
	for (width, scale) in [(640., 1.0), (720., 1.0), (1440., 1.0), (640., 1.5), (720., 1.5), (1440., 1.5), (640., 2.0), (1440., 2.0)] {
		let mut health = unhealthy_setup();
		health.agent = "antigravity".into();
		health.title = Some("Sign in to Antigravity to start.".into());
		// The widest key the card can hold.
		health.fix = Some(SetupFix::Open { label: "Reinstall godspeed", link: "https://learnatgodspeed.com".into() });
		let mut signing_in = health.clone();
		signing_in.login_url = Some("https://example.com/sign-in".into());
		signing_in.login_takes_code = true;
		for (state, health) in [("setup", health), ("signing-in", signing_in)] {
			let (mut cx, window) = open_setup_foot(width, scale, health);
			if pictures {
				headless::save_picture(&mut cx, window, &format!("agy-ask-{state}-{width}-z{scale}"));
			}
		}
	}
}

/// A space's page with the setup card for `health`, which must fit at this width and text size.
fn open_setup_foot(width: f32, scale: f32, health: AgentHealthSummary) -> (HeadlessAppContext, AnyWindowHandle) {
	let (mut cx, window, frame) = open_space_with_fixture(width, AskFixture { models: sample_models(), health });
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_text_size(scale, cx)));
	settle(&mut cx, window);
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let part = rules::within(found, "reg:study:setup-foot");
	assert!(!part.is_empty(), "setup-foot missing at {width} zoom {scale}");
	let breaches = [rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::no_text_cut_off(&part)].concat();
	assert!(breaches.is_empty(), "ask setup-foot at {width}x{HEIGHT} zoom {scale}:\n{}", breaches.join("\n"));
	(cx, window)
}

#[test]
fn ask_setup_foot_offers_node_beside_install_when_the_install_needs_it() {
	let mut health = unhealthy_setup();
	health.agent = "codex".into();
	health.title = Some("Codex isn't installed yet.".into());
	health.fix = Some(SetupFix::RunInstall);
	health.first = Some(SetupFix::Open { label: "Get Node.js", link: "https://example.com/node".into() });
	health.update_failed = Some("Installing Codex needs Node.js. Install Node.js, then try again.".into());
	let (mut cx, window) = open_setup_foot(640., 1.5, health);
	for thing in ["setup-first", "setup-fix"] {
		let shown = cx.update_window(window, |_, window, _| window.try_find(ctl("study", thing)).is_some()).unwrap();
		assert!(shown, "{thing} is not on the card");
	}
}

/// The setup card alone, as it is drawn while the setup runs something or not.
struct SetupFoot {
	ask: Entity<AskPage>,
	health: AgentHealthSummary,
	busy: bool,
	error: Option<SharedString>,
	runs: bool,
}

impl Render for SetupFoot {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let mut card = SetupCard::of(self.ask.clone(), cx);
		card.health = self.health.clone();
		card.busy = self.busy;
		card.error = self.error.clone();
		card.runs = self.runs;
		div().size_full().p(px(24.)).children(setup_foot(&card, window, cx))
	}
}

/// The setup card stays while an agent that failed is checked again. A switch that was not saved is
/// said in it only while the agent in use cannot be told to run: else the model card says it.
#[test]
fn the_setup_card_stays_through_a_new_check_and_leaves_a_failed_switch_to_the_model_card() {
	let (mut cx, _, frame) = open_space_with_fixture(1440., AskFixture { models: sample_models(), health: AgentHealthSummary::default() });
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	let (window, foot) = headless::open(&mut cx, size(px(720.), px(480.)), |_, cx| cx.new(|_| SetupFoot { ask, health: AgentHealthSummary::default(), busy: false, error: None, runs: true }));
	let checked_again = AgentHealthSummary { checking: true, askable: true, ..unhealthy_setup() };
	let not_saved = || Some(SharedString::from("Couldn't save the agent."));
	for (health, error, runs, shown) in [
		(AgentHealthSummary::default(), None, true, false),
		(checked_again, None, false, true),
		(AgentHealthSummary::default(), not_saved(), true, false),
		(AgentHealthSummary::default(), not_saved(), false, true),
	] {
		let what = format!("title {:?}, error {error:?}, runs {runs}", health.title);
		cx.update(|cx| {
			foot.update(cx, |foot, cx| {
				(foot.health, foot.error, foot.runs) = (health, error, runs);
				cx.notify();
			});
		});
		settle(&mut cx, window);
		assert_eq!(cx.update_window(window, |_, window, _| window.try_find(reg("study:setup-foot")).is_some()).unwrap(), shown, "{what}");
	}
}

/// While the setup runs something, the keys that would wait for it are off, and one that only opens
/// a page still works.
#[test]
fn the_setup_cards_keys_are_off_while_the_setup_runs_something() {
	let (mut cx, _, frame) = open_space_with_fixture(1440., AskFixture { models: sample_models(), health: unhealthy_setup() });
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	let with = |change: fn(&mut AgentHealthSummary)| {
		let mut health = unhealthy_setup();
		change(&mut health);
		health
	};
	let node = SetupFix::Open { label: "Get Node.js", link: "https://example.com/node".into() };
	let mut install = with(|health| health.fix = Some(SetupFix::RunInstall));
	install.first = Some(node);
	let cases: [(AgentHealthSummary, &[&str], &[&str]); 6] = [
		(unhealthy_setup(), &["setup-fix", "setup-pick-claude", "setup-pick-codex"], &[]),
		(with(|health| health.fix = Some(SetupFix::Update)), &["setup-fix"], &[]),
		(with(|health| health.fix = Some(SetupFix::Recheck)), &["setup-fix"], &[]),
		(install, &["setup-fix"], &["setup-first"]),
		(with(|health| health.login_url = Some("https://example.com/sign-in".into())), &["setup-cancel"], &["setup-open-again"]),
		(
			with(|health| {
				health.login_url = Some("https://example.com/sign-in".into());
				health.login_takes_code = true;
			}),
			&["login-submit", "setup-cancel"],
			&["setup-open-again"],
		),
	];
	let (window, foot) = headless::open(&mut cx, size(px(720.), px(480.)), |_, cx| cx.new(|_| SetupFoot { ask, health: unhealthy_setup(), busy: false, error: None, runs: false }));
	for (health, waits, works) in cases {
		for busy in [true, false] {
			cx.update(|cx| {
				foot.update(cx, |foot, cx| {
					(foot.health, foot.busy) = (health.clone(), busy);
					cx.notify();
				});
			});
			settle(&mut cx, window);
			for key in waits {
				assert_eq!(locked(&mut cx, window, ctl("study", key)), busy, "{key} with busy {busy}");
			}
			for key in works {
				assert!(!locked(&mut cx, window, ctl("study", key)), "{key} is off with busy {busy}");
			}
			// "Sign in" beside a sign-in that runs would start nothing.
			let offers_fix = cx.update_window(window, |_, window, _| window.try_find(ctl("study", "setup-fix")).is_some()).unwrap();
			assert_eq!(offers_fix, health.login_url.is_none());
		}
	}
}

fn check_composer_interactions() {
	let (mut cx, window, frame) = open_space_with_fixture(1440., AskFixture { models: sample_models(), health: AgentHealthSummary::default() });
	check_effort_menu(&mut cx, window, &frame);

	// Typing in the space's composer and clicking Ask opens a plain chat on Place::SavedLesson.
	cx.update_window(window, |_, window, cx| {
		let ask = frame.read(cx).ask_page().clone();
		ask.update(cx, |page, cx| page.focus_writing(window, cx));
		window.input("Explain Bayes' rule simply", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("study", "ask"));
	assert!(matches!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(_)), "Ask button should navigate cleanly to Place::SavedLesson");

	// A pick from Ideas on a space starts a new chat and defers navigation cleanly to Place::SavedLesson.
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: lesson_fixture::SPACE.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	cx.update(|cx| {
		let ask = frame.read(cx).ask_page().clone();
		let on = gs_core::contracts::ideas::IdeaOn::Space("Probability".into());
		ask.update(cx, |page, cx| page.send_idea(gs_core::contracts::ideas::IdeaPick::QuizMe, on, "Quiz me on Probability".into(), cx));
	});
	settle(&mut cx, window);
	assert!(matches!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson(_)), "a pick from Ideas should navigate cleanly to Place::SavedLesson");

	// Sending a message in a plain chat with an ignorable quiz clears `waits` immediately;
	// in a running plan, sending a message keeps the waiting question card active as a side question.
	let mut plain = lesson_fixture::plain_chat_record("chat_plain_ignore", "Ignore waiting quiz", Some("spc_prob"), false);
	plain.pending = Some(lesson_fixture::choice_question());
	let (mut cx, window, frame) = open_plain_chat(1440., plain);
	assert!(cx.update(|cx| matches!(frame.read(cx).lesson().read(cx).waits, Waits::Asking(_))), "plain chat should show waiting quiz before send");
	cx.update_window(window, |_, window, cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |page, cx| page.writing.update(cx, |box_, cx| box_.focus(window, cx)));
		window.input("Skip that and explain conditional expectation instead", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	cx.update(|cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |page, cx| page.press(BoxAction::Send, cx));
	});
	settle(&mut cx, window);
	assert!(
		cx.update(|cx| matches!(frame.read(cx).lesson().read(cx).waits, Waits::Nothing(None))),
		"sending a message in a plain chat must clear an ignorable check card immediately"
	);

	let planned = lesson_fixture::arrival_record();
	let (mut cx, window, frame) = open_plain_chat(1440., planned);
	assert!(cx.update(|cx| matches!(frame.read(cx).lesson().read(cx).waits, Waits::Asking(_))));
	cx.update_window(window, |_, window, cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |page, cx| page.writing.update(cx, |box_, cx| box_.focus(window, cx)));
		window.input("What does the false positive rate mean?", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	cx.update(|cx| {
		let lesson = frame.read(cx).lesson().clone();
		lesson.update(cx, |page, cx| page.press(BoxAction::Send, cx));
	});
	settle(&mut cx, window);
	assert!(
		cx.update(|cx| matches!(frame.read(cx).lesson().read(cx).waits, Waits::Asking(_))),
		"sending a side question in a running plan must keep the waiting check card active"
	);
}

#[test]
fn plain_chat_service_round_trips_create_model_and_unified_sessions_read() {
	let dir = std::env::temp_dir().join(format!("gs-chat-svc-{}", gs_base::ids::uuid()));
	for folder in ["data", "home", "tmp"] {
		std::fs::create_dir_all(dir.join(folder)).unwrap();
	}
	let root = std::fs::canonicalize(&dir).unwrap();
	let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
	let lesson = app.stores.chats.create_chat("Bayes lesson", Some("study"), None, None, &[]).expect("create lesson");
	let lesson_id = lesson["id"].str_or_empty().to_owned();
	app.stores
		.chats
		.save_tree(&lesson_id, &gs_json::json!({ "nodes": [{ "id": "n1", "title": "Base rates" }], "edges": [] }))
		.expect("save lesson plan tree");
	app.stores.chats.set_agent_session(&lesson_id, &gs_json::json!({ "agent": "codex", "id": "t_codex" })).expect("set codex agent session");

	let space = app.stores.spaces.create_space(&gs_json::json!({ "name": "Probability" })).expect("create space")["id"].str_or_empty().to_owned();
	let created = create_chat(&app, "Help me review Bayes' rule", Some(&space)).expect("the chat was made").expect("create plain chat");
	let id = created["id"].str_or_empty().to_owned();
	assert!(!id.is_empty());

	set_chat_model(&app, &id, Some("claude-opus-4-5")).expect("set chat model");
	let list = all_sessions(&app);
	assert_eq!(list.len(), 2, "all_sessions should return both the plain chat and the planned lesson");
	let plain_row = list.iter().find(|s| s["id"].as_str() == Some(id.as_str())).expect("plain chat present");
	assert_eq!(ChatKind::of(plain_row), ChatKind::Chat);
	assert!(!plain_row["hasPlan"].truthy(), "plain chat should not report hasPlan");
	assert!(plain_row["agent"].is_null(), "unstarted plain chat should have no agent yet");
	assert_eq!(plain_row["model"].as_str(), Some("claude-opus-4-5"));

	let lesson_row = list.iter().find(|s| s["id"].as_str() == Some(lesson_id.as_str())).expect("lesson present");
	assert_eq!(ChatKind::of(lesson_row), ChatKind::Chat);
	assert!(lesson_row["hasPlan"].truthy(), "planned lesson should report hasPlan");
	assert_eq!(lesson_row["agent"].as_str(), Some("codex"), "Codex lesson should report codex");

	let loaded = read_lesson(&app, &id);
	assert_eq!(loaded.model.as_deref(), Some("claude-opus-4-5"));
	assert!(!loaded.record.expect("plain chat record").plan_running);
	assert!(read_lesson(&app, &lesson_id).record.expect("lesson record").plan_running);

	set_chat_model(&app, &id, None).expect("reset chat model to default");
	let reset = read_lesson(&app, &id);
	assert_eq!(reset.model, None);

	let _ = std::fs::remove_dir_all(&dir);
}

/// Plain chat on LessonPage shows active tool steps and running background helper jobs cleanly
/// across 1440, 1100, and 640 widths without repeating duplicate status lines or breaking layout
/// rules.
#[test]
fn plain_chat_shows_active_tools_and_background_helpers_at_all_widths() {
	let pdf_line = "Looking closely at page 29 of CSE29 Problem Sets Study Guide.pdf";
	for (width, class) in [(1440., Width::Wide), (1100., Width::Medium), (640., Width::Narrow)] {
		let record = lesson_fixture::plain_chat_record("chat_plain_hw", "PA5 bash commands", Some("spc_prob"), false);
		let (mut cx, window, frame) = open_plain_chat(width, record);
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |page, cx| {
				page.apply_work(
					LiveWork {
						live: true,
						cause: Some(TurnCause::Message),
						steps: vec![
							WorkStep { id: "s1".into(), text: "Running a command".into(), reads: false },
							WorkStep { id: "s2".into(), text: "Running helper “Read PA5 guide”".into(), reads: false },
							WorkStep { id: "s3".into(), text: pdf_line.into(), reads: false },
						],
						approvals: Vec::new(),
						jobs: vec![BackgroundJob { id: "job_plain_pdf".into(), kind: "pdf".into(), line: pdf_line.into() }],
						reading_file_id: None,
					},
					true,
					cx,
				);
				cx.notify();
			});
		});
		settle(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("lesson:bg-jobs")).is_some()).unwrap(), "background helper row missing at {width}");
		let breaches = check_frame_rules(&mut cx, window, class);
		assert!(breaches.is_empty(), "plain chat active tools + bg helper breaches at {width}:\n{}", breaches.join("\n"));
		if (width - 1440.).abs() < 1. {
			headless::save_picture(&mut cx, window, "plain-chat-bg-helper-dark-1440");
		}
		click_and_settle(&mut cx, window, ctl("lesson", "stop-job-job_plain_pdf"));
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("lesson:bg-jobs")).is_none()).unwrap(), "Stop did not clear background helper at {width}");
	}
}

/// The open space closed without the window, as by a change on disk: the window says so as its own
/// close does, once, with Undo; the words typed stay in the box, which no longer says why a send
/// failed there; and Undo brings the space back.
#[test]
fn a_space_closed_outside_the_window_says_so_keeps_the_words_and_undoes() {
	let (_scratch, app, mut cx, window, frame) = with_services();
	let space = app.stores.spaces.create_space(&gs_json::json!({ "name": "Calculus" })).unwrap()["id"].as_str().unwrap().to_owned();
	let other = app.stores.spaces.create_space(&gs_json::json!({ "name": "Biology" })).unwrap()["id"].as_str().unwrap().to_owned();
	settle_until_listed(&mut cx, window, &frame, &[&space, &other]);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: space.clone().into(), page: SpacePage::Progress }, cx)));
	settle(&mut cx, window);
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	let ready = AgentHealthSummary { askable: true, title: None, detail: None, fix: None, ..unhealthy_setup() };
	cx.update(|cx| ask.update(cx, |page, cx| page.set_fixture(AskFixture { models: sample_models(), health: ready }, cx)));
	let input = cx.update(|cx| ask.read(cx).writing().read(cx).input().clone());
	super::lesson_views::type_into(&mut cx, window, &input, "What is a limit?");
	settle(&mut cx, window);

	// Closed in the services just as the learner sends: the send is refused, then the window hears.
	app.stores.spaces.update_space(&space, &gs_json::json!({ "closed": true })).unwrap();
	cx.update(|cx| ask.update(cx, |page, cx| page.submit_box(cx)));
	let here = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).place()) == Place::Space { id: space.clone().into(), page: SpacePage::Progress };
	settle_until(&mut cx, window, |cx| !here(cx));
	settle(&mut cx, window);
	let notices = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).notice_words());
	assert_eq!(notices(&mut cx), vec![SharedString::from("Closed Calculus.")], "the window does not say the space was closed");
	// The window's own close of it, heard too, says it once.
	cx.update(|cx| frame.update(cx, |frame, cx| frame.finish_closed_space(space.clone().into(), "Calculus".into(), 0, cx)));
	assert_eq!(notices(&mut cx).len(), 1, "one close is said twice");
	let (text, line) = cx.update(|cx| (ask.read(cx).writing().read(cx).text(cx), ask.read(cx).failed_line()));
	assert_eq!(text.as_ref(), "What is a limit?", "the words typed were lost");
	assert_eq!(line, None, "the box still says why a send failed in the space it left");

	let undo = super::screens_tab_row::found(&mut cx, window).into_iter().find(|found| found.name.starts_with("ctl:notice:key-")).expect("the notice offers Undo");
	click_and_settle(&mut cx, window, ElementId::Name(undo.name.into()));
	settle_until(&mut cx, window, |cx| cx.update(|cx| frame.read(cx).feed().read(cx).data().spaces.ready().is_some_and(|spaces| spaces.iter().any(|open| open.id.as_ref() == space && !open.closed))));
	assert!(app.stores.spaces.get_space(&space).is_some_and(|record| record["closed"].as_bool() != Some(true)), "Undo did not reopen the space");
}

/// A send refused for a closed space, whose answer lands after the window moved to another space:
/// the new space's box says nothing of it and keeps the words.
#[test]
fn a_refusal_that_lands_after_the_window_moved_says_nothing_under_the_next_space() {
	let (_scratch, app, mut cx, window, frame) = with_services();
	let space = app.stores.spaces.create_space(&gs_json::json!({ "name": "Calculus" })).unwrap()["id"].as_str().unwrap().to_owned();
	let other = app.stores.spaces.create_space(&gs_json::json!({ "name": "Biology" })).unwrap()["id"].as_str().unwrap().to_owned();
	settle_until_listed(&mut cx, window, &frame, &[&space, &other]);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: space.clone().into(), page: SpacePage::Progress }, cx)));
	settle(&mut cx, window);
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	let ready = AgentHealthSummary { askable: true, title: None, detail: None, fix: None, ..unhealthy_setup() };
	cx.update(|cx| ask.update(cx, |page, cx| page.set_fixture(AskFixture { models: sample_models(), health: ready }, cx)));
	let input = cx.update(|cx| ask.read(cx).writing().read(cx).input().clone());
	super::lesson_views::type_into(&mut cx, window, &input, "What is a limit?");
	settle(&mut cx, window);
	app.stores.spaces.update_space(&space, &gs_json::json!({ "closed": true })).unwrap();
	// The send goes out, and the window moves before its answer comes back.
	cx.update(|cx| {
		ask.update(cx, |page, cx| page.submit_box(cx));
		frame.update(cx, |frame, cx| frame.go(Place::Space { id: other.clone().into(), page: SpacePage::Progress }, cx));
	});
	for _ in 0..6 {
		cx.background_executor.advance_clock(Duration::from_secs(1));
		settle(&mut cx, window);
	}
	let (text, line) = cx.update(|cx| (ask.read(cx).writing().read(cx).text(cx), ask.read(cx).failed_line()));
	assert_eq!(line, None, "the next space's box says why a send failed in the space it left");
	assert_eq!(text.as_ref(), "What is a limit?", "the words typed were lost");
}
