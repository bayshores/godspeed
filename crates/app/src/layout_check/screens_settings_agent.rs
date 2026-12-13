//! Layout gate screens, 4-width geometric checks, 1500x900 dark Quiet screenshots, and live
//! `gs_services::App` integration tests for the agent card, Settings → Teacher, Teaching, and Plugins.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::base::Selectable as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyElement, AnyWindowHandle, Context, Entity, HeadlessAppContext, Render, TestSupportExt as _, Window, div, px, size};
use gs_base::config::Paths;
use gs_base::ids;
use gs_core::spaces::agent_folder::FolderAgent;
use gs_json::{Json, json};

use super::rules::{self, Found};
use super::{HEIGHT, WIDTHS, frames_asked_at_rest, settle};
use crate::headless;
use crate::kit::agent_card::{AgentSetupState, draw_agent_compact};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::settings_plugins as plugins_kit;
use crate::kit::settings_teacher as teacher_kit;
use crate::kit::settings_teaching as teaching_kit;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::os::terminal_command::CommandState;
use crate::pages::settings_plugins::SettingsPluginsPage;
use crate::pages::settings_teacher::SettingsTeacherPage;
use crate::pages::settings_teaching::SettingsTeachingPage;
use crate::records::feed::tests::RUNTIME;
use crate::records::settings_agent::{
	AgentCheckRow, AgentFailure, AgentFolderView, AgentHealthView, AgentLoginState, AgentUpdateState, PromptSegmentRecord, RememberedNoteRecord,
	SpaceRulesRecord, TeachingSettingsView, WebSearchRecord,
};
use crate::records::settings_plugins::{InstalledPluginRecord, InstalledPluginState, ListedPluginRecord, LoadedPlugin, PluginSettingKind, PluginSettingSpec, PluginSourceRecord};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
	Teacher,
	Teaching,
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
		let teaching = cx.new(|cx| SettingsTeachingPage::new(app.clone(), window, cx));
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
			Tab::Teacher => teacher_kit::draw(&self.teacher, room, window, cx),
			Tab::Teaching => teaching_kit::draw(&self.teaching, room, window, cx),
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
		("Teaching", active == Tab::Teaching),
		("Plugins", active == Tab::Plugins),
		("Teacher", active == Tab::Teacher),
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
			"tools": { "research": true, "demo": true, "visual": true, "pdf": true, "explain": false },
			"graphTools": { "enabled": true },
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
			(
				("spc_sys".to_owned(), "Use realistic latency and throughput numbers.".to_owned()),
				"2026-11-25T10:15:00Z".to_owned(),
			),
		]),
		space_rules: vec![
			SpaceRulesRecord {
				space_id: "spc_sys".to_owned(),
				name: "System Design".to_owned(),
				color_index: 1,
				rules: vec![
					"Use realistic latency and throughput numbers.".to_owned(),
					"Ask me to sketch bottlenecks before naming a pattern.".to_owned(),
				],
			},
			SpaceRulesRecord {
				space_id: "spc_py".to_owned(),
				name: "Python".to_owned(),
				color_index: 2,
				rules: vec!["Prefer standard-library examples over third-party packages.".to_owned()],
			},
		],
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
		check_teaching_and_plugins(&mut cx, window, &harness, width);
	}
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
	settings.agent_raw = json!({
		"tools": { "research": true, "demo": true, "visual": true, "pdf": true, "explain": false },
		"graphTools": { "enabled": true },
		"rules": { "voice": long }
	});
	settings.saved_rule_times.insert(("voice".to_owned(), long[0].to_owned()), "2026-11-24T15:30:00Z".to_owned());
	settings.saved_rule_times.insert(("voice".to_owned(), long[1].to_owned()), "2026-11-24T15:30:00Z".to_owned());
	settings.space_rules[0].rules = long.iter().map(|r| (*r).to_owned()).collect();
	settings.saved_rule_times.insert(("spc_sys".to_owned(), long[0].to_owned()), "2026-11-25T10:15:00Z".to_owned());
	settings.saved_rule_times.insert(("spc_sys".to_owned(), long[1].to_owned()), "2026-11-25T10:15:00Z".to_owned());
	let mut width = 720.;
	while width <= 1500. {
		let mut cx = headless::context();
		let (window, harness) = headless::open(&mut cx, size(px(width), px(HEIGHT)), |window, cx| cx.new(|cx| SettingsHarness::new(None, window, cx)));
		cx.update_window(window, |_, _, cx| {
			harness.update(cx, |h, cx| {
				h.tab = Tab::Teaching;
				h.teaching.update(cx, |p, cx| p.set_fixture("voice", settings.clone(), segments.clone(), notes.clone(), search.clone(), cx));
				cx.notify();
			});
		})
		.unwrap();
		check_harness_rules(&mut cx, window, "settings-teaching-long-rules", width);
		if width == 850. {
			headless::save_picture(&mut cx, window, "settings-teaching-long-rules-850");
		}
		cx.update_window(window, |_, _, cx| {
			harness.update(cx, |h, cx| {
				h.teaching.update(cx, |p, cx| {
					p.select_item("space-rules", cx);
					cx.notify();
				});
			});
		})
		.unwrap();
		check_harness_rules(&mut cx, window, "settings-teaching-long-space-rules", width);
		width += 65.;
	}
}

