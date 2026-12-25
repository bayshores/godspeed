//! Layout gate screens, 4-width geometric checks, 1500x900 dark Quiet screenshots, and live
//! `gs_services::App` integration tests for the agent card, Settings → Teacher and Plugins.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use gpui_kit::base::Selectable as _;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyElement, AnyWindowHandle, Context, ElementId, Entity, HeadlessAppContext, Render, TestSupportExt as _, WeakEntity, Window, div, px, size};
use gs_base::config::Paths;
use gs_base::events::EventKind;
use gs_base::ids;
use gs_core::records::teaching_areas::{RULE_MAX_CHARS, rule_length_line};
use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::{Json, json};

use super::reach::press_counted;
use super::rules::{self, Found};
use super::screens_journey::{open_live, silent_scratch_app, wait_until};
use super::{HEIGHT, WIDTHS, close_or_quit, frames_asked_at_rest, settle};
use crate::frame::Frame;
use crate::headless;
use crate::kit::agent_card::{AgentSetupState, draw_agent_compact};
use crate::kit::files_in::PICK_AGAIN;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::settings_instructions as instructions_kit;
use crate::kit::settings_plugins as plugins_kit;
use crate::kit::settings_teacher as teacher_kit;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::os::terminal_command::CommandState;
use crate::pages::Place;
use crate::pages::settings::SettingsSection;
use crate::pages::settings_plugins::SettingsPluginsPage;
use crate::pages::settings_teacher::SettingsTeacherPage;
use crate::pages::settings_teaching::{SettingsTeachingPage, TeachingCard};
use crate::records::Read;
use crate::records::feed::tests::RUNTIME;
use crate::records::settings_agent::{
	AgentCheckRow, AgentFailure, AgentFolderView, AgentHealthView, AgentLoginState, AgentUpdateState, PromptSegmentRecord, RememberedNoteRecord, TeachingSettingsView,
	WebSearchRecord, read_agent_folder, read_prompt_segments, save_prompt_override, save_teacher_name,
};
use crate::records::settings_plugins::{InstalledPluginRecord, InstalledPluginState, ListedPluginRecord, LoadedPlugin, PluginSettingKind, PluginSettingSpec, PluginSourceRecord};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
	Teacher,
	Plugins,
	Compact,
}

struct SettingsHarness {
	tab: Tab,
	teacher: Entity<SettingsTeacherPage>,
	teaching: Entity<SettingsTeachingPage>,
	plugins: Entity<SettingsPluginsPage>,
	compact_agent: Entity<AgentSetupState>,
}

impl SettingsHarness {
	fn new(app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let teacher = cx.new(|cx| SettingsTeacherPage::new(app.clone(), window, cx));
		let teaching = cx.new(|cx| SettingsTeachingPage::new(WeakEntity::new_invalid(), app.clone(), window, cx));
		let plugins = cx.new(|cx| SettingsPluginsPage::new(app.clone(), cx));
		let compact_agent = cx.new(|cx| AgentSetupState::new(app, window, cx));
		Self { tab: Tab::Teacher, teacher, teaching, plugins, compact_agent }
	}
}

impl Render for SettingsHarness {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let viewport = window.viewport_size();
		let page_w = viewport.width;
		let page_h = viewport.height;
		let room = Room { size: size(page_w, page_h - px(52.)), width: Width::of(page_w) };

		let tab_bar = draw_tab_bar(self.tab, cx);
		let body: AnyElement = match self.tab {
			Tab::Teacher if self.teaching.read(cx).instructions_open => instructions_kit::draw(&self.teaching, room, window, cx),
			Tab::Teacher => {
				let tokens = &cx.look().tokens;
				let (side, max_w) = (tokens.space.page_side.at(room.width), tokens.size.page_max_w);
				let two_col = tokens.laid_width(f32::from(page_w)) >= teacher_kit::TEACHER_TWO_COL_AT;
				let cards = teacher_kit::draw_section(&self.teacher, &self.teaching, two_col, window, cx);
				v_flex()
					.id(reg(&format!("scroll:settings-teacher:{}", room.width.name())))
					.flex_1()
					.min_h_0()
					.w_full()
					.overflow_y_scroll()
					.px(side)
					.py(px(24.))
					.items_center()
					.child(div().w_full().max_w(max_w).child(cards))
					.test_support()
					.into_any_element()
			}
			Tab::Plugins => plugins_kit::draw(&self.plugins, room, window, cx),
			Tab::Compact => {
				let card = draw_agent_compact(&self.compact_agent, window, cx);
				v_flex()
					.id(reg("settings-compact:host"))
					.flex_1()
					.w_full()
					.p(px(24.))
					.items_center()
					.child(div().w_full().max_w(px(560.)).children(card))
					.test_support()
					.into_any_element()
			}
		};

		let tokens = &cx.look().tokens;
		let page_box = v_flex()
			.id(reg_fills("page", "settings host page fills the window"))
			.flex_1()
			.min_w_0()
			.h_full()
			.min_h_0()
			.bg(tokens.surface.page)
			.overflow_hidden()
			.child(tab_bar)
			.child(body)
			.test_support();

		h_flex().size_full().bg(tokens.surface.bar).child(div().flex_1().min_w_0().h_full().child(page_box))
	}
}

fn draw_tab_bar(active: Tab, cx: &gpui_kit::App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let tabs = [
		("General", false),
		("Appearance", false),
		("Teacher", active == Tab::Teacher),
		("Plugins", active == Tab::Plugins),
	];
	let pills: Vec<AnyElement> = tabs
		.into_iter()
		.map(|(label, on)| {
			Key::new(ctl("settings-tabs", label), KeyKind::Row)
				.selected(on)
				.h(px(30.))
				.px(px(10.))
				.child(Words::new(label, Role::Key, if on { tokens.text.one } else { tokens.text.two }).named("settings-tabs", label))
				.into_any_element()
		})
		.collect();
	h_flex()
		.w_full()
		.h(px(52.))
		.px(px(24.))
		.items_center()
		.justify_between()
		.gap(px(16.))
		.child(Words::new("Settings", Role::Title, tokens.text.one).named("settings-tabs", "title"))
		.child(h_flex().items_center().gap(px(4.)).children(pills))
		.into_any_element()
}

pub(super) fn ready_health() -> AgentHealthView {
	AgentHealthView {
		agent: FolderAgent::Claude,
		checking: false,
		own_command: false,
		checks: vec![
			AgentCheckRow { check: "installed".to_owned(), state: "passed".to_owned(), fact: Some("2.1.14".to_owned()), failure: None },
			AgentCheckRow { check: "loggedIn".to_owned(), state: "passed".to_owned(), fact: Some("Max".to_owned()), failure: None },
		],
		failing: None,
		login: None,
		update: None,
	}
}

pub(super) fn sample_folder() -> AgentFolderView {
	AgentFolderView {
		short: "~/godspeed".to_owned(),
		start_commands: HashMap::new(),
		picked_agent: Some(FolderAgent::Claude),
		models: HashMap::from([("claude", "sonnet".to_owned())]),
		efforts: HashMap::from([("claude", "high".to_owned())]),
	}
}

pub(super) fn sample_teaching_fixture() -> (TeachingSettingsView, Vec<PromptSegmentRecord>, Vec<RememberedNoteRecord>, WebSearchRecord) {
	let settings = TeachingSettingsView {
		teacher_name: "Quigley".to_owned(),
		agent_raw: json!({
			"tools": { "research": true, "explain": false },
			"rules": {
				"facts": [
					"Always cite the textbook section or lecture page when verifying a theorem.",
					"Show exact counterexamples before stating the general condition."
				],
				"voice": ["Keep explanations under four sentences unless I ask for more."]
			}
		}),
		graph_enabled: true,
		saved_rule_times: HashMap::from([
			(
				("facts".to_owned(), "Show exact counterexamples before stating the general condition.".to_owned()),
				"2026-11-24T15:30:00Z".to_owned(),
			),
		]),
	};
	let segments = vec![
		PromptSegmentRecord {
			path: "shared/15-accuracy.md".to_owned(),
			source_text: "Never guess a formula or historical date. Verify against learner notes or web search first.".to_owned(),
			override_text: Some("Never guess a formula or date. Always verify against lecture slides or Tavily search first.".to_owned()),
		},
		PromptSegmentRecord {
			path: "teacher/40-jobs.md".to_owned(),
			source_text: "Run background research jobs only when the learner asks for outside sources.".to_owned(),
			override_text: None,
		},
	];
	let notes = vec![
		RememberedNoteRecord {
			id: "note_1".to_owned(),
			text: "Prefers concrete two-by-two matrices before abstract linear maps.".to_owned(),
			space_name: Some("Linear Algebra".to_owned()),
			created_at: "2026-11-21T18:00:00Z".to_owned(),
		},
		RememberedNoteRecord {
			id: "note_2".to_owned(),
			text: "Reviews Bayes' rule fastest when shown a frequency tree.".to_owned(),
			space_name: Some("Probability".to_owned()),
			created_at: "2026-11-25T11:20:00Z".to_owned(),
		},
	];
	let web_search = WebSearchRecord { key_end: Some("9f4a".to_owned()), used: Some(142), limit: Some(1000), error: None };
	(settings, segments, notes, web_search)
}

