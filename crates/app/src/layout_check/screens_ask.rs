//! Layout, interaction, and live-service checks for the unified Study hub (`/study` and
//! `/study/:id`): New Session composer (`Study` + `Ask` keys, `Try asking`, `"All ideas"` fold),
//! unified Sessions sidebar (Lessons + Talk chats, space filter, row hover More menu with Rename,
//! Move, Delete), active Talk chat with `ask_deadline_date` Skip key, model/effort picker,
//! interactive `propose_plan` approval steering, unhealthy setup card, narrow `< Sessions` back
//! navigation, and real `gs_services` talk chat + unified sessions round-trip.

use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, ScrollDelta, point, px, size};
use gs_base::clock;
use gs_base::config::Paths;
use gs_core::contracts::chat::ChatKind;
use gs_core::session::turn_cause::TurnCause;
use gs_core::spaces::work_weight::WeightTier;
use gs_services::app::agent_models::Model;
use gs_services::talk::{create_talk_chat, set_chat_model};

use super::rules::{self, Found};
use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, tab_order, views};
use crate::derive::learner_files::LearnerFile;
use crate::derive::talk::{EarlierWord, SKIP_LINE, Speaker, TalkLine};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX};
use crate::pages::Place;
use crate::pages::ask::AskFixture;
use crate::records::ask::{AgentHealthSummary, AskChatLoad, AskDesk, OpenChatLoad, SessionSummary, SetupFix, read_all_sessions, read_talk_chat};
use crate::records::lesson::BackgroundJob;
use crate::records::lesson_approvals::{ApprovalItem, ApprovalKind, PlanApprovalItem};

fn sample_sessions(now: i64) -> Vec<SessionSummary> {
	vec![
		SessionSummary {
			id: "talk_midterm".into(),
			title: "Prepare me for the Probability midterm".into(),
			kind: ChatKind::Talk,
			updated_at: now - 4 * 60_000,
			agent: Some("claude".into()),
			model: Some("default".into()),
			space_id: Some("spc_prob".into()),
			running: false,
			asking: false,
		},
		SessionSummary {
			id: "chat_bayes".into(),
			title: "Bayes' rule with a medical test".into(),
			kind: ChatKind::Study,
			updated_at: now - 25 * 60_000,
			agent: Some("claude".into()),
			model: Some("default".into()),
			space_id: Some("spc_prob".into()),
			running: false,
			asking: false,
		},
		SessionSummary {
			id: "talk_hw".into(),
			title: "Update CSE 21 deadlines from the syllabus".into(),
			kind: ChatKind::Talk,
			updated_at: now - 55 * 60_000,
			agent: Some("claude".into()),
			model: Some("opus".into()),
			space_id: None,
			running: true,
			asking: true,
		},
		SessionSummary {
			id: "talk_notes".into(),
			title: "Summarize Eigenvalues lecture notes".into(),
			kind: ChatKind::Talk,
			updated_at: now - 2 * 86_400_000,
			agent: Some("codex".into()),
			model: None,
			space_id: None,
			running: false,
			asking: false,
		},
	]
}

fn sample_models() -> Vec<Model> {
	vec![
		// Claude Code's list as the runtime reads it: its own default row, named for the model it
		// runs, then its alias rows.
		Model { id: "default".into(), name: "Default (Opus 5.5)".into(), default: true, efforts: ["low", "medium", "high"].map(str::to_owned).to_vec(), default_effort: None },
		Model { id: "opus".into(), name: "Opus".into(), default: false, efforts: Vec::new(), default_effort: None },
		Model { id: "haiku".into(), name: "Haiku".into(), default: false, efforts: Vec::new(), default_effort: None },
	]
}

fn unhealthy_setup() -> AgentHealthSummary {
	AgentHealthSummary {
		agent: "claude".into(),
		checking: false,
		askable: false,
		title: Some("Sign in to Claude Code to ask.".into()),
		detail: Some("Your session expired. Sign in again to continue asking Quigley.".into()),
		fix: Some(SetupFix::SignIn),
		login_url: None,
		login_takes_code: false,
		login_failed: None,
		updating: false,
		update_line: None,
		update_failed: None,
	}
}