fn check_teacher_and_compact(cx: &mut HeadlessAppContext, window: AnyWindowHandle, harness: &Entity<SettingsHarness>, width: f32) {
	cx.update_window(window, |_, window, cx| {
		harness.update(cx, |h, cx| {
			h.tab = Tab::Teacher;
			let setup = h.teacher.read(cx).agent_setup.clone();
			setup.update(cx, |s, cx| s.set_fixture(Some(ready_health()), Some(sample_folder()), None, cx));
			h.teacher.update(cx, |t, cx| t.set_command_editor_open(false, "", window, cx));
			h.teacher.update(cx, |t, cx| t.set_terminal_command(CommandState::Missing, cx));
			cx.notify();
		});
	})
	.unwrap();
	check_harness_rules(cx, window, "settings-teacher-ready", width);
	if width == 1500. {
		headless::save_picture(cx, window, "settings-teacher-1500");
	}
	check_teacher_has_no_model_or_effort_rows(cx, window, width);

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
	let shows_install = cx.update_window(window, |_, window, _| window.try_find(ctl("settings-teacher", "install-terminal")).is_some()).unwrap();
	assert!(!shows_install, "an installed terminal command shows what to type, not its Install key, at {width}");
	let copy = cx.update_window(window, |_, window, _| (window.try_find(ctl("settings-teacher", "copy-terminal")).map(|key| key.bounds()), window.viewport_size())).unwrap();
	assert!(copy.0.is_some_and(|key| key.right() <= copy.1.width), "the installed command's Copy key shows in the window at {width}: {copy:?}");

	cx.update_window(window, |_, _, cx| {
		harness.update(cx, |h, cx| {
			h.tab = Tab::Compact;
			let mut old_h = ready_health();
			old_h.checks[0].state = "failed".to_owned();
			old_h.failing = Some(AgentFailure { check: "upToDate".to_owned(), problem: "tooOld".to_owned(), reason: None, needs: Some("2.1.0".to_owned()), link: None });
			let failed_update = AgentUpdateState { state: "failed".to_owned(), line: Some("Permission denied".to_owned()), command: "npm install -g @anthropic-ai/claude-code".to_owned() };
			h.compact_agent.update(cx, |s, cx| s.set_fixture(Some(old_h), Some(sample_folder()), Some(failed_update), cx));
			cx.notify();
		});
	})
	.unwrap();
	check_harness_rules(cx, window, "agent-compact-failed-update", width);
}

/// Settings › Teacher keeps agent selection, health checks, teacher name, folder, and start
/// command, while Model and Effort live in Ask and lessons instead.
fn check_teacher_has_no_model_or_effort_rows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, width: f32) {
	let shows = |cx: &mut HeadlessAppContext, id: gpui_kit::ElementId| cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap();
	assert!(shows(cx, ctl("agent", "pick-claude")), "Claude Code switcher shows at {width}");
	assert!(shows(cx, ctl("agent", "pick-codex")), "Codex switcher shows at {width}");
	assert!(shows(cx, ctl("settings-teacher", "name")), "Teacher name shows at {width}");
	assert!(shows(cx, ctl("settings-teacher", "change-folder")), "godspeed folder shows at {width}");
	assert!(shows(cx, ctl("settings-teacher", "own-tools")), "Own skills and tools switch shows at {width}");
	assert!(shows(cx, ctl("settings-teacher", "install-terminal")), "Terminal command's Install shows at {width}");
	assert!(!shows(cx, ctl("agent", "model")), "Settings › Teacher must not show Model at {width}");
	assert!(!shows(cx, ctl("agent", "effort")), "Settings › Teacher must not show Effort at {width}");
}