pub(super) fn sample_plugins_fixture() -> (Vec<InstalledPluginRecord>, Vec<ListedPluginRecord>) {
	let installed = vec![
		InstalledPluginRecord {
			id: "flashcards".to_owned(),
			folder: "/tmp/plugins/flashcards".to_owned(),
			state: InstalledPluginState::Loaded(Box::new(LoadedPlugin {
				name: "Flashcards".to_owned(),
				description: "Spaced review decks synced with your finished lessons".to_owned(),
				version: "1.2.0".to_owned(),
				author: "godspeed".to_owned(),
				network: vec!["anki.local".to_owned()],
				uses: vec!["agent".to_owned(), "space".to_owned()],
				enabled: true,
				values: HashMap::from([
					("auto_add".to_owned(), Json::Bool(true)),
					("deck_style".to_owned(), Json::from("Cloze")),
					("daily_cap".to_owned(), Json::from(25.0)),
					("schedule".to_owned(), Json::from("FSRS")),
				]),
				settings: vec![
					PluginSettingSpec { key: "auto_add".to_owned(), label: "Add missed facts automatically".to_owned(), kind: PluginSettingKind::Toggle, default: Json::Bool(true) },
					PluginSettingSpec {
						key: "deck_style".to_owned(),
						label: "Card style".to_owned(),
						kind: PluginSettingKind::Choice(vec!["Basic".to_owned(), "Cloze".to_owned(), "Reversed".to_owned()]),
						default: Json::from("Basic"),
					},
					PluginSettingSpec {
						key: "schedule".to_owned(),
						label: "Scheduler".to_owned(),
						kind: PluginSettingKind::Choice(vec!["FSRS".to_owned(), "SM-2".to_owned(), "Leitner".to_owned(), "Exam".to_owned(), "Custom".to_owned()]),
						default: Json::from("FSRS"),
					},
					PluginSettingSpec {
						key: "daily_cap".to_owned(),
						label: "Daily review limit".to_owned(),
						kind: PluginSettingKind::Number { min: Some(5.0), max: Some(200.0) },
						default: Json::from(20.0),
					},
				],
				source: Some(PluginSourceRecord { repo: "bayshores/flashcards".to_owned(), tag: "v1.2.0".to_owned(), path: None }),
			})),
		},
		InstalledPluginRecord {
			id: "latex-export".to_owned(),
			folder: "/tmp/plugins/latex-export".to_owned(),
			state: InstalledPluginState::Loaded(Box::new(LoadedPlugin {
				name: "LaTeX Export".to_owned(),
				description: "Export study sheets as printable TeX files".to_owned(),
				version: "0.4.1".to_owned(),
				author: "Community".to_owned(),
				network: Vec::new(),
				uses: vec!["space".to_owned()],
				enabled: false,
				values: HashMap::new(),
				settings: Vec::new(),
				source: None,
			})),
		},
		InstalledPluginRecord {
			id: "old-notes".to_owned(),
			folder: "/tmp/plugins/old-notes".to_owned(),
			state: InstalledPluginState::Broken { error: "manifest.json is missing required field \"entry\"".to_owned() },
		},
	];
	let listed = vec![
		ListedPluginRecord {
			id: "flashcards".to_owned(),
			repo: "bayshores/flashcards".to_owned(),
			tag: "v1.3.0".to_owned(),
			path: None,
			name: "Flashcards".to_owned(),
			description: "Spaced review decks synced with your finished lessons".to_owned(),
			network: vec!["anki.local".to_owned()],
			uses: vec!["agent".to_owned(), "space".to_owned()],
		},
		ListedPluginRecord {
			id: "pomodoro".to_owned(),
			repo: "bayshores/pomodoro".to_owned(),
			tag: "v1.0.0".to_owned(),
			path: None,
			name: "Focus Timer".to_owned(),
			description: "Gentle study intervals paired with your deadlines".to_owned(),
			network: Vec::new(),
			uses: Vec::new(),
		},
	];
	(installed, listed)
}

fn check_harness_rules(cx: &mut HeadlessAppContext, window: AnyWindowHandle, label: &str, width: f32) {
	settle(cx, window);
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let breaches = [
		rules::inside_the_window(&found, viewport),
		rules::not_covered(&found),
		rules::no_text_cut_off(&found),
		rules::hollow_boxes(&found),
	]
	.concat();
	assert!(breaches.is_empty(), "{label} at {width}x{HEIGHT} broke rules:\n{}", breaches.join("\n"));
	let asked = frames_asked_at_rest(cx, window);
	assert_eq!(asked, 0, "{label} at {width}x{HEIGHT} kept asking for {asked} frames at rest");
}

#[test]
pub(super) fn settings_agent_screens_pass_at_all_four_widths() {
	for (width, _) in WIDTHS {
		let mut cx = headless::context();
		let (window, harness) = headless::open(&mut cx, size(px(width), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(None, window, cx)));
		check_teacher_and_compact(&mut cx, window, &harness, width);
		check_plugins(&mut cx, window, &harness, width);
	}
}

#[test]
fn three_way_agent_switcher_fits_settings_and_compact_at_narrow_widths_and_zoom() {
	let pictures = std::env::var_os(super::GS_LAYOUT_PICTURES).is_some();
	for (width, scale) in [(640., 1.0), (720., 1.0), (1440., 1.0), (640., 1.5), (720., 1.5), (1440., 1.5), (640., 2.0), (1440., 2.0)] {
		let mut cx = headless::context();
		let (window, harness) = headless::open(&mut cx, size(px(width), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(None, window, cx)));
		cx.update(|cx| {
			crate::look::apply_appearance(&crate::look::derive_theme::AppearanceSpec { text_size: scale, ..Default::default() }, cx);
		});
		show_teacher(&mut cx, window, &harness, sample_teaching_fixture());
		settle(&mut cx, window);
		let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
		let card = rules::within(found, "reg:agent:card");
		assert!(!card.is_empty(), "agent:card missing at {width} zoom {scale}");
		let breaches = [
			rules::inside_the_window(&card, viewport),
			rules::not_covered(&card),
			rules::no_text_cut_off(&card),
			rules::hollow_boxes(&card),
		]
		.concat();
		assert!(breaches.is_empty(), "settings-agent-3way-z{scale} at {width}x{HEIGHT} broke rules:\n{}", breaches.join("\n"));
		assert!(shows(&mut cx, window, ctl("agent", "pick-antigravity")), "Antigravity option missing at {width} zoom {scale}");
		if pictures {
			headless::save_picture(&mut cx, window, &format!("agy-settings-{width}-z{scale}"));
		}

		cx.update_window(window, |_, _, cx| {
			harness.update(cx, |h, cx| {
				h.tab = Tab::Compact;
				let mut h_agy = ready_health();
				h_agy.agent = FolderAgent::Antigravity;
				h_agy.checks[1].state = "failed".to_owned();
				h_agy.failing = Some(AgentFailure { check: "loggedIn".to_owned(), problem: "signedOut".to_owned(), reason: None, needs: None, link: None });
				h.compact_agent.update(cx, |s, cx| s.set_fixture(Some(h_agy), Some(sample_folder()), None, cx));
				cx.notify();
			});
		})
		.unwrap();
		settle(&mut cx, window);
		let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
		let compact = rules::within(found, "reg:agent:compact");
		assert!(!compact.is_empty(), "agent:compact missing at {width} zoom {scale}");
		let breaches = [
			rules::inside_the_window(&compact, viewport),
			rules::not_covered(&compact),
			rules::no_text_cut_off(&compact),
			rules::hollow_boxes(&compact),
		]
		.concat();
		assert!(breaches.is_empty(), "compact-agent-3way-z{scale} at {width}x{HEIGHT} broke rules:\n{}", breaches.join("\n"));
		assert!(shows(&mut cx, window, ctl("agent", "compact-pick-antigravity")), "compact Antigravity option missing at {width} zoom {scale}");
		if pictures {
			headless::save_picture(&mut cx, window, &format!("agy-compact-{width}-z{scale}"));
		}
	}
}

/// A sign-in that could not start is said once: on the Account row, not again as the card's error.
/// Any other error still shows in red.
#[test]
fn a_sign_in_that_could_not_start_is_said_once_on_both_cards() {
	let mut cx = headless::context();
	let (window, harness) = headless::open(&mut cx, size(px(1440.), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(None, window, cx)));
	show_teacher(&mut cx, window, &harness, sample_teaching_fixture());
	let reason = "The sign-in page didn't open. Check your internet connection and try again.";
	let mut failed = signed_out_health();
	failed.login = Some(AgentLoginState::Failed { reason: reason.to_owned() });
	let words = |name: &str| ElementId::Name(format!("txt:agent:{name}").into());
	for (tab, tip, red) in [(Tab::Teacher, "account-tip", "error"), (Tab::Compact, "compact-tip", "compact-error")] {
		for (error, red_shows) in [(reason, false), ("The page could not be opened.", true)] {
			show_setup(&mut cx, window, &harness, (tab, failed.clone()), |s| s.error = Some(error.into()));
			assert!(shows(&mut cx, window, words(tip)), "{tip} says why the sign-in did not start");
			assert_eq!(shows(&mut cx, window, words(red)), red_shows, "{red} with \"{error}\"");
		}
	}
}