fn active_date_chat() -> AskChatLoad {
	AskChatLoad {
		title: "Prepare me for the Probability midterm".into(),
		space_id: Some("spc_prob".into()),
		model: Some("default".into()),
		effort: None,
		lines: vec![
			TalkLine {
				key: "u1".into(),
				who: Speaker::You,
				text: "Help me get ready for my Probability midterm on conditional expectation and Bayes' rule.".into(),
				files: vec![LearnerFile::Pdf { name: "midterm-review.pdf".into(), path: "/godspeed/files/midterm-review.pdf".into() }],
			},
			TalkLine {
				key: "a1".into(),
				who: Speaker::Teacher,
				text: "I can start a focused study lesson on **conditional expectation** and **Bayes' rule** ($P(A \\mid B) = \\frac{P(B \\mid A)P(A)}{P(B)}$).\n\nWhen is your midterm? Give me a date so I can add it to your schedule, or skip straight into the lesson.".into(),
				files: Vec::new(),
			},
		],
		asks_date: true,
		running: false,
		failure: None,
		desk: AskDesk::default(),
	}
}

fn active_plan_chat() -> AskChatLoad {
	AskChatLoad {
		title: "Update CSE 21 deadlines from the syllabus".into(),
		space_id: None,
		model: Some("opus".into()),
		effort: None,
		lines: vec![TalkLine {
			key: "u1".into(),
			who: Speaker::You,
			text: "Check my syllabus and add the upcoming homework deadlines to Probability.".into(),
			files: Vec::new(),
		}],
		asks_date: false,
		running: true,
		failure: None,
		desk: AskDesk {
			live: true,
			cause: Some(TurnCause::Talk),
			steps: vec!["Read Syllabus.pdf".into(), "Checked existing deadlines in Probability".into()],
			jobs: Vec::new(),
			approvals: vec![ApprovalItem {
				id: "plan_1".into(),
				text: "Update Probability deadlines".into(),
				kind: ApprovalKind::Plan {
					title: "Update Probability deadlines".into(),
					summary: Some("Add two homework deadlines and link the syllabus reading for Week 6.".into()),
					weight_tier: WeightTier::Medium,
					weight_label: Some("2 files, ~8k tokens".into()),
					items: vec![
						PlanApprovalItem { id: "hw7".into(), label: "Add Homework 7".into(), detail: Some("Due Friday at 11:59 PM".into()) },
						PlanApprovalItem { id: "syl".into(), label: "Link Week 6 Syllabus notes".into(), detail: Some("Covers Bayes' rule and total probability".into()) },
					],
				},
			}],
		},
	}
}

fn open_study(width: f32, place: Place, fixture: AskFixture) -> (HeadlessAppContext, AnyWindowHandle, gpui_kit::Entity<Frame>) {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now), place);
	cx.update(|cx| {
		let ask = frame.read(cx).ask_page().clone();
		ask.update(cx, |page, cx| page.set_fixture(fixture, cx));
	});
	settle(&mut cx, window);
	settle(&mut cx, window);
	(cx, window, frame)
}

fn check_state_across_widths(label: &str, place: Place, make_fixture: impl Fn(i64) -> AskFixture, animating: bool) {
	let now = clock::now_ms();
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_study(width, place.clone(), make_fixture(now));
		let mut breaches = check_frame_rules(&mut cx, window, class, false);
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		if !animating {
			cx.background_executor.advance_clock(Duration::from_secs(4));
			cx.run_until_parked();
			settle(&mut cx, window);
			let asked = frames_asked_at_rest(&mut cx, window);
			if asked > 0 {
				breaches.push(format!("motion at rest: asked for {asked} frames after settling"));
			}
		}
		assert!(breaches.is_empty(), "{label} in {width}x{HEIGHT}:\n{}", breaches.join("\n"));
	}
}

/// A chat after a failed turn: the error well with "Try again" over the writing row.
#[test]
fn a_failed_turn_shows_in_the_error_well_at_all_four_widths() {
	check_state_across_widths(
		"study-error",
		Place::Study(Some("talk_midterm".into())),
		|now| AskFixture {
			chats: sample_sessions(now),
			active_id: Some("talk_midterm".into()),
			active: Some(AskChatLoad { failure: Some("model error".into()), ..active_date_chat() }),
			models: sample_models(),
			health: AgentHealthSummary::default(),
			earlier: Vec::new(),
		},
		false,
	);
}

