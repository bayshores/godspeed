//! Layout, interaction, and live-service checks for the Ask page (`/ask` and `/ask/:id`):
//! NewChat with `Try asking` and `"All ideas"` fold, active Ask chat with `ask_deadline_date`
//! Skip key and model key and `Ideas` popups, interactive `propose_plan` approval steering,
//! unhealthy setup card dimming, narrow `< Chats` navigation, and real `gs_services` talk chat
//! round-trip.

use std::path::Path;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, ScrollDelta, point, px, size};
use gs_base::clock;
use gs_base::config::Paths;
use gs_core::session::turn_cause::TurnCause;
use gs_core::spaces::work_weight::WeightTier;
use gs_services::app::agent_models::Model;
use gs_services::talk::{create_talk_chat, set_chat_model};

use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, tab_order, views};
use crate::derive::learner_files::LearnerFile;
use crate::derive::talk::{EarlierWord, SKIP_LINE, Speaker, TalkLine};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::pages::Place;
use crate::pages::ask::AskFixture;
use crate::records::ask::{AgentHealthSummary, AskChatLoad, AskDesk, SetupFix, TalkChatSummary, read_talk_chat, read_talk_chats};
use crate::records::lesson_approvals::{ApprovalItem, ApprovalKind, PlanApprovalItem};

const SCREENSHOT_DIR: &str = "/Users/seane/.gemini/antigravity-cli/brain/c2b43244-e91e-4077-a4c0-8b11c0536169";