/// A code works only for the sign-in whose page showed it, so another sign-in starts with an empty
/// box. The stand-in agent has no sign-in, so no page opens.
#[test]
fn a_new_sign_in_starts_with_an_empty_code_box() {
	let (_scratch, app) = silent_scratch_app();
	let mut cx = headless::context();
	cx.allow_parking();
	let (window, harness) = headless::open(&mut cx, size(px(1440.), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(Some(app), window, cx)));
	drain_live(&mut cx);
	show_setup(&mut cx, window, &harness, (Tab::Compact, signed_out_health()), |_| ());
	let code = cx.update(|cx| harness.read(cx).compact_agent.read(cx).code_input.clone());
	cx.update_window(window, |_, window, cx| {
		code.update(cx, |input, cx| input.set_value("an-old-code", window, cx));
		window.click(ctl("agent", "compact-key-0"), cx);
	})
	.unwrap();
	assert_eq!(cx.update(|cx| code.read(cx).value().to_string()), "", "the last sign-in's code waits in the box");
	drain_live(&mut cx);
}

/// While something runs that a pick cannot go beside, as a sign-in that is starting, the switch
/// between agents is off with the keys beside it on both cards, and on again after it.
#[test]
fn the_agent_switch_is_off_while_a_sign_in_starts() {
	let mut cx = headless::context();
	let (window, harness) = headless::open(&mut cx, size(px(1440.), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(None, window, cx)));
	show_teacher(&mut cx, window, &harness, sample_teaching_fixture());
	for (tab, prefix) in [(Tab::Teacher, "pick-"), (Tab::Compact, "compact-pick-")] {
		for busy in [true, false] {
			show_setup(&mut cx, window, &harness, (tab, signed_out_health()), |s| s.busy = busy);
			for agent in FolderAgent::ALL {
				let option = format!("{prefix}{}", agent.name());
				assert_eq!(locked(&mut cx, window, ctl("agent", &option)), busy, "{option} with busy {busy}");
			}
		}
	}
}

fn signed_out_health() -> AgentHealthView {
	let mut health = ready_health();
	health.checks[1].state = "failed".to_owned();
	health.failing = Some(AgentFailure { check: "loggedIn".to_owned(), problem: "signedOut".to_owned(), reason: None, needs: None, link: None });
	health
}

/// Shows the agent card of `tab` with `health`, after `change`.
fn show_setup(cx: &mut HeadlessAppContext, window: AnyWindowHandle, harness: &Entity<SettingsHarness>, (tab, health): (Tab, AgentHealthView), change: impl FnOnce(&mut AgentSetupState)) {
	cx.update(|cx| {
		harness.update(cx, |h, cx| {
			h.tab = tab;
			let setup = if tab == Tab::Compact { h.compact_agent.clone() } else { h.teacher.read(cx).agent_setup.clone() };
			setup.update(cx, |s, cx| {
				s.set_fixture(Some(health), Some(sample_folder()), None, cx);
				change(s);
			});
			cx.notify();
		});
	});
	settle(cx, window);
}

/// Shows the Teacher tab with a ready agent, the terminal command not installed, and `teaching`.
fn show_teacher(
	cx: &mut HeadlessAppContext,
	window: AnyWindowHandle,
	harness: &Entity<SettingsHarness>,
	(settings, segments, notes, search): (TeachingSettingsView, Vec<PromptSegmentRecord>, Vec<RememberedNoteRecord>, WebSearchRecord),
) {
	cx.update_window(window, |_, window, cx| {
		harness.update(cx, |h, cx| {
			h.tab = Tab::Teacher;
			let setup = h.teacher.read(cx).agent_setup.clone();
			setup.update(cx, |s, cx| s.set_fixture(Some(ready_health()), Some(sample_folder()), None, cx));
			h.teacher.update(cx, |t, cx| t.set_command_editor_open(false, "", window, cx));
			h.teacher.update(cx, |t, cx| t.set_terminal_command(CommandState::Missing, cx));
			h.teaching.update(cx, |p, cx| p.set_fixture(settings, segments, notes, search, cx));
			cx.notify();
		});
	})
	.unwrap();
}

/// A rule as long as a learner really writes keeps its "Saved by" words and its × inside the
/// window and uncut, at every 65 points from 720 to 1500.
#[test]
fn long_saved_rules_stay_inside_their_rows_at_every_width() {
	let long = [
		"Keep teaching messages short: a few lines per step, no long tables or walls of text.",
		"Briefly explain any math term (e.g. invariant, inductive step) in plain words the first time it comes up.",
		"Lead with the direct answer or command; skip background, caveats and explanations unless asked.",
	];
	let (mut settings, segments, notes, search) = sample_teaching_fixture();
	settings.agent_raw = json!({ "tools": { "research": true, "explain": false }, "rules": { "voice": long } });
	settings.saved_rule_times.insert(("voice".to_owned(), long[0].to_owned()), "2026-11-24T15:30:00Z".to_owned());
	settings.saved_rule_times.insert(("voice".to_owned(), long[1].to_owned()), "2026-11-24T15:30:00Z".to_owned());
	let mut width = 720.;
	while width <= 1500. {
		let mut cx = headless::context();
		let (window, harness) = headless::open(&mut cx, size(px(width), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(None, window, cx)));
		show_teacher(&mut cx, window, &harness, (settings.clone(), segments.clone(), notes.clone(), search.clone()));
		check_harness_rules(&mut cx, window, "settings-teacher-long-rules", width);
		if width == 850. {
			headless::save_picture(&mut cx, window, "settings-teacher-long-rules-850");
		}
		width += 65.;
	}
}

/// Asking before a saved note goes leaves the note as it stood, with the question on its own line
/// under it, and puts the Delete that acts away from the one that asked, so a double click asks and
/// no more.
#[test]
fn asking_before_a_note_goes_stands_under_the_note() {
	for width in [640., 1100.] {
		let mut cx = headless::context();
		let (window, harness) = headless::open(&mut cx, size(px(width), px(4000.)), |window, cx| cx.new(|cx| SettingsHarness::new(None, window, cx)));
		show_teacher(&mut cx, window, &harness, sample_teaching_fixture());
		settle(&mut cx, window);
		let bounds = |cx: &mut HeadlessAppContext, id: ElementId| cx.update_window(window, |_, window, _| window.find(id).bounds()).unwrap();
		let words = |thing: &str| ElementId::Name(format!("txt:settings-teaching:{thing}").into());
		let before = bounds(&mut cx, words("note-text-0"));
		let asks = bounds(&mut cx, ctl("settings-teaching", "note-delete-0"));
		cx.update_window(window, |_, window, cx| window.click(ctl("settings-teaching", "note-delete-0"), cx)).unwrap();
		settle(&mut cx, window);
		let after = bounds(&mut cx, words("note-text-0"));
		assert!(after.size.height <= before.size.height, "the question squeezes the note at {width}: {before:?} then {after:?}");
		let question = bounds(&mut cx, words("note-ask-0"));
		assert!(question.top() >= after.bottom(), "the question is not under the note at {width}: {question:?} {after:?}");
		let acts = bounds(&mut cx, ctl("settings-teaching", "note-confirm-0"));
		assert!(!acts.intersects(&asks), "the second press of a double click deletes the note at {width}: {asks:?} {acts:?}");
	}
}