/// Study's model key shows the model list above an inset Effort slider, updates effort live
/// without closing the popover, and hides Effort when the active model takes none.
fn check_effort_menu(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	click_and_settle(cx, window, ctl("study", "model"));
	let item = |cx: &mut gpui_kit::HeadlessAppContext, id: &str| cx.update_window(window, |_, window, _| window.try_find(ctl("menu", id)).is_some()).unwrap();
	let open = |cx: &mut gpui_kit::HeadlessAppContext| cx.update_window(window, |_, window, _| window.try_find(reg("menu:study-model")).is_some()).unwrap();
	assert!(item(cx, "study-effort-0") && item(cx, "study-effort-3") && !item(cx, "study-effort-4"), "Default, Low, Medium, High");
	assert!(item(cx, "study-model-2") && !item(cx, "study-model-3"), "Claude Code's own default row is the one Default row");
	let heading = |cx: &mut gpui_kit::HeadlessAppContext| cx.update_window(window, |_, window, _| window.try_find(gpui_kit::ElementId::Name("txt:menu:study-effort-heading".into())).map(|found| found.bounds().top())).unwrap();
	let effort_top = cx.update_window(window, |_, window, _| window.find(ctl("menu", "study-effort-0")).bounds().top()).unwrap();
	let model_top = cx.update_window(window, |_, window, _| window.find(ctl("menu", "study-model-2")).bounds().top()).unwrap();
	assert!(heading(cx).is_some_and(|top| top > model_top && top < effort_top), "the Effort label sits between the models and the slider");
	headless::picture(cx, window, "study-model-menu-1500");
	click_and_settle(cx, window, ctl("menu", "study-effort-3"));
	assert!(open(cx), "picking effort on the slider keeps the popover open");
	assert_eq!(cx.update(|cx| frame.read(cx).ask_page().read(cx).effort_pick()), Some("high".into()), "the chat's own effort");
	assert_eq!(
		cx.update(|cx| frame.read(cx).feed().read(cx).data().models.default_effort.clone()),
		Some("high".into()),
		"picking effort on a chat also updates the sticky default"
	);
	// Switch to Opus, which takes no effort: closes popover, and reopening lists no Effort section.
	click_and_settle(cx, window, ctl("menu", "study-model-1"));
	assert!(!open(cx), "picking a model closes the popover");
	assert_eq!(
		cx.update(|cx| frame.read(cx).feed().read(cx).data().models.default_model.clone()),
		Some("opus".into()),
		"picking a model on a chat also updates the sticky default"
	);
	click_and_settle(cx, window, ctl("study", "model"));
	assert!(!item(cx, "study-effort-0") && heading(cx).is_none(), "a model that takes no effort lists none, nor its slider");
	click_and_settle(cx, window, ctl("study", "model"));
}