fn check_teaching_and_plugins(cx: &mut HeadlessAppContext, window: AnyWindowHandle, harness: &Entity<SettingsHarness>, width: f32) {
	let (t_settings, t_segments, t_notes, t_search) = sample_teaching_fixture();
	cx.update_window(window, |_, _, cx| {
		harness.update(cx, |h, cx| {
			h.tab = Tab::Teaching;
			h.teaching.update(cx, |p, cx| p.set_fixture("facts", t_settings.clone(), t_segments.clone(), t_notes.clone(), t_search.clone(), cx));
			cx.notify();
		});
	})
	.unwrap();
	check_harness_rules(cx, window, "settings-teaching-facts", width);
	if width == 1500. {
		headless::save_picture(cx, window, "settings-teaching-1500");
	}

	cx.update_window(window, |_, _, cx| {
		harness.update(cx, |h, cx| {
			h.teaching.update(cx, |p, cx| {
				p.select_item("space-rules", cx);
				cx.notify();
			});
		});
	})
	.unwrap();
	check_harness_rules(cx, window, "settings-teaching-space-rules", width);
	if width == 1500. {
		headless::save_picture(cx, window, "w1b-settings-space-rules-1500");
	}
	cx.update_window(window, |_, _, cx| {
		harness.update(cx, |h, cx| {
			h.teaching.update(cx, |p, cx| {
				p.select_space_filter(Some("spc_sys".to_owned()), cx);
			});
		});
	})
	.unwrap();
	check_harness_rules(cx, window, "settings-teaching-space-rules-filtered", width);

	cx.update_window(window, |_, _, cx| {
		harness.update(cx, |h, cx| {
			h.teaching.update(cx, |p, cx| {
				p.select_item("remembered", cx);
				p.asking_note_delete = Some("note_1".to_owned());
				cx.notify();
			});
		});
	})
	.unwrap();
	check_harness_rules(cx, window, "settings-teaching-remembered", width);

	cx.update_window(window, |_, window, cx| {
		harness.update(cx, |h, cx| {
			h.teaching.update(cx, |p, cx| p.open_instructions("facts", window, cx));
		});
	})
	.unwrap();
	check_harness_rules(cx, window, "settings-teaching-instructions", width);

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
fn live_settings_teacher_teaching_and_plugins_round_trip() {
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
	cx.update_window(window, |_, _, cx| {
		let teacher = harness.read(cx).teacher.clone();
		teacher.update(cx, |t, cx| t.save_command(Some("claude --verbose".to_owned()), cx));
	})
	.unwrap();
	drain_live(cx);
	cx.update(|cx| {
		let setup = harness.read(cx).teacher.read(cx).agent_setup.read(cx);
		let agent = setup.current_agent();
		assert_eq!(setup.folder.as_ref().and_then(|f| f.start_command(agent)), Some("claude --verbose"));
	});
	// Own skills and tools toggle round-trips through settings.json (default on -> off -> on).
	assert!(gs_services::app::agent_use_own_tools(app), "useOwnTools should default on");
	cx.update_window(window, |_, _, cx| {
		let teacher = harness.read(cx).teacher.clone();
		teacher.update(cx, |t, cx| t.toggle_own_tools(false, cx));
	})
	.unwrap();
	drain_live(cx);
	assert!(!gs_services::app::agent_use_own_tools(app), "toggling off should persist useOwnTools=false");
	cx.update_window(window, |_, _, cx| {
		let teacher = harness.read(cx).teacher.clone();
		teacher.update(cx, |t, cx| t.toggle_own_tools(true, cx));
	})
	.unwrap();
	drain_live(cx);
	assert!(gs_services::app::agent_use_own_tools(app), "toggling back on should persist useOwnTools=true");

	// Emitting EventKind::AgentHealth with empty `{}` payload re-reads live health without wiping checks.
	app.events.emit(gs_base::events::EventKind::AgentHealth, json!({}));
	drain_live(cx);
	cx.update(|cx| {
		let setup = harness.read(cx).teacher.read(cx).agent_setup.read(cx);
		assert!(setup.health.as_ref().is_some_and(|h| !h.checks.is_empty()), "AgentHealth refresh must keep live checks");
	});
}

fn exercise_live_teaching(cx: &mut HeadlessAppContext, window: AnyWindowHandle, harness: &Entity<SettingsHarness>, app: &Arc<gs_services::App>) {
	// Teaching does not eagerly hit disk/Tavily at app launch; reload runs when the tab opens.
	cx.update(|cx| {
		let teaching = harness.read(cx).teaching.clone();
		assert!(teaching.read(cx).settings.ready().is_none(), "teaching stays idle until opened");
		teaching.update(cx, |p, cx| p.reload_local(cx));
	});
	drain_live(cx);
	cx.update_window(window, |_, window, cx| {
		let teaching = harness.read(cx).teaching.clone();
		teaching.update(cx, |p, cx| p.toggle_tool("demo", false, cx));
		let rule_input = teaching.read(cx).rule_input.clone();
		rule_input.update(cx, |i, cx| i.set_value("Always prove base cases first.".to_owned(), window, cx));
	})
	.unwrap();
	drain_live(cx);
	cx.update_window(window, |_, window, cx| {
		let teaching = harness.read(cx).teaching.clone();
		teaching.update(cx, |p, cx| p.add_rule("voice", window, cx));
	})
	.unwrap();
	drain_live(cx);
	cx.update(|cx| {
		let view = harness.read(cx).teaching.read(cx).settings.ready().expect("teaching settings ready");
		assert!(!view.tool_on("demo"));
		assert_eq!(view.rules_for("voice"), vec!["Always prove base cases first.".to_owned()]);
	});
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
			p.open_instructions("voice", window, cx);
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
		plugins.update(cx, |p, cx| p.set_setting_value("demo-cards".to_owned(), "auto".to_owned(), Json::Bool(false), cx));
	})
	.unwrap();
	drain_live(cx);
	cx.update(|cx| {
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