fn check_teacher_and_compact(cx: &mut HeadlessAppContext, window: AnyWindowHandle, harness: &Entity<SettingsHarness>, width: f32) {
	show_teacher(cx, window, harness, sample_teaching_fixture());
	check_harness_rules(cx, window, "settings-teacher-ready", width);
	headless::save_picture(cx, window, &format!("settings-teacher-{width}"));
	check_teacher_rows(cx, window, harness, width);

	// Setup unfolded: the sign-in asking for its code beside the open start command editor.
	cx.update_window(window, |_, window, cx| {
		harness.update(cx, |h, cx| {
			let setup = h.teacher.read(cx).agent_setup.clone();
			let mut login_h = ready_health();
			login_h.checks[1].state = "failed".to_owned();
			login_h.failing = Some(AgentFailure { check: "loggedIn".to_owned(), problem: "signedOut".to_owned(), reason: None, needs: None, link: None });
			login_h.login = Some(AgentLoginState::Running { url: "https://claude.ai/login".to_owned(), code: true });
			setup.update(cx, |s, cx| s.set_fixture(Some(login_h), Some(sample_folder()), None, cx));
			h.teacher.update(cx, |t, cx| t.set_command_editor_open(true, "claude --model sonnet", window, cx));
			h.teacher.update(cx, |t, cx| t.set_terminal_command(CommandState::Ready("~/.local/bin/godspeed chat".to_owned()), cx));
			cx.notify();
		});
	})
	.unwrap();
	check_harness_rules(cx, window, "settings-teacher-login-and-cmd", width);
	headless::save_picture(cx, window, &format!("settings-teacher-setup-{width}"));
	let shows_install = cx.update_window(window, |_, window, _| window.try_find(ctl("settings-teacher", "install-terminal")).is_some()).unwrap();
	assert!(!shows_install, "an installed terminal command shows what to type, not its Install key, at {width}");
	let copy = cx.update_window(window, |_, window, _| (window.try_find(ctl("settings-teacher", "copy-terminal")).map(|key| key.bounds()), window.viewport_size())).unwrap();
	assert!(copy.0.is_some_and(|key| key.right() <= copy.1.width), "the installed command's Copy key shows in the window at {width}: {copy:?}");

	// Every inline editor open at once: the search key, a rule, and a note asking before its delete.
	cx.update_window(window, |_, window, cx| {
		harness.update(cx, |h, cx| {
			h.teaching.update(cx, |p, cx| {
				p.changing_tavily = true;
				p.asking_note_delete = Some("note_1".to_owned());
				p.begin_edit_rule("voice", "Keep explanations under four sentences unless I ask for more.".to_owned(), window, cx);
			});
		});
	})
	.unwrap();
	check_harness_rules(cx, window, "settings-teacher-editing", width);
	headless::save_picture(cx, window, &format!("settings-teacher-editing-{width}"));

	// Web search on with no key saved, then off: the key row leaves with the switch.
	let (mut settings, segments, _, _) = sample_teaching_fixture();
	let no_key = WebSearchRecord { key_end: None, used: None, limit: None, error: None };
	show_teacher(cx, window, harness, (settings.clone(), segments.clone(), Vec::new(), no_key.clone()));
	check_harness_rules(cx, window, "settings-teacher-no-key", width);
	assert!(shows(cx, window, ctl("settings-teaching", "tavily-add")), "no saved key offers to add one at {width}");
	settings.agent_raw = json!({ "tools": { "research": false } });
	show_teacher(cx, window, harness, (settings, segments, Vec::new(), no_key));
	check_harness_rules(cx, window, "settings-teacher-search-off", width);
	assert!(!shows(cx, window, ctl("settings-teaching", "tavily-add")), "web search off hides its key row at {width}");

	show_teacher(cx, window, harness, sample_teaching_fixture());
	cx.update_window(window, |_, window, cx| harness.update(cx, |h, cx| h.teaching.update(cx, |p, cx| p.open_instructions(window, cx)))).unwrap();
	check_harness_rules(cx, window, "settings-teacher-instructions", width);
	headless::save_picture(cx, window, &format!("settings-teacher-instructions-{width}"));
	cx.update_window(window, |_, _, cx| harness.update(cx, |h, cx| h.teaching.update(cx, SettingsTeachingPage::close_instructions_now))).unwrap();

	cx.update_window(window, |_, _, cx| {
		harness.update(cx, |h, cx| {
			h.tab = Tab::Compact;
			let mut old_h = ready_health();
			old_h.checks[0].state = "failed".to_owned();
			old_h.failing = Some(AgentFailure { check: "upToDate".to_owned(), problem: "tooOld".to_owned(), reason: None, needs: Some("2.1.0".to_owned()), link: None });
			let failed_update = AgentUpdateState { state: "failed".to_owned(), line: Some("Permission denied".to_owned()), command: "npm install -g @anthropic-ai/claude-code".to_owned(), link: None };
			h.compact_agent.update(cx, |s, cx| s.set_fixture(Some(old_h), Some(sample_folder()), Some(failed_update), cx));
			cx.notify();
		});
	})
	.unwrap();
	check_harness_rules(cx, window, "agent-compact-failed-update", width);
}

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

/// The tab shows the teacher, the four teaching choices and the two lists at once, with Setup's
/// rows out of sight until its head is pressed. Model and Effort live in Ask and lessons instead.
fn check_teacher_rows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, harness: &Entity<SettingsHarness>, width: f32) {
	for (page, thing) in [
		("agent", "pick-claude"),
		("agent", "pick-codex"),
		("agent", "pick-antigravity"),
		("settings-teacher", "name"),
		("settings-teaching", "quiz-mc"),
		("settings-teaching", "tool-research"),
		("settings-teaching", "tavily-change"),
		("settings-teaching", "graph-enabled"),
		("settings-teaching", "own-tools"),
		("settings-teaching", "rule-chip-0"),
		("settings-teaching", "rule-add-input"),
		("settings-teaching", "note-delete-0"),
		("settings-teacher", "setup"),
	] {
		assert!(shows(cx, window, ctl(page, thing)), "{page}:{thing} shows at {width}");
	}
	for (page, thing) in [("agent", "model"), ("agent", "effort"), ("settings-teacher", "change-folder"), ("settings-teacher", "edit-instructions")] {
		assert!(!shows(cx, window, ctl(page, thing)), "{page}:{thing} stays out of sight at {width}");
	}
	cx.update_window(window, |_, _, cx| harness.update(cx, |h, cx| h.teacher.update(cx, SettingsTeacherPage::toggle_setup))).unwrap();
	settle(cx, window);
	for thing in ["change-folder", "edit-command", "install-terminal", "edit-instructions"] {
		assert!(shows(cx, window, ctl("settings-teacher", thing)), "Setup unfolded shows {thing} at {width}");
	}
}

fn check_plugins(cx: &mut HeadlessAppContext, window: AnyWindowHandle, harness: &Entity<SettingsHarness>, width: f32) {
	let (installed, listed) = sample_plugins_fixture();
	cx.update_window(window, |_, _, cx| {
		harness.update(cx, |h, cx| {
			h.tab = Tab::Plugins;
			h.plugins.update(cx, |p, cx| p.set_fixture(installed.clone(), listed.clone(), Some("flashcards"), false, false, cx));
			cx.notify();
		});
	})
	.unwrap();
	check_harness_rules(cx, window, "settings-plugins-sheet", width);
	if width == 1500. {
		headless::save_picture(cx, window, "settings-plugins-1500");
	}

	for (name, picked, add, ask_rm) in [
		("settings-plugins-remove-confirm", Some("flashcards"), false, true),
		("settings-plugins-add", None, true, false),
		("settings-plugins-broken", Some("old-notes"), false, false),
	] {
		cx.update_window(window, |_, _, cx| {
			harness.update(cx, |h, cx| {
				h.plugins.update(cx, |p, cx| p.set_fixture(installed.clone(), listed.clone(), picked, add, ask_rm, cx));
			});
		})
		.unwrap();
		check_harness_rules(cx, window, name, width);
	}
	check_add_sheet_catalog(cx, window, harness, width);
}

/// A plugin comes with names of any length. They wrap or are cut inside their sheet, and the options
/// of a choice too long to stand side by side become a list.
#[test]
fn long_plugin_words_stay_inside_their_sheets() {
	let long = "Flashcards with spaced repetition, image occlusion and shared decks for study groups";
	let options = ["Newest facts first", "Facts I missed most often", "Facts from the next deadline"];
	let (mut installed, listed) = sample_plugins_fixture();
	let InstalledPluginState::Loaded(plugin) = &mut installed[0].state else { panic!("the sample's first plugin is loaded") };
	(plugin.name, plugin.author) = (long.to_owned(), format!("{long} and friends"));
	let PluginSettingKind::Choice(short) = std::mem::replace(&mut plugin.settings[2].kind, PluginSettingKind::Choice(options.map(str::to_owned).to_vec())) else { panic!("the sample's third setting is a choice") };
	assert!(short.len() > options.len());
	let broken = "flashcards-with-spaced-repetition-image-occlusion-and-shared-decks-for-study-groups";
	installed[2].id = broken.to_owned();
	for (width, _) in WIDTHS {
		let mut cx = headless::context();
		let (window, harness) = headless::open(&mut cx, size(px(width), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(None, window, cx)));
		for picked in ["flashcards", broken] {
			cx.update(|cx| {
				harness.update(cx, |h, cx| {
					h.tab = Tab::Plugins;
					h.plugins.update(cx, |p, cx| p.set_fixture(installed.clone(), listed.clone(), Some(picked), false, false, cx));
					cx.notify();
				});
			});
			check_harness_rules(&mut cx, window, picked, width);
			if picked == "flashcards" {
				assert!(shows(&mut cx, window, ctl("settings-plugins", "opt-1-0")), "short options are no longer side by side at {width}");
				assert!(!shows(&mut cx, window, ctl("settings-plugins", "opt-2-0")), "long options stand side by side at {width}");
			}
		}
	}
}

/// Why a search key was refused is said in full under its field.
#[test]
fn a_long_reason_under_the_search_key_wraps() {
	for (width, _) in WIDTHS {
		let mut cx = headless::context();
		let (window, harness) = headless::open(&mut cx, size(px(width), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(None, window, cx)));
		show_teacher(&mut cx, window, &harness, sample_teaching_fixture());
		cx.update(|cx| {
			let teaching = harness.read(cx).teaching.clone();
			teaching.update(cx, |page, cx| {
				page.changing_tavily = true;
				page.tavily_error = Some("Tavily did not accept this key: the account it belongs to was closed. Make a new key on their page, copy all of it, and paste it here again.".into());
				cx.notify();
			});
		});
		check_harness_rules(&mut cx, window, "settings-teacher-key-refused", width);
	}
}