#[test]
fn study_model_popover_renders_compact_with_effort_slider_on_dark_and_paper_themes() {
	use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX};
	let now = clock::now_ms();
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
	for (tag, paper) in [("study-model-popover-dark-1440", false), ("study-model-popover-paper-1440", true)] {
		let fixture = AskFixture {
			chats: sample_sessions(now),
			active_id: Some("talk_midterm".into()),
			active: Some(AskChatLoad { effort: Some("high".into()), ..active_date_chat() }),
			models: five_claude_models(),
			health: AgentHealthSummary::default(),
			earlier: Vec::new(),
		};
		let (mut cx, window, frame) = open_study(1440., Place::Study(Some("talk_midterm".into())), fixture);
		if paper {
			cx.update(|cx| crate::look::apply_appearance(&AppearanceSpec { background: Some(PAPER_HEX.into()), ..Default::default() }, cx));
			settle(&mut cx, window);
		}
		click_and_settle(&mut cx, window, ctl("study", "model"));
		let (found, viewport, pop_bounds) = cx
			.update_window(window, |_, window, _| {
				let elements = window.elements();
				let pop = window.find(reg("menu:study-model")).bounds();
				(Found::all(&elements), window.viewport_size(), pop)
			})
			.unwrap();
		let pop_h = f32::from(pop_bounds.size.height);
		assert!((250. ..=325.).contains(&pop_h), "{tag}: expected compact height 250..=325 px, got {pop_h:.1}");
		assert!(f32::from(pop_bounds.top()) > 120., "{tag}: popover top {:.1} should sit well below the top bar", f32::from(pop_bounds.top()));
		let part = rules::within(found, "reg:menu:study-model");
		assert!(!part.is_empty(), "{tag}: popover region not drawn");
		let breaches = [rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::no_text_cut_off(&part)].concat();
		assert!(breaches.is_empty(), "{tag} breaches:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "{tag}: asked for frames at rest");
		headless::picture(&mut cx, window, tag);

		// Click Extra high on the slider -> updates live without closing.
		click_and_settle(&mut cx, window, ctl("menu", "study-effort-4"));
		assert_eq!(cx.update(|cx| frame.read(cx).ask_page().read(cx).effort_pick()), Some("xhigh".into()));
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

	let now = clock::now_ms();
	let all_efforts: Vec<String> = ["low", "medium", "high", "xhigh", "max"].map(str::to_owned).to_vec();
	let std_efforts: Vec<String> = ["low", "medium", "high"].map(str::to_owned).to_vec();
	let models = vec![
		Model { id: "default".into(), name: "Default (Opus 5.5)".into(), default: true, efforts: all_efforts.clone(), default_effort: None },
		Model { id: "opus".into(), name: "Opus 5.5".into(), default: false, efforts: all_efforts, default_effort: None },
		Model { id: "fable".into(), name: "Fable 5.2".into(), default: false, efforts: std_efforts.clone(), default_effort: None },
		Model { id: "sonnet".into(), name: "Sonnet 5.5".into(), default: false, efforts: std_efforts, default_effort: None },
		Model { id: "haiku".into(), name: "Haiku 5.5".into(), default: false, efforts: Vec::new(), default_effort: None },
	];
	let fixture = AskFixture {
		chats: sample_sessions(now),
		active_id: Some("talk_midterm".into()),
		active: Some(AskChatLoad { effort: None, ..active_date_chat() }),
		models,
		health: AgentHealthSummary::default(),
		earlier: Vec::new(),
	};
	let (mut cx, window, _frame) = open_study(1440., Place::Study(Some("talk_midterm".into())), fixture);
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
		let cx_pt = f32::from(track.left()) + 2. + (w - 4.) * (idx as f32 / 5.);
		let px_x = (cx_pt * pic_hover.scale).round() as u32;
		let px_y = (f32::from(track.center().y) * pic_hover.scale).round() as u32;
		pic_hover.image.get_pixel(px_x, px_y).0[0]
	};
	assert!(tick_luma(4) > tick_luma(3) + 20, "hovered stop tick should brighten over unhovered empty tick ({} vs {})", tick_luma(4), tick_luma(3));

	// 5. Boundary click near the inner edge of stop 0 on a 4-stop slider never double-jumps.
	let fixture4 = AskFixture {
		chats: sample_sessions(now),
		active_id: Some("talk_midterm".into()),
		active: Some(AskChatLoad { effort: None, ..active_date_chat() }),
		models: sample_models(),
		health: AgentHealthSummary::default(),
		earlier: Vec::new(),
	};
	let (mut cx4, window4, frame4) = open_study(1440., Place::Study(Some("talk_midterm".into())), fixture4);
	click_and_settle(&mut cx4, window4, ctl("study", "model"));
	let track4 = cx4.update_window(window4, |_, window, _| window.find(reg("study:effort-slider")).bounds()).unwrap();
	let boundary_pt = point(track4.left() + px(48.), track4.center().y);
	cx4.update_window(window4, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: boundary_pt, click_count: 1, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: boundary_pt, click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();
	settle(&mut cx4, window4);
	assert_eq!(cx4.update(|cx| frame4.read(cx).ask_page().read(cx).effort_pick()), Some("low".into()), "boundary click at x=+48 must stay on Low without snapping back to Default");
}

#[test]
pub(super) fn ask_screens_and_interactions_pass_at_all_four_widths() {
	// 1. Healthy New Session across all four widths.
	check_state_across_widths(
		"study-new",
		Place::Study(None),
		|now| AskFixture { chats: sample_sessions(now), active_id: None, active: None, models: sample_models(), health: AgentHealthSummary::default(), earlier: Vec::new() },
		false,
	);

	// 2. Active quick chat with earlier words, TeacherText, and ask_deadline_date Skip key across all four widths.
	check_state_across_widths(
		"study-active-date",
		Place::Study(Some("talk_midterm".into())),
		|now| AskFixture {
			chats: sample_sessions(now),
			active_id: Some("talk_midterm".into()),
			active: Some(active_date_chat()),
			models: sample_models(),
			health: AgentHealthSummary::default(),
			earlier: vec![EarlierWord { who: Speaker::You, text: "Can we plan my review for next week?".into() }],
		},
		false,
	);

	// 3. Active quick chat with interactive Plan Card approval + unhealthy SetupFoot across all four widths.
	check_state_across_widths(
		"study-plan-setup",
		Place::Study(Some("talk_hw".into())),
		|now| AskFixture {
			chats: sample_sessions(now),
			active_id: Some("talk_hw".into()),
			active: Some(active_plan_chat()),
			models: sample_models(),
			health: unhealthy_setup(),
			earlier: Vec::new(),
		},
		true,
	);

	// 4. Interactive checks: space filter, row More menu (Move/Delete dialogs), All ideas, Skip, Plan steering, narrow back.
	let now = clock::now_ms();
	check_study_sidebar_interactions(now);
	check_study_chat_interactions(now);
}

fn check_study_sidebar_interactions(now: i64) {
	let (mut cx, window, _frame) = open_study(
		1440.,
		Place::Study(None),
		AskFixture { chats: sample_sessions(now), active_id: None, active: None, models: sample_models(), health: AgentHealthSummary::default(), earlier: Vec::new() },
	);
	// Space filter filters the Sessions sidebar cleanly to Probability, No space, and back to All spaces,
	// passing every layout rule (no overflow into the chat sheet) when a long space name is selected.
	click_and_settle(&mut cx, window, ctl("study", "filter"));
	click_and_settle(&mut cx, window, ctl("menu", "filter-spc_prob"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("study", "session-0")).is_some() && window.try_find(ctl("study", "session-2")).is_none()).unwrap(), "space filter did not narrow sessions to Probability");
	let filter_breaches = check_frame_rules(&mut cx, window, Width::Wide, false);
	assert!(filter_breaches.is_empty(), "filtered Sessions breaches at 1440:\n{}", filter_breaches.join("\n"));
	click_and_settle(&mut cx, window, ctl("study", "filter"));
	click_and_settle(&mut cx, window, ctl("menu", "filter-none"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("study", "session-0")).is_some() && window.try_find(ctl("study", "session-2")).is_none()).unwrap(), "No space filter did not show only unspaced sessions");
	// scope_to_space(..., false) (as on Cmd+N) resets a previous sidebar filter back to All.
	cx.update(|cx| {
		let ask = _frame.read(cx).ask_page().clone();
		ask.update(cx, |page, cx| page.scope_to_space(Some("spc_prob".into()), false, cx));
	});
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| _frame.read(cx).ask_page().read(cx).filter().clone()), crate::pages::ask_actions::SessionFilter::All);

	// Hovering a session row reveals More -> Move dialog & Delete dialog pass overlay layout rules.
	cx.update_window(window, |_, window, cx| {
		window.hover(ctl("study", "session-0"), cx);
		window.render_frame(cx);
	})
	.unwrap();
	click_and_settle(&mut cx, window, ctl("study", "more-talk_midterm"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("menu", "session-move")).is_some()).unwrap(), "session More menu missing Move");
	click_and_settle(&mut cx, window, ctl("menu", "session-move"));
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let part = rules::within(found, "reg:dialog:move-lesson");
	assert!(!part.is_empty(), "Move session dialog not drawn");
	assert!([rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::no_text_cut_off(&part)].concat().is_empty());
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);

	// All ideas expands cleanly.
	click_and_settle(&mut cx, window, ctl("study", "all-ideas"));
	let breaches = check_frame_rules(&mut cx, window, crate::look::compose::Width::Wide, false);
	assert!(breaches.is_empty(), "study-new all-ideas breaches:\n{}", breaches.join("\n"));
	headless::picture(&mut cx, window, "study-new-all-ideas-1440");
}