fn sample_chats(now: i64) -> Vec<TalkChatSummary> {
	vec![
		TalkChatSummary {
			id: "talk_midterm".into(),
			title: "Prepare me for the Probability midterm".into(),
			updated_at: now - 4 * 60_000,
			agent: "claude".into(),
			model: Some("default".into()),
			space_id: Some("spc_prob".into()),
			running: false,
			asking: false,
		},
		TalkChatSummary {
			id: "talk_hw".into(),
			title: "Update CSE 21 deadlines from the syllabus".into(),
			updated_at: now - 55 * 60_000,
			agent: "claude".into(),
			model: Some("opus".into()),
			space_id: None,
			running: true,
			asking: true,
		},
		TalkChatSummary {
			id: "talk_notes".into(),
			title: "Summarize Eigenvalues lecture notes".into(),
			updated_at: now - 2 * 86_400_000,
			agent: "codex".into(),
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

fn save_png(cx: &mut HeadlessAppContext, window: AnyWindowHandle, file_name: &str) {
	let target = Path::new(SCREENSHOT_DIR).join(file_name);
	if let Some(parent) = target.parent()
		&& parent.is_dir()
	{
		let shot = headless::picture(cx, window, file_name.trim_end_matches(".png"));
		let _ = shot.image.save(&target);
	}
}

fn open_ask(width: f32, place: Place, fixture: AskFixture) -> (HeadlessAppContext, AnyWindowHandle, gpui_kit::Entity<Frame>) {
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
		let (mut cx, window, frame) = open_ask(width, place.clone(), make_fixture(now));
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
		save_png(&mut cx, window, &format!("{label}-{width}.png"));
	}
}

/// A chat after a failed turn: the error well with "Try again" over the writing row.
#[test]
fn a_failed_turn_shows_in_the_error_well_at_all_four_widths() {
	check_state_across_widths(
		"ask-error",
		Place::Ask(Some("talk_midterm".into())),
		|now| AskFixture {
			chats: sample_chats(now),
			active_id: Some("talk_midterm".into()),
			active: Some(AskChatLoad { failure: Some("model error".into()), ..active_date_chat() }),
			models: sample_models(),
			health: AgentHealthSummary::default(),
			earlier: Vec::new(),
		},
		false,
	);
}

/// Ask's model key lists the model's effort levels under an Effort heading, a pick holds for the
/// chat, and a model that takes no effort lists neither.
fn check_effort_menu(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	// Open ModelKey upward: one Default row, then the models, then the default's effort levels,
	// Default first; pick High for this chat.
	click_and_settle(cx, window, ctl("ask", "model"));
	let item = |cx: &mut gpui_kit::HeadlessAppContext, id: &str| cx.update_window(window, |_, window, _| window.try_find(ctl("menu", id)).is_some()).unwrap();
	assert!(item(cx, "ask-effort-0") && item(cx, "ask-effort-3") && !item(cx, "ask-effort-4"), "Default, Low, Medium, High");
	assert!(item(cx, "ask-model-2") && !item(cx, "ask-model-3"), "Claude Code's own default row is the one Default row");
	let heading = |cx: &mut gpui_kit::HeadlessAppContext| cx.update_window(window, |_, window, _| window.try_find(gpui_kit::ElementId::Name("txt:menu:ask-model-heading".into())).map(|found| found.bounds().top())).unwrap();
	let effort_top = cx.update_window(window, |_, window, _| window.find(ctl("menu", "ask-effort-0")).bounds().top()).unwrap();
	let model_top = cx.update_window(window, |_, window, _| window.find(ctl("menu", "ask-model-2")).bounds().top()).unwrap();
	assert!(heading(cx).is_some_and(|top| top > model_top && top < effort_top), "the Effort heading sits between the models and the levels");
	headless::picture(cx, window, "ask-model-menu-1500");
	save_png(cx, window, "ask-model-menu-1500.png");
	click_and_settle(cx, window, ctl("menu", "ask-effort-3"));
	assert_eq!(cx.update(|cx| frame.read(cx).ask_page().read(cx).effort_pick()), Some("high".into()), "the chat's own effort");
	assert_eq!(
		cx.update(|cx| frame.read(cx).feed().read(cx).data().models.default_effort.clone()),
		Some("high".into()),
		"picking effort on a chat also updates the sticky default"
	);
	// Switch to Opus, which takes no effort: its menu lists no effort levels.
	click_and_settle(cx, window, ctl("ask", "model"));
	click_and_settle(cx, window, ctl("menu", "ask-model-1"));
	assert_eq!(
		cx.update(|cx| frame.read(cx).feed().read(cx).data().models.default_model.clone()),
		Some("opus".into()),
		"picking a model on a chat also updates the sticky default"
	);
	click_and_settle(cx, window, ctl("ask", "model"));
	assert!(!item(cx, "ask-effort-0") && heading(cx).is_none(), "a model that takes no effort lists none, nor their heading");
	click_and_settle(cx, window, ctl("ask", "model"));
}

#[test]
pub(super) fn ask_screens_and_interactions_pass_at_all_four_widths() {
	// 1. Healthy NewChat across all four widths.
	check_state_across_widths(
		"ask-new",
		Place::Ask(None),
		|now| AskFixture { chats: sample_chats(now), active_id: None, active: None, models: sample_models(), health: AgentHealthSummary::default(), earlier: Vec::new() },
		false,
	);

	// 2. Active chat with earlier words, TeacherText, and ask_deadline_date Skip key across all four widths.
	check_state_across_widths(
		"ask-active-date",
		Place::Ask(Some("talk_midterm".into())),
		|now| AskFixture {
			chats: sample_chats(now),
			active_id: Some("talk_midterm".into()),
			active: Some(active_date_chat()),
			models: sample_models(),
			health: AgentHealthSummary::default(),
			earlier: vec![EarlierWord { who: Speaker::You, text: "Can we plan my review for next week?".into() }],
		},
		false,
	);

	// 3. Active chat with interactive Plan Card approval + unhealthy SetupFoot across all four widths.
	check_state_across_widths(
		"ask-plan-setup",
		Place::Ask(Some("talk_hw".into())),
		|now| AskFixture {
			chats: sample_chats(now),
			active_id: Some("talk_hw".into()),
			active: Some(active_plan_chat()),
			models: sample_models(),
			health: unhealthy_setup(),
			earlier: Vec::new(),
		},
		true,
	);

	// 4. Interactive checks + 1500x900 Quiet screenshots.
	let now = clock::now_ms();

	// Screenshot 1: New Ask page with All ideas expanded.
	let (mut cx, window, _) = open_ask(
		1500.,
		Place::Ask(None),
		AskFixture { chats: sample_chats(now), active_id: None, active: None, models: sample_models(), health: AgentHealthSummary::default(), earlier: Vec::new() },
	);
	click_and_settle(&mut cx, window, ctl("ask", "all-ideas"));
	let breaches = check_frame_rules(&mut cx, window, crate::look::compose::Width::Wide, false);
	assert!(breaches.is_empty(), "ask-new all-ideas breaches:\n{}", breaches.join("\n"));
	save_png(&mut cx, window, "ask-new-chat-1500.png");

	// Screenshot 2: Active Ask chat with ask_deadline_date Skip key, ModelKey, and Ideas popup.
	let (mut cx, window, frame) = open_ask(
		1500.,
		Place::Ask(Some("talk_midterm".into())),
		AskFixture {
			chats: sample_chats(now),
			active_id: Some("talk_midterm".into()),
			active: Some(active_date_chat()),
			models: sample_models(),
			health: AgentHealthSummary::default(),
			earlier: vec![EarlierWord { who: Speaker::You, text: "Can we plan my review for next week?".into() }],
		},
	);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("ask", "skip-date")).is_some()).unwrap(), "Skip key should render for ask_deadline_date");
	save_png(&mut cx, window, "ask-active-date-skip-1500.png");

	check_effort_menu(&mut cx, window, &frame);
	// Click Skip, start the lesson and verify it appends the exact SKIP_LINE learner plate.
	click_and_settle(&mut cx, window, ctl("ask", "skip-date"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("ask", "skip-date")).is_none()).unwrap(), "Skip key hides after sending");
	let sent_skip = cx.update(|cx| {
		let ask = frame.read(cx).ask_page().read(cx);
		ask.thread_items().iter().any(|item| matches!(item, crate::pages::ask::AskThreadItem::You { text, .. } if text.as_ref() == SKIP_LINE))
	});
	assert!(sent_skip, "Skip key did not send SKIP_LINE");

	// Screenshot 3: Active chat with Plan Card approval + SetupFoot unhealthy notice (Stop sits beside Send while running).
	let (mut cx, window, frame) = open_ask(
		1500.,
		Place::Ask(Some("talk_hw".into())),
		AskFixture {
			chats: sample_chats(now),
			active_id: Some("talk_hw".into()),
			active: Some(active_plan_chat()),
			models: sample_models(),
			health: unhealthy_setup(),
			earlier: Vec::new(),
		},
	);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("ask", "stop")).is_some() && window.try_find(ctl("ask", "send")).is_some()).unwrap(), "Stop should appear beside Send while running");
	save_png(&mut cx, window, "ask-plan-approval-setup-1500.png");

	// Toggle one plan item off -> checked count drops from 2 to 1, then open inline steering.
	click_and_settle(&mut cx, window, ctl("ask", "plan-item-hw7"));
	let checked = cx.update(|cx| frame.read(cx).ask_page().read(cx).plan_checked_count("plan_1"));
	assert_eq!(checked, 1, "unchecking a plan item did not update selection");
	click_and_settle(&mut cx, window, ctl("ask", "instead"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("ask", "instead-input")).is_some()).unwrap(), "steering box did not open");

	// Narrow `< Chats` back navigation returns from `/ask/talk_midterm` to `/ask`.
	let (mut cx, window, frame) = open_ask(
		720.,
		Place::Ask(Some("talk_midterm".into())),
		AskFixture { chats: sample_chats(now), active_id: Some("talk_midterm".into()), active: Some(active_date_chat()), models: sample_models(), health: AgentHealthSummary::default(), earlier: Vec::new() },
	);
	click_and_settle(&mut cx, window, ctl("ask", "back-chats"));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Ask(None));

	// Sending on a new Ask chat defers navigation cleanly (no re-entrant Entity<AskPage> borrow panic).
	cx.update(|cx| {
		let ask = frame.read(cx).ask_page().clone();
		ask.update(cx, |page, cx| page.send_line("What should I study?".into(), cx));
	});
	settle(&mut cx, window);
	assert!(matches!(cx.update(|cx| frame.read(cx).place()), Place::Ask(Some(_))), "new Ask send should navigate cleanly via deferred frame.go");
}