/// The Add sheet says the listed plugins are installed only once it read the list. While the list
/// loads or after it failed, the sheet says that, and a plugin from a folder can still be added.
fn check_add_sheet_catalog(cx: &mut HeadlessAppContext, window: AnyWindowHandle, harness: &Entity<SettingsHarness>, width: f32) {
	let (installed, listed) = sample_plugins_fixture();
	let states = [
		("catalog-loading", Read::Waiting { since: Instant::now() }),
		("catalog-error", Read::Failed("HTTP 503".to_owned())),
		("catalog-empty", Read::Ready(listed.iter().filter(|entry| installed.iter().any(|plugin| plugin.id == entry.id)).cloned().collect())),
	];
	let lines = states.each_ref().map(|(line, _)| *line);
	for (line, catalog) in states {
		cx.update_window(window, |_, _, cx| {
			harness.update(cx, |h, cx| {
				h.plugins.update(cx, |p, cx| {
					p.set_fixture(installed.clone(), Vec::new(), None, true, false, cx);
					p.listed = catalog;
				});
			});
		})
		.unwrap();
		check_harness_rules(cx, window, &format!("settings-plugins-add with {line}"), width);
		let drawn: Vec<&str> = lines.into_iter().filter(|line| shows(cx, window, ElementId::Name(format!("txt:settings-plugins:{line}").into()))).collect();
		assert_eq!(drawn, [line], "what the Add sheet says of the list at {width}");
		assert_eq!(shows(cx, window, ctl("settings-plugins", "catalog-error-retry")), line == "catalog-error", "Try again at {width} with {line}");
		assert!(shows(cx, window, ctl("settings-plugins", "folder-choose")), "From a folder at {width} with {line}");
	}
}

fn temp_app(tag: &str) -> (PathBuf, Arc<gs_services::App>) {
	LazyLock::force(&RUNTIME);
	let dir = std::env::temp_dir().join(format!("gs-p52-{tag}-{}", ids::uuid()));
	let [data, home, tmp, res, agent] = ["data", "home", "tmp", "res", "agent-folder"].map(|name| dir.join(name));
	for d in [&data, &home, &tmp, &res, &agent] {
		std::fs::create_dir_all(d).unwrap();
	}
	let app = gs_services::App::new(Paths::new(data, home, tmp, res), None);
	(dir, app)
}

fn drain_live(cx: &mut HeadlessAppContext) {
	for _ in 0..20 {
		cx.run_until_parked();
		std::thread::sleep(Duration::from_millis(15));
	}
	cx.run_until_parked();
}

#[test]
fn live_settings_teacher_and_plugins_round_trip() {
	let (dir, app) = temp_app("live");
	let mut cx = headless::context();
	cx.allow_parking();
	let (window, harness) = headless::open(&mut cx, size(px(1200.), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(Some(app.clone()), window, cx)));
	drain_live(&mut cx);
	exercise_live_teacher(&mut cx, window, &harness, &app, &dir);
	exercise_live_teaching(&mut cx, window, &harness, &app);
	exercise_live_plugins(&mut cx, window, &harness, &dir);
	let _ = std::fs::remove_dir_all(&dir);
}

/// A note the teacher remembers while Settings, Teacher is open joins the list on screen.
#[test]
fn a_note_remembered_while_the_teacher_tab_is_open_is_listed() {
	let (_scratch, app) = silent_scratch_app();
	let (mut cx, window, frame) = open_live(app.clone(), 1200., Place::Settings);
	let teaching = cx.update(|cx| {
		let page = frame.read(cx).settings().clone();
		page.update(cx, |page, cx| page.select_section(SettingsSection::Teacher, cx));
		page.read(cx).teaching.clone()
	});
	wait_until(&mut cx, window, "the empty list of notes", |cx| cx.update(|cx| teaching.read(cx).notes.ready().is_some_and(Vec::is_empty)));
	app.stores.agent_notes.add_agent_note("Prefers proofs by picture.", None).unwrap();
	app.events.emit(EventKind::AgentNotesChanged, json!({}));
	wait_until(&mut cx, window, "the new note", |cx| cx.update(|cx| teaching.read(cx).notes.ready().is_some_and(|notes| notes.iter().any(|note| note.text == "Prefers proofs by picture."))));
}

/// Settings reads the name again at every change of a chat, as a reply that runs makes many: the
/// name field keeps its selection and what is being typed, and still takes a name saved elsewhere.
#[test]
fn the_name_field_is_left_alone_while_the_saved_name_stays() {
	let (_scratch, app) = silent_scratch_app();
	let (mut cx, window, frame) = open_live(app.clone(), 1200., Place::Settings);
	let name = teacher_name_field(&mut cx, &frame);
	let chat_changed = || app.events.emit(EventKind::RecordChanged, json!({ "chatId": "chat_reply" }));
	save_teacher_name(&app, "Max").unwrap();
	chat_changed();
	wait_until(&mut cx, window, "the name saved elsewhere", |cx| cx.update(|cx| name.read(cx).value() == "Max"));

	cx.update_window(window, |_, window, cx| name.update(cx, |input, cx| input.select_all(window, cx))).unwrap();
	chat_changed();
	drain_live(&mut cx);
	assert_eq!(cx.update(|cx| name.read(cx).selected_range()), 0..3, "a chat's change dropped the selection");

	cx.update_window(window, |_, window, cx| name.update(cx, |input, cx| input.set_value("Max ", window, cx))).unwrap();
	chat_changed();
	drain_live(&mut cx);
	assert_eq!(cx.update(|cx| name.read(cx).value().to_string()), "Max ", "a chat's change took the space just typed");
}