fn check_study_chat_interactions(now: i64) {
	// Active quick chat: Skip key, Model/Effort menu, and top-bar More menu.
	let (mut cx, window, frame) = open_study(
		1440.,
		Place::Study(Some("talk_midterm".into())),
		AskFixture {
			chats: sample_sessions(now),
			active_id: Some("talk_midterm".into()),
			active: Some(active_date_chat()),
			models: sample_models(),
			health: AgentHealthSummary::default(),
			earlier: vec![EarlierWord { who: Speaker::You, text: "Can we plan my review for next week?".into() }],
		},
	);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("study", "skip-date")).is_some()).unwrap(), "Skip key should render for ask_deadline_date");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("head", "more")).is_some()).unwrap(), "active Talk chat should show More in top bar");
	headless::picture(&mut cx, window, "study-active-talk-1440");

	check_effort_menu(&mut cx, window, &frame);
	click_and_settle(&mut cx, window, ctl("study", "skip-date"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("study", "skip-date")).is_none()).unwrap(), "Skip key hides after sending");
	let sent_skip = cx.update(|cx| {
		let ask = frame.read(cx).ask_page().read(cx);
		ask.thread_items().iter().any(|item| matches!(item, crate::pages::ask::AskThreadItem::You { text, .. } if text.as_ref() == SKIP_LINE))
	});
	assert!(sent_skip, "Skip key did not send SKIP_LINE");

	// Plan Card approval + SetupFoot unhealthy notice (Stop sits beside Send while running).
	let (mut cx, window, frame) = open_study(
		1440.,
		Place::Study(Some("talk_hw".into())),
		AskFixture {
			chats: sample_sessions(now),
			active_id: Some("talk_hw".into()),
			active: Some(active_plan_chat()),
			models: sample_models(),
			health: unhealthy_setup(),
			earlier: Vec::new(),
		},
	);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("study", "stop")).is_some() && window.try_find(ctl("study", "send")).is_some()).unwrap(), "Stop should appear beside Send while running");

	// Toggle one plan item off -> checked count drops from 2 to 1, then open inline steering.
	click_and_settle(&mut cx, window, ctl("study", "plan-item-hw7"));
	let checked = cx.update(|cx| frame.read(cx).ask_page().read(cx).plan_checked_count("plan_1"));
	assert_eq!(checked, 1, "unchecking a plan item did not update selection");
	click_and_settle(&mut cx, window, ctl("study", "instead"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("study", "instead-input")).is_some()).unwrap(), "steering box did not open");

	// Active quick chat at 1100 medium width with filtered Sessions sidebar (long space name must not overflow card).
	let (mut cx, window, _) = open_study(
		1100.,
		Place::Study(Some("talk_midterm".into())),
		AskFixture { chats: sample_sessions(now), active_id: Some("talk_midterm".into()), active: Some(active_date_chat()), models: sample_models(), health: AgentHealthSummary::default(), earlier: Vec::new() },
	);
	click_and_settle(&mut cx, window, ctl("study", "filter"));
	click_and_settle(&mut cx, window, ctl("menu", "filter-spc_prob"));
	let breaches_1100 = check_frame_rules(&mut cx, window, Width::Medium, false);
	assert!(breaches_1100.is_empty(), "filtered Sessions breaches at 1100:\n{}", breaches_1100.join("\n"));
	headless::picture(&mut cx, window, "study-active-talk-1100");

	// Narrow `< Sessions` back navigation returns from `/study/talk_midterm` to `/study`.
	let (mut cx, window, frame) = open_study(
		640.,
		Place::Study(Some("talk_midterm".into())),
		AskFixture { chats: sample_sessions(now), active_id: Some("talk_midterm".into()), active: Some(active_date_chat()), models: sample_models(), health: AgentHealthSummary::default(), earlier: Vec::new() },
	);
	headless::picture(&mut cx, window, "study-active-talk-640");
	click_and_settle(&mut cx, window, ctl("study", "back-sessions"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Study(None));

	// Sending a quick chat via `send_line` defers navigation cleanly (no re-entrant Entity<AskPage> borrow panic).
	cx.update(|cx| {
		let ask = frame.read(cx).ask_page().clone();
		ask.update(cx, |page, cx| page.send_line("What should I study?".into(), cx));
	});
	settle(&mut cx, window);
	assert!(matches!(cx.update(|cx| frame.read(cx).place()), Place::Study(Some(_))), "new Ask send should navigate cleanly via deferred frame.go");
}