#[test]
fn talk_chat_service_round_trips_create_model_and_read() {
	let dir = std::env::temp_dir().join(format!("gs-ask-svc-{}", gs_base::ids::uuid()));
	for folder in ["data", "home", "tmp"] {
		std::fs::create_dir_all(dir.join(folder)).unwrap();
	}
	let root = std::fs::canonicalize(&dir).unwrap();
	let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
	let created = create_talk_chat(&app, "Help me review Bayes' rule", Some("claude-sonnet-4-5"), None, None).expect("create talk chat");
	let id = created["id"].str_or_empty().to_owned();
	assert!(!id.is_empty());

	set_chat_model(&app, &id, Some("claude-opus-4-5")).expect("set chat model");
	let list = read_talk_chats(&app);
	assert_eq!(list.len(), 1);
	assert_eq!(list[0].id.as_ref(), id);
	assert_eq!(list[0].model.as_deref(), Some("claude-opus-4-5"));
	assert!(list[0].updated_at > 0, "updatedAt ISO string should parse to epoch ms");

	let loaded = read_talk_chat(&app, &id).expect("read talk chat");
	assert_eq!(loaded.model.as_deref(), Some("claude-opus-4-5"));

	set_chat_model(&app, &id, None).expect("reset chat model to default");
	let reset = read_talk_chat(&app, &id).expect("read reset talk chat");
	assert_eq!(reset.model, None);

	let _ = std::fs::remove_dir_all(&dir);
}