/// Shows Settings, Teacher and gives the field of the teacher's name.
fn teacher_name_field(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Entity<InputState> {
	cx.update(|cx| {
		let page = frame.read(cx).settings().clone();
		page.update(cx, |page, cx| page.select_section(SettingsSection::Teacher, cx));
		page.read(cx).teacher.read(cx).name_input.clone()
	})
}

/// A teacher's name still in its field is kept when the app quits or its window closes.
#[test]
fn quitting_or_closing_the_window_saves_the_teachers_name_being_typed() {
	for close in [false, true] {
		let (_scratch, app) = silent_scratch_app();
		let (mut cx, window, frame) = open_live(app.clone(), 1200., Place::Settings);
		let name = teacher_name_field(&mut cx, &frame);
		cx.update_window(window, |_, window, cx| name.update(cx, |input, cx| input.set_value("Quigley", window, cx))).unwrap();
		close_or_quit(&mut cx, window, close);
		assert_eq!(gs_services::app::teacher_name(&app), "Quigley", "the name typed last was lost (window closed: {close})");
	}
}

/// The start command editor holds one agent's command: it closes when another agent is picked, and
/// a save asked for before it closed is kept for the agent it was opened for.
#[test]
fn a_start_command_is_never_saved_for_another_agent() {
	let (dir, app) = temp_app("command");
	let mut cx = headless::context();
	cx.allow_parking();
	let (window, harness) = headless::open(&mut cx, size(px(1200.), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(Some(app.clone()), window, cx)));
	let teacher = cx.update(|cx| harness.read(cx).teacher.clone());
	for save in [false, true] {
		cx.update_window(window, |_, window, cx| {
			let setup = teacher.read(cx).agent_setup.clone();
			setup.update(cx, |s, cx| s.set_fixture(Some(ready_health()), Some(sample_folder()), None, cx));
			teacher.update(cx, |t, cx| t.set_command_editor_open(true, "claude --verbose", window, cx));
		})
		.unwrap();
		cx.run_until_parked();
		assert_eq!(cx.update(|cx| teacher.read(cx).changing_command), Some(FolderAgent::Claude));
		cx.update(|cx| {
			if save {
				teacher.update(cx, |t, cx| t.save_command(None, cx));
			}
			let setup = teacher.read(cx).agent_setup.clone();
			setup.update(cx, |s, cx| s.set_fixture(Some(AgentHealthView { agent: FolderAgent::Codex, ..ready_health() }), Some(sample_folder()), None, cx));
		});
		cx.run_until_parked();
		assert_eq!(cx.update(|cx| teacher.read(cx).changing_command), None, "the editor of Claude's command stayed open for Codex");
	}
	wait_until(&mut cx, window, "the start command to be saved", |cx| cx.update(|cx| !teacher.read(cx).busy));
	let folder = read_agent_folder(&app);
	assert_eq!((folder.start_command(FolderAgent::Claude), folder.start_command(FolderAgent::Codex)), (Some("claude --verbose"), None));
	let _ = std::fs::remove_dir_all(&dir);
}

/// Opening Settings looks the Tavily key up, which can take seconds: an answer that lands after the
/// key was removed must not show the key again.
#[test]
fn a_removed_search_key_stays_gone_when_an_earlier_lookup_lands() {
	let (dir, app) = temp_app("search-key");
	let mut cx = headless::context();
	cx.allow_parking();
	let (window, harness) = headless::open(&mut cx, size(px(1200.), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(Some(app.clone()), window, cx)));
	let teaching = cx.update(|cx| harness.read(cx).teaching.clone());
	let (settings, segments, notes, old) = sample_teaching_fixture();
	let lookup = cx.update(|cx| {
		teaching.update(cx, |t, cx| {
			t.set_fixture(settings, segments, notes, old.clone(), cx);
			t.remove_tavily(cx);
			t.search_gen
		})
	});
	wait_until(&mut cx, window, "the search key to be removed", |cx| cx.update(|cx| !teaching.read(cx).checking_key));
	cx.update(|cx| teaching.update(cx, |t, cx| t.land_web_search(lookup, Ok(old), cx)));
	let shown = cx.update(|cx| teaching.read(cx).web_search.ready().map(|view| view.key_end.clone()));
	assert_eq!(shown, Some(None), "the removed key came back");
	let _ = std::fs::remove_dir_all(&dir);
}

/// The search key's check waits for Tavily, so the teaching choices still save meanwhile. The check
/// can't be called back, so the key's editor stays, its Cancel locked, until the check ends.
#[test]
fn a_running_key_check_locks_only_the_keys_own_controls() {
	let (dir, app) = temp_app("key-check");
	let mut cx = headless::context();
	cx.allow_parking();
	let (window, harness) = headless::open(&mut cx, size(px(1200.), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(Some(app.clone()), window, cx)));
	show_teacher(&mut cx, window, &harness, sample_teaching_fixture());
	let teaching = cx.update(|cx| harness.read(cx).teaching.clone());
	// A blank key is refused without asking Tavily, and its answer lands only after this update.
	cx.update_window(window, |_, window, cx| {
		teaching.update(cx, |t, cx| {
			t.changing_tavily = true;
			t.save_tavily(window, cx);
			t.toggle_graph_enabled(false, cx);
			assert!(t.escape(window, cx) && t.changing_tavily, "Escape closed the editor of a key that is still being checked");
		});
	})
	.unwrap();
	wait_until(&mut cx, window, "the key check and the switch's save to end", |cx| cx.update(|cx| !teaching.read(cx).checking_key && !teaching.read(cx).busy));
	cx.update(|cx| {
		let t = teaching.read(cx);
		assert_eq!(t.settings.ready().map(|view| view.graph_enabled), Some(false), "the switch did nothing during the check");
		assert!(t.tavily_error.is_some(), "the check's answer was dropped");
	});
	for checking in [true, false] {
		cx.update(|cx| {
			teaching.update(cx, |t, cx| {
				t.checking_key = checking;
				cx.notify();
			});
		});
		settle(&mut cx, window);
		assert_eq!(locked(&mut cx, window, ctl("settings-teaching", "tavily-cancel")), checking, "Cancel with a check running: {checking}");
	}
	let closed = cx.update_window(window, |_, window, cx| teaching.update(cx, |t, cx| t.escape(window, cx) && !t.changing_tavily)).unwrap();
	assert!(closed, "Escape closes the editor once the check ended");
	let _ = std::fs::remove_dir_all(&dir);
}

/// Opening another rule keeps the words typed in the first one and closes a field with nothing new
/// in it. Esc closes one field at a time: the one typed in, else the last opened.
#[test]
fn opening_another_rule_keeps_the_words_typed_in_the_first() {
	const FIRST: (&str, &str) = ("facts", "Always cite the textbook section or lecture page when verifying a theorem.");
	const SECOND: (&str, &str) = ("facts", "Show exact counterexamples before stating the general condition.");
	const THIRD: (&str, &str) = ("voice", "Keep explanations under four sentences unless I ask for more.");
	let mut cx = headless::context();
	let (window, harness) = headless::open(&mut cx, size(px(1200.), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(None, window, cx)));
	show_teacher(&mut cx, window, &harness, sample_teaching_fixture());
	let teaching = cx.update(|cx| harness.read(cx).teaching.clone());
	let open = |cx: &mut HeadlessAppContext, (area_id, rule): (&'static str, &str)| {
		cx.update_window(window, |_, window, cx| teaching.update(cx, |t, cx| t.begin_edit_rule(area_id, rule.to_owned(), window, cx))).unwrap();
		settle(cx, window);
	};
	let words = |cx: &mut HeadlessAppContext| {
		cx.update(|cx| [FIRST, SECOND, THIRD].map(|(area_id, rule)| teaching.read(cx).rule_edit(area_id, rule).map(|input| input.read(cx).value().to_string())))
	};
	let typed = || Some("Always cite the page.".to_owned());

	open(&mut cx, FIRST);
	cx.update_window(window, |_, window, cx| {
		let input = teaching.read(cx).rule_edit(FIRST.0, FIRST.1).cloned().expect("the first rule opened");
		input.update(cx, |input, cx| {
			input.focus(window, cx);
			input.set_value("Always cite the page.", window, cx);
		});
	})
	.unwrap();
	open(&mut cx, SECOND);
	assert_eq!(words(&mut cx), [typed(), Some(SECOND.1.to_owned()), None], "opening the second rule dropped the first one's words");
	open(&mut cx, THIRD);
	assert_eq!(words(&mut cx), [typed(), None, Some(THIRD.1.to_owned())], "a field with nothing new in it stayed open");
	// The card lists the voice rule first, then the two on facts.
	for (thing, drawn) in [("rule-save-0", true), ("rule-save-1", true), ("rule-save-2", false)] {
		assert_eq!(shows(&mut cx, window, ctl("settings-teaching", thing)), drawn, "{thing}");
	}

	let escape = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, cx| teaching.update(cx, |t, cx| t.escape(window, cx))).unwrap();
	assert!(escape(&mut cx));
	assert_eq!(words(&mut cx), [None, None, Some(THIRD.1.to_owned())], "Esc did not close the field typed in, alone");
	assert!(escape(&mut cx));
	assert_eq!(words(&mut cx), [None, None, None], "Esc did not close the last opened field");
}

/// A rule too long to save, typed new or over a saved one, is refused and never cut: its words stay
/// in the field, and the card says why.
#[test]
fn a_rule_too_long_is_refused_with_its_words_kept() {
	const SAVED: (&str, &str) = ("voice", "Keep explanations under four sentences unless I ask for more.");
	let mut cx = headless::context();
	let (window, harness) = headless::open(&mut cx, size(px(1200.), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(None, window, cx)));
	show_teacher(&mut cx, window, &harness, sample_teaching_fixture());
	settle(&mut cx, window);
	let teaching = cx.update(|cx| harness.read(cx).teaching.clone());
	let long = "a".repeat(RULE_MAX_CHARS + 1);
	let rules = |cx: &mut HeadlessAppContext| cx.update(|cx| teaching.read(cx).settings.ready().map(TeachingSettingsView::rules));
	let before = rules(&mut cx);
	for over_saved in [false, true] {
		let words = cx
			.update_window(window, |_, window, cx| {
				teaching.update(cx, |t, cx| {
					if over_saved {
						t.begin_edit_rule(SAVED.0, SAVED.1.to_owned(), window, cx);
					}
					t.error = None;
					let open = if over_saved { t.rule_edit(SAVED.0, SAVED.1).cloned() } else { Some(t.rule_input.clone()) };
					let input = open.expect("the saved rule opened");
					input.update(cx, |input, cx| input.set_value(long.clone(), window, cx));
					if over_saved {
						t.save_edit_rule(SAVED.0, SAVED.1, cx);
					} else {
						t.add_rule(window, cx);
					}
					let still_open = !over_saved || t.rule_edit(SAVED.0, SAVED.1).is_some();
					still_open.then(|| input.read(cx).value().to_string())
				})
			})
			.unwrap();
		settle(&mut cx, window);
		assert_eq!(words, Some(long.clone()), "over a saved rule {over_saved}: the words were cut or lost");
		assert_eq!(cx.update(|cx| teaching.read(cx).error_on(TeachingCard::Rules)), Some(rule_length_line().into()), "over a saved rule {over_saved}: nothing said why");
		assert_eq!(rules(&mut cx), before, "over a saved rule {over_saved}: a rule was saved");
		assert!(shows(&mut cx, window, "txt:settings-teaching:rules-error".into()), "over a saved rule {over_saved}: the card does not show the line");
	}
}

/// Whether the control `id` is off.
pub(super) fn locked(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.find(id).disabled()).unwrap() == Some(true)
}

/// A folder chosen while another change runs is not taken, and the page says so until it is read.
#[test]
fn a_folder_picked_while_something_runs_says_to_pick_it_again() {
	let mut cx = headless::context();
	let (window, harness) = headless::open(&mut cx, size(px(1200.), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(None, window, cx)));
	let (installed, listed) = sample_plugins_fixture();
	let (plugins, teacher) = cx.update(|cx| (harness.read(cx).plugins.clone(), harness.read(cx).teacher.clone()));
	cx.update(|cx| {
		teacher.update(cx, |page, cx| {
			page.busy = true;
			page.land_picked_folder("/Users/learner/Other".to_owned(), cx);
			assert_eq!(page.error.as_deref(), Some(PICK_AGAIN));
		});
		plugins.update(cx, |page, cx| {
			page.set_fixture(installed.clone(), listed.clone(), None, true, false, cx);
			page.installing = Some("memes".to_owned());
			page.land_picked_folder("/Users/learner/my-plugin".to_owned(), cx);
			assert_eq!(page.sheet_error().as_deref(), Some(PICK_AGAIN));
			page.land_install(Ok(InstalledPluginRecord { id: "memes".to_owned(), ..installed[1].clone() }), cx);
			assert_eq!((page.show_add, page.sheet_error().as_deref()), (true, Some(PICK_AGAIN)), "the plugin that landed took the line away");
			page.installing = Some("pomodoro".to_owned());
			page.land_install(Err("Couldn't download the plugin.".to_owned()), cx);
			assert_eq!(page.sheet_error().as_deref(), Some("Couldn't download the plugin."), "the old line hides why the download failed");
		});
	});
	settle(&mut cx, window);

	cx.update(|cx| {
		harness.update(cx, |h, _| h.tab = Tab::Plugins);
		plugins.update(cx, |page, cx| {
			page.set_fixture(Vec::new(), listed, None, false, false, cx);
			page.installing = Some("memes".to_owned());
			page.land_picked_folder("/Users/learner/my-plugin".to_owned(), cx);
		});
	});
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, "txt:settings-plugins:empty-error".into()), "with no plugin yet, nothing says to pick the folder again");
}