#[test]
fn talk_chat_service_round_trips_create_model_and_unified_sessions_read() {
	let dir = std::env::temp_dir().join(format!("gs-study-svc-{}", gs_base::ids::uuid()));
	for folder in ["data", "home", "tmp"] {
		std::fs::create_dir_all(dir.join(folder)).unwrap();
	}
	let root = std::fs::canonicalize(&dir).unwrap();
	let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
	let lesson = app.stores.chats.create_chat("Bayes lesson", Some("study"), None, None, &[]).expect("create lesson");
	let lesson_id = lesson["id"].str_or_empty().to_owned();
	app.stores.chats.set_agent_session(&lesson_id, &gs_json::json!({ "agent": "codex", "id": "t_codex" })).expect("set codex agent session");
	let created = create_talk_chat(&app, "Help me review Bayes' rule", None).expect("create talk chat");
	let id = created["id"].str_or_empty().to_owned();
	assert!(!id.is_empty());

	set_chat_model(&app, &id, Some("claude-opus-4-5")).expect("set chat model");
	let list = read_all_sessions(&app);
	assert_eq!(list.len(), 2, "read_all_sessions should return both the Talk chat and the Lesson");
	let talk_row = list.iter().find(|s| s.id.as_ref() == id).expect("talk chat present");
	assert_eq!(talk_row.kind, ChatKind::Talk);
	assert_eq!(talk_row.agent, None, "unstarted talk chat should have no agent yet");
	assert_eq!(talk_row.model.as_deref(), Some("claude-opus-4-5"));
	assert!(talk_row.updated_at > 0, "updatedAt ISO string should parse to epoch ms");
	let lesson_row = list.iter().find(|s| s.id.as_ref() == lesson_id).expect("lesson present");
	assert_eq!(lesson_row.kind, ChatKind::Study);
	assert_eq!(lesson_row.agent.as_deref(), Some("codex"), "Codex lesson should report codex, not default to claude");

	let OpenChatLoad::Talk(loaded) = read_talk_chat(&app, &id).expect("read talk chat") else { panic!("expected Talk load") };
	assert_eq!(loaded.model.as_deref(), Some("claude-opus-4-5"));
	assert!(matches!(read_talk_chat(&app, &lesson_id).expect("read lesson id"), OpenChatLoad::IsLesson));

	set_chat_model(&app, &id, None).expect("reset chat model to default");
	let OpenChatLoad::Talk(reset) = read_talk_chat(&app, &id).expect("read reset talk chat") else { panic!("expected Talk load") };
	assert_eq!(reset.model, None);

	let _ = std::fs::remove_dir_all(&dir);
}