/// In a window too short for a new chat's ideas, they scroll under the title and the writing row,
/// which stay where they are.
#[test]
fn a_short_new_chat_scrolls_its_ideas_under_the_writing_row() {
	let now = clock::now_ms();
	let fixture = AskFixture { chats: sample_chats(now), active_id: None, active: None, models: sample_models(), health: AgentHealthSummary::default(), earlier: Vec::new() };
	let (mut cx, window, frame) = open_in(size(px(1100.), px(520.)), move |_| views::with_data(now), Place::Ask(None));
	cx.update(|cx| frame.read(cx).ask_page().clone().update(cx, |page, cx| page.set_fixture(fixture, cx)));
	settle(&mut cx, window);
	settle(&mut cx, window);
	let ideas = crate::look::quiet::ideas_scroll();
	let tops = |cx: &mut HeadlessAppContext| {
		cx.update_window(window, |_, window, _| {
			let top = |id| f32::from(window.find(id).bounds().top());
			(top(ElementId::Name("txt:ask:new-chat-title".into())), window.find(ctl("ask", "send")).bounds(), top(reg("ask:try-asking")))
		})
		.unwrap()
	};
	let (title, send, list) = tops(&mut cx);
	cx.update_window(window, |_, window, cx| {
		window.scroll(ideas, ScrollDelta::Pixels(point(px(0.), px(-200.))), cx);
		window.render_frame(cx);
		window.render_frame(cx);
	})
	.unwrap();
	let (title_now, send_now, list_now) = tops(&mut cx);
	assert!(list_now < list - 50., "the ideas scrolled: {list_now} from {list}");
	assert!(title_now == title && send_now == send, "the title and Send stayed: {title_now} from {title}, {send_now:?} from {send:?}");
	assert!(title >= 96. && f32::from(send.bottom()) <= 520., "and both are in the window: {title}, {send:?}");

	// In the smallest window, with the setup lines over the writing row, everything is still reached.
	let fixture = AskFixture { chats: sample_chats(now), active_id: None, active: None, models: sample_models(), health: unhealthy_setup(), earlier: Vec::new() };
	let (mut cx, window, frame) = open_in(size(px(640.), px(480.)), move |_| views::with_data(now), Place::Ask(None));
	cx.update(|cx| frame.read(cx).ask_page().clone().update(cx, |page, cx| page.set_fixture(fixture, cx)));
	settle(&mut cx, window);
	settle(&mut cx, window);
	let mut breaches = check_frame_rules(&mut cx, window, Width::Narrow, false);
	breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
	assert!(breaches.is_empty(), "a new chat with setup lines in 640x480:\n{}", breaches.join("\n"));
}