/// The question about removing a plugin comes up where its key stood, so the second press of a
/// double-click never answers it.
#[test]
fn a_double_click_on_remove_does_not_answer_its_question() {
	let (_scratch, app) = silent_scratch_app();
	let mut cx = headless::context();
	cx.allow_parking();
	let (window, harness) = headless::open(&mut cx, size(px(1200.), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(Some(app), window, cx)));
	let (installed, listed) = sample_plugins_fixture();
	let plugins = cx.update(|cx| {
		harness.update(cx, |h, cx| {
			h.tab = Tab::Plugins;
			h.plugins.update(cx, |p, cx| p.set_fixture(installed, listed, Some("flashcards"), false, true, cx));
			cx.notify();
			h.plugins.clone()
		})
	});
	settle(&mut cx, window);
	press_counted(&mut cx, window, &ctl("settings-plugins", "remove-confirm"), 2);
	assert!(cx.update(|cx| plugins.read(cx).asking_remove && plugins.read(cx).busy.is_none() && plugins.read(cx).error.is_none()), "the double-click answered the question");
	drain_live(&mut cx);
}

/// A download lands on whatever the learner opened meanwhile: the question about removing one
/// plugin stays about that plugin, and the download's failure waits for the Add sheet.
#[test]
fn a_landing_plugin_leaves_another_plugins_sheet_alone() {
	let mut cx = headless::context();
	let (window, harness) = headless::open(&mut cx, size(px(1200.), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(None, window, cx)));
	let (installed, listed) = sample_plugins_fixture();
	let plugins = cx.update(|cx| {
		harness.update(cx, |h, cx| {
			h.tab = Tab::Plugins;
			cx.notify();
			h.plugins.clone()
		})
	});
	let start = |cx: &mut HeadlessAppContext, add: bool, asking: bool, installing: &str| {
		cx.update(|cx| {
			plugins.update(cx, |p, cx| {
				p.set_fixture(installed.clone(), listed.clone(), Some("flashcards"), add, asking, cx);
				p.installing = Some(installing.to_owned());
			});
		});
		settle(cx, window);
	};
	let memes = InstalledPluginRecord { id: "memes".to_owned(), ..installed[1].clone() };

	start(&mut cx, false, true, "memes");
	assert!(!locked(&mut cx, window, ctl("settings-plugins", "remove-confirm")), "Remove is locked while another plugin downloads");
	cx.update(|cx| {
		plugins.update(cx, |p, cx| {
			p.land_install(Ok(memes.clone()), cx);
			assert_eq!((p.picked_id.as_deref(), p.asking_remove), (Some("flashcards"), true), "the question moved to the plugin that landed");
		});
	});

	start(&mut cx, false, false, "memes");
	cx.update(|cx| {
		plugins.update(cx, |p, cx| {
			p.land_install(Err("Couldn't download the plugin.".to_owned()), cx);
			assert_eq!(p.sheet_error(), None, "another plugin's sheet shows the failure");
			p.pick_plugin("latex-export".to_owned(), cx);
			p.open_add(cx);
			assert!(p.sheet_error().is_some(), "the Add sheet never shows the failure");
			p.pick_plugin("flashcards".to_owned(), cx);
			p.open_add(cx);
			assert_eq!(p.sheet_error(), None, "a failure already seen came back");
		});
	});

	start(&mut cx, true, false, "memes");
	cx.update(|cx| {
		plugins.update(cx, |p, cx| {
			p.land_install(Ok(memes), cx);
			assert_eq!((p.picked_id.as_deref(), p.show_add), (Some("memes"), false), "the open Add sheet shows the plugin it added");
		});
	});

	// An update that lands would put a plugin removed meanwhile back.
	start(&mut cx, false, false, "flashcards");
	assert!(locked(&mut cx, window, ctl("settings-plugins", "remove-plugin")), "a plugin can be removed while it updates");
}

/// An update can change a setting's limits and its value, so its box is made again from the plugin
/// that landed: it shows the new value, and Return checks against the new limits.
#[test]
fn an_updated_plugins_box_takes_the_new_value_and_limits() {
	use gpui_kit::component::input::InputEvent;

	let mut cx = headless::context();
	let (window, harness) = headless::open(&mut cx, size(px(1200.), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(None, window, cx)));
	let (installed, listed) = sample_plugins_fixture();
	let mut updated = installed[0].clone();
	let InstalledPluginState::Loaded(loaded) = &mut updated.state else { panic!("expected loaded plugin") };
	loaded.values.insert("daily_cap".to_owned(), Json::from(30.0));
	for spec in loaded.settings.iter_mut().filter(|spec| spec.key == "daily_cap") {
		spec.kind = PluginSettingKind::Number { min: Some(5.0), max: Some(500.0) };
	}
	let plugins = cx.update(|cx| {
		harness.update(cx, |h, cx| {
			h.tab = Tab::Plugins;
			cx.notify();
			h.plugins.clone()
		})
	});
	cx.update(|cx| plugins.update(cx, |p, cx| p.set_fixture(installed, listed, Some("flashcards"), false, false, cx)));
	settle(&mut cx, window);
	let field = |cx: &mut HeadlessAppContext| cx.update(|cx| plugins.read(cx).text_inputs[&("flashcards".to_owned(), "daily_cap".to_owned())].clone());
	let before = field(&mut cx);
	assert_eq!(cx.update(|cx| before.read(cx).value().to_string()), "25");

	cx.update(|cx| {
		plugins.update(cx, |p, cx| {
			p.installing = Some("flashcards".to_owned());
			p.land_install(Ok(updated), cx);
		});
	});
	settle(&mut cx, window);
	let after = field(&mut cx);
	assert_eq!(cx.update(|cx| after.read(cx).value().to_string()), "30", "the box keeps the value from before the update");
	cx.update_window(window, |_, window, cx| {
		after.update(cx, |input, cx| {
			input.set_value("400", window, cx);
			cx.emit(InputEvent::PressEnter { secondary: false, shift: false });
		});
	})
	.unwrap();
	assert_eq!(cx.update(|cx| plugins.read(cx).error.clone()), None, "Return refused a value the update allows");
}

fn exercise_live_teacher(cx: &mut HeadlessAppContext, window: AnyWindowHandle, harness: &Entity<SettingsHarness>, app: &Arc<gs_services::App>, dir: &std::path::Path) {
	// Teacher stays idle at app launch until Settings > Teacher is opened.
	cx.update(|cx| {
		let teacher = harness.read(cx).teacher.clone();
		assert!(teacher.read(cx).agent_setup.read(cx).health.is_none(), "teacher agent setup stays idle until opened");
		teacher.update(cx, |t, cx| t.set_active(true, cx));
	});
	drain_live(cx);
	let folder_path = dir.join("agent-folder").to_string_lossy().into_owned();
	cx.update_window(window, |_, window, cx| {
		let teacher = harness.read(cx).teacher.clone();
		teacher.update(cx, |t, cx| t.change_folder(folder_path.clone(), cx));
		let name_input = teacher.read(cx).name_input.clone();
		name_input.update(cx, |input, cx| input.set_value("Ada".to_owned(), window, cx));
	})
	.unwrap();
	drain_live(cx);
	cx.update_window(window, |_, window, cx| {
		let teacher = harness.read(cx).teacher.clone();
		teacher.update(cx, |t, cx| t.save_name(window, cx));
	})
	.unwrap();
	drain_live(cx);
	cx.update(|cx| assert_eq!(harness.read(cx).teacher.read(cx).teacher_name.as_ref(), "Ada"));
	cx.update_window(window, |_, window, cx| {
		let teacher = harness.read(cx).teacher.clone();
		teacher.update(cx, |t, cx| {
			t.open_command_editor(window, cx);
			t.save_command(Some("claude --verbose".to_owned()), cx);
		});
	})
	.unwrap();
	drain_live(cx);
	cx.update(|cx| {
		let setup = harness.read(cx).teacher.read(cx).agent_setup.read(cx);
		let agent = setup.current_agent();
		assert_eq!(setup.folder.as_ref().and_then(|f| f.start_command(agent)), Some("claude --verbose"));
	});
	// Emitting EventKind::AgentHealth with empty `{}` payload re-reads live health without wiping checks.
	app.events.emit(gs_base::events::EventKind::AgentHealth, json!({}));
	drain_live(cx);
	cx.update(|cx| {
		let setup = harness.read(cx).teacher.read(cx).agent_setup.read(cx);
		assert!(setup.health.as_ref().is_some_and(|h| !h.checks.is_empty()), "AgentHealth refresh must keep live checks");
	});
	// What a sign-in that did not start said is over once the check passes, and another error stays.
	for (failed, left) in [(true, None), (false, Some("The link did not open."))] {
		cx.update(|cx| {
			let setup = harness.read(cx).teacher.read(cx).agent_setup.clone();
			setup.update(cx, |setup, _| {
				let passed = AgentHealthView { failing: None, ..setup.health.clone().unwrap() };
				let signed_out = AgentFailure { check: "loggedIn".to_owned(), problem: "signedOut".to_owned(), reason: None, needs: None, link: None };
				setup.health = Some(AgentHealthView { failing: failed.then_some(signed_out), ..passed.clone() });
				setup.error = Some("The link did not open.".into());
				setup.take_health(passed);
				assert_eq!(setup.error.as_deref(), left);
			});
		});
	}
}