/// In a window too short for a new session's ideas, they scroll under the title and composer,
/// which stay where they are.
#[test]
fn a_short_new_chat_scrolls_its_ideas_under_the_writing_row() {
	let now = clock::now_ms();
	let fixture = AskFixture { chats: sample_sessions(now), active_id: None, active: None, models: sample_models(), health: AgentHealthSummary::default(), earlier: Vec::new() };
	let (mut cx, window, frame) = open_in(size(px(1100.), px(520.)), move |_| views::with_data(now), Place::Study(None));
	cx.update(|cx| frame.read(cx).ask_page().clone().update(cx, |page, cx| page.set_fixture(fixture, cx)));
	settle(&mut cx, window);
	settle(&mut cx, window);
	let ideas = crate::look::quiet::ideas_scroll();
	let tops = |cx: &mut HeadlessAppContext| {
		cx.update_window(window, |_, window, _| {
			let top = |id| f32::from(window.find(id).bounds().top());
			(top(ElementId::Name("txt:study:new-chat-title".into())), window.find(ctl("study", "start")).bounds(), top(reg("study:try-asking")))
		})
		.unwrap()
	};
	let (title, start, list) = tops(&mut cx);
	cx.update_window(window, |_, window, cx| {
		window.scroll(ideas, ScrollDelta::Pixels(point(px(0.), px(-200.))), cx);
		window.render_frame(cx);
		window.render_frame(cx);
	})
	.unwrap();
	let (title_now, start_now, list_now) = tops(&mut cx);
	assert!(list_now < list - 50., "the ideas scrolled: {list_now} from {list}");
	assert!(title_now == title && start_now == start, "the title and Study key stayed: {title_now} from {title}, {start_now:?} from {start:?}");
	assert!(title >= 96. && f32::from(start.bottom()) <= 520., "and both are in the window: {title}, {start:?}");

	// In the smallest window, with the setup lines over the writing row, everything is still reached.
	let fixture = AskFixture { chats: sample_sessions(now), active_id: None, active: None, models: sample_models(), health: unhealthy_setup(), earlier: Vec::new() };
	let (mut cx, window, frame) = open_in(size(px(640.), px(480.)), move |_| views::with_data(now), Place::Study(None));
	cx.update(|cx| frame.read(cx).ask_page().clone().update(cx, |page, cx| page.set_fixture(fixture, cx)));
	settle(&mut cx, window);
	settle(&mut cx, window);
	let mut breaches = check_frame_rules(&mut cx, window, Width::Narrow, false);
	breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
	assert!(breaches.is_empty(), "a new Study session with setup lines in 640x480:\n{}", breaches.join("\n"));
}