fn exercise_live_teaching(cx: &mut HeadlessAppContext, window: AnyWindowHandle, harness: &Entity<SettingsHarness>, app: &Arc<gs_services::App>) {
	// The teaching cards do not eagerly hit disk or Tavily at app launch; reload runs when the tab opens.
	cx.update(|cx| {
		let teaching = harness.read(cx).teaching.clone();
		assert!(teaching.read(cx).settings.ready().is_none(), "teaching stays idle until opened");
		teaching.update(cx, |p, cx| p.reload_local(cx));
	});
	drain_live(cx);
	cx.update_window(window, |_, window, cx| {
		let teaching = harness.read(cx).teaching.clone();
		teaching.update(cx, |p, cx| p.toggle_web_search(false, cx));
		let rule_input = teaching.read(cx).rule_input.clone();
		rule_input.update(cx, |i, cx| i.set_value("Always prove base cases first.".to_owned(), window, cx));
	})
	.unwrap();
	drain_live(cx);
	cx.update_window(window, |_, window, cx| {
		let teaching = harness.read(cx).teaching.clone();
		teaching.update(cx, |p, cx| p.add_rule(window, cx));
	})
	.unwrap();
	drain_live(cx);
	cx.update(|cx| {
		let view = harness.read(cx).teaching.read(cx).settings.ready().expect("teaching settings ready");
		assert!(!view.tool_on("research"));
		assert_eq!(view.rules(), vec![("teaching", "Always prove base cases first.".to_owned())]);
		assert!(view.own_tools_on(), "own skills and tools default on");
	});
	// Own skills and tools round-trips through settings.json (on, off, on).
	for on in [false, true] {
		cx.update(|cx| harness.read(cx).teaching.clone().update(cx, |p, cx| p.toggle_own_tools(on, cx)));
		drain_live(cx);
		cx.update(|cx| assert_eq!(harness.read(cx).teaching.read(cx).settings.ready().map(TeachingSettingsView::own_tools_on), Some(on)));
		assert_eq!(app.stores.settings.read_settings().unwrap().unwrap()["agent"]["useOwnTools"].as_bool(), Some(on));
	}
	cx.update_window(window, |_, window, cx| {
		let teaching = harness.read(cx).teaching.clone();
		teaching.update(cx, |p, cx| p.save_tavily(window, cx));
	})
	.unwrap();
	drain_live(cx);
	cx.update(|cx| assert!(harness.read(cx).teaching.read(cx).tavily_error.is_some(), "blank Tavily key must surface error"));

	// Prompt override save + reset round-trip
	cx.update_window(window, |_, window, cx| {
		let teaching = harness.read(cx).teaching.clone();
		teaching.update(cx, |p, cx| {
			p.open_instructions(window, cx);
			p.instructions_input.update(cx, |i, cx| i.set_value("Custom concise voice instructions.".to_owned(), window, cx));
			p.save_active_part(cx);
		});
	})
	.unwrap();
	drain_live(cx);
	cx.update_window(window, |_, window, cx| {
		let teaching = harness.read(cx).teaching.clone();
		let active = teaching.read(cx).active_part.clone();
		if !active.is_empty() {
			let segs = teaching.read(cx).segments.ready().expect("segments loaded");
			let saved = segs.iter().find(|s| s.path == active).and_then(|s| s.override_text.as_deref());
			assert_eq!(saved, Some("Custom concise voice instructions."));
			teaching.update(cx, |p, cx| p.reset_active_part(window, cx));
		}
	})
	.unwrap();
	drain_live(cx);
	reset_a_part_only_older_lessons_read(cx, window, harness, app);

	// Remembered note delete round-trip
	let created = app.stores.agent_notes.add_agent_note("Likes geometric intuition first.", None).unwrap();
	let note_id = created["id"].str_or_empty().to_owned();
	cx.update_window(window, |_, _, cx| {
		let teaching = harness.read(cx).teaching.clone();
		teaching.update(cx, |p, cx| p.confirm_delete_note(note_id.clone(), cx));
	})
	.unwrap();
	drain_live(cx);
	cx.update(|cx| assert!(harness.read(cx).teaching.read(cx).notes.ready().is_some_and(Vec::is_empty)));
}

/// Once reset, such a part leaves the list, so the editor goes to the first part and its text.
fn reset_a_part_only_older_lessons_read(cx: &mut HeadlessAppContext, window: AnyWindowHandle, harness: &Entity<SettingsHarness>, app: &gs_services::App) {
	const PART: &str = "teacher/10-planning.md";
	save_prompt_override(app, PART, "Plan three steps.").unwrap();
	let teaching = cx.update(|cx| harness.read(cx).teaching.clone());
	cx.update_window(window, |_, window, cx| {
		teaching.update(cx, |p, cx| {
			p.segments = Read::Ready(read_prompt_segments(app));
			p.open_instructions(window, cx);
			p.switch_part(PART.to_owned(), window, cx);
			assert_eq!(p.instructions_input.read(cx).value().to_string(), "Plan three steps.");
			p.reset_active_part(window, cx);
		});
	})
	.unwrap();
	drain_live(cx);
	cx.update(|cx| {
		let page = teaching.read(cx);
		let segs = page.segments.ready().expect("segments loaded");
		assert!(segs.iter().all(|s| s.path != PART), "no new lesson reads it");
		let shown = segs.iter().find(|s| s.path == page.active_part).expect("the open part is on the list");
		assert_eq!(page.instructions_input.read(cx).value().to_string(), shown.source_text);
	});
}

fn exercise_live_plugins(cx: &mut HeadlessAppContext, window: AnyWindowHandle, harness: &Entity<SettingsHarness>, dir: &std::path::Path) {
	cx.update(|cx| {
		let plugins = harness.read(cx).plugins.clone();
		assert!(plugins.read(cx).plugins.ready().is_none(), "plugins stays idle until opened");
		plugins.update(cx, |p, cx| p.reload_installed(cx));
	});
	drain_live(cx);
	let plugin_src = dir.join("demo-plugin");
	std::fs::create_dir_all(&plugin_src).unwrap();
	gs_base::fsx::write_text_atomic(&plugin_src.join("index.html"), "<!doctype html><p>Cards</p>").unwrap();
	gs_base::fsx::write_text_atomic(
		&plugin_src.join("manifest.json"),
		r#"{"id":"demo-cards","name":"Demo Cards","version":"1.0.0","description":"Practice cards","author":"Test","entry":"index.html","space":{"label":"Cards"},"settings":[{"key":"auto","label":"Auto","kind":"toggle","default":true}]}"#,
	)
	.unwrap();
	cx.update_window(window, |_, _, cx| {
		let plugins = harness.read(cx).plugins.clone();
		plugins.update(cx, |p, cx| p.install_folder(plugin_src.to_string_lossy().into_owned(), cx));
	})
	.unwrap();
	drain_live(cx);
	cx.update(|cx| assert_eq!(harness.read(cx).plugins.read(cx).current_plugin().map(|x| x.id.as_str()), Some("demo-cards")));
	cx.update_window(window, |_, _, cx| {
		let plugins = harness.read(cx).plugins.clone();
		plugins.update(cx, |p, cx| {
			// An install still running does not hold up another plugin's setting. This one fails.
			p.install_folder("no-such-folder".to_owned(), cx);
			p.set_setting_value("demo-cards".to_owned(), "auto".to_owned(), Json::Bool(false), cx);
		});
	})
	.unwrap();
	drain_live(cx);
	cx.update(|cx| {
		assert_eq!(harness.read(cx).plugins.read(cx).installing, None, "the setting's save dropped the running install");
		let cur = harness.read(cx).plugins.read(cx).current_plugin().expect("installed plugin");
		let InstalledPluginState::Loaded(loaded) = &cur.state else { panic!("expected loaded plugin") };
		assert_eq!(loaded.values.get("auto"), Some(&Json::Bool(false)));
	});
	// Reject non-finite numeric input (`NaN`) before saving.
	cx.update_window(window, |_, window, cx| {
		let plugins = harness.read(cx).plugins.clone();
		let kind = PluginSettingKind::Number { min: Some(1.0), max: Some(10.0) };
		let _ = plugins.update(cx, |p, cx| p.ensure_text_input("demo-cards", "limit", kind.clone(), "NaN".to_owned(), window, cx));
		plugins.update(cx, |p, cx| p.save_field_setting("demo-cards".to_owned(), "limit".to_owned(), kind, cx));
	})
	.unwrap();
	cx.update(|cx| assert!(harness.read(cx).plugins.read(cx).error.is_some(), "NaN must be rejected"));
	cx.update_window(window, |_, _, cx| {
		let plugins = harness.read(cx).plugins.clone();
		plugins.update(cx, |p, cx| p.toggle_enabled("demo-cards".to_owned(), false, cx));
	})
	.unwrap();
	drain_live(cx);
	cx.update(|cx| assert!(harness.read(cx).plugins.read(cx).current_plugin().is_some_and(InstalledPluginRecord::is_disabled)));
	cx.update_window(window, |_, _, cx| {
		let plugins = harness.read(cx).plugins.clone();
		plugins.update(cx, |p, cx| p.confirm_remove("demo-cards".to_owned(), cx));
	})
	.unwrap();
	drain_live(cx);
	cx.update(|cx| assert!(harness.read(cx).plugins.read(cx).plugins.ready().is_some_and(Vec::is_empty)));
}