/// Study quick chat shows active tool steps and running background helper jobs cleanly across
/// 1440, 1100, and 640 widths (and both Graphite dark and Paper light themes) without repeating
/// duplicate status lines or breaking layout rules.
#[test]
fn study_chat_shows_active_tools_and_background_helpers_at_all_widths() {
	let now = clock::now_ms();
	let pdf_line = "Looking closely at page 29 of CSE29 Problem Sets Study Guide.pdf";
	for (width, class) in [(1440., Width::Wide), (1100., Width::Medium), (640., Width::Narrow)] {
		let fixture = AskFixture {
			chats: sample_sessions(now),
			active_id: Some("talk_hw".into()),
			active: Some(AskChatLoad {
				title: "PA5 bash commands".into(),
				space_id: Some("spc_prob".into()),
				model: Some("opus".into()),
				effort: None,
				lines: vec![TalkLine {
					key: "u1".into(),
					who: Speaker::You,
					text: "For PA5, can you check the study guide and give me the bash test commands?".into(),
					files: Vec::new(),
				}],
				asks_date: false,
				running: true,
				failure: None,
				desk: AskDesk {
					live: true,
					cause: Some(TurnCause::Talk),
					steps: vec!["Running a command".into(), "Running helper “Read PA5 guide”".into(), pdf_line.into()],
					approvals: Vec::new(),
					jobs: vec![BackgroundJob { id: "job_study_pdf".into(), line: pdf_line.into() }],
				},
			}),
			models: sample_models(),
			health: AgentHealthSummary::default(),
			earlier: Vec::new(),
		};
		let (mut cx, window, _frame) = open_study(width, Place::Study(Some("talk_hw".into())), fixture);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("study:bg-jobs")).is_some()).unwrap(), "Study background helper row missing at {width}");
		// Duplicate step matching job.line must be filtered out ("Say it once").
		assert!(cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("txt:study:desk-step-1".into())).is_some()).unwrap(), "helper step missing at {width}");
		assert!(cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("txt:study:desk-step-2".into())).is_none()).unwrap(), "duplicate job status must not repeat in Study steps at {width}");
		let breaches = check_frame_rules(&mut cx, window, class, false);
		assert!(breaches.is_empty(), "Study active tools + bg helper breaches at {width}:\n{}", breaches.join("\n"));
		if (width - 1440.).abs() < 1. {
			headless::picture(&mut cx, window, "study-bg-helper-dark-1440");
			cx.update(|cx| crate::look::apply_appearance(&AppearanceSpec { background: Some(PAPER_HEX.into()), ..Default::default() }, cx));
			settle(&mut cx, window);
			let paper_breaches = check_frame_rules(&mut cx, window, class, false);
			assert!(paper_breaches.is_empty(), "Study active tools + bg helper Paper breaches at 1440:\n{}", paper_breaches.join("\n"));
			headless::picture(&mut cx, window, "study-bg-helper-paper-1440");
			cx.update(|cx| crate::look::apply_appearance(&AppearanceSpec::default(), cx));
			settle(&mut cx, window);
		}
		click_and_settle(&mut cx, window, ctl("study", "stop-job-job_study_pdf"));
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("study:bg-jobs")).is_none()).unwrap(), "Stop did not clear Study background helper at {width}");
	}
}
