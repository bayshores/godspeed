//! Headless Mac layout checks for Settings -> General (Sounds, Reminders, Obsidian/Notes folder,
//! Folders, Updates), Settings -> Appearance (Reading font picker, Text size ladder, live
//! Preview), and the "What's new" dialog across all four widths.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, px, size};
use gs_base::clock;
use gs_services::vault::{VaultFolder, VaultHealth, VaultStatus, VaultWaiting};

use super::{HEIGHT, WIDTHS, check_frame_rules, frames_asked_at_rest, open_in, reach, rules, screens_first_run, screens_settings_agent, settle, tab_order, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::settings::{PAGE, filter_fonts};
use crate::kit::{ctl, reg};
use crate::layout_check::Found;
use crate::look::ActiveLook as _;
use crate::pages::settings::SettingsSection;
use crate::pages::settings_teaching::InstructionsAsk;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::settings_agent::{AgentHealthView, AgentLoginState};
use crate::records::settings_page::{AppearanceSettingsRecord, GeneralSettingsRecord, SettingsSnapshot};
use crate::updater::{UpdateSnapshot, UpdateStatus};
use crate::view_state::TEXT_SIZES;

pub(super) fn sample_settings() -> SettingsSnapshot {
	SettingsSnapshot {
		general: GeneralSettingsRecord {
			sounds: true,
			startup_sound: true,
			deadline_reminders: true,
			menu_bar_countdown: true,
			auto_update: true,
			teacher_name: "Quigley".into(),
		},
		appearance: AppearanceSettingsRecord::default(),
		vault: Some(VaultStatus {
			folder: Some(VaultFolder {
				path: "/Users/learner/Notes".into(),
				name: "Study Vault".into(),
				short: "~/Notes".into(),
				parent: "~".into(),
			}),
			words: "teacher".into(),
			obsidian: true,
			vaults: vec![VaultFolder {
				path: "/Users/learner/Notes".into(),
				name: "Study Vault".into(),
				short: "~/Notes".into(),
				parent: "~".into(),
			}],
			notes: 12,
			capped: false,
			state: VaultHealth::Ok,
			message: None,
			waiting: None,
		}),
		vault_read_failed: false,
		data_dir: "/Users/learner/Library/Application Support/godspeed".into(),
		data_dir_short: "~/Library/Application Support/godspeed".into(),
		godspeed_dir: "/Users/learner/godspeed".into(),
		godspeed_dir_short: "~/godspeed".into(),
		version: gs_base::config::VERSION.into(),
	}
}

/// Prepares `Place::Settings` for `screens.rs`.
pub(super) fn prepare_settings(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let snap = sample_settings();
	cx.update_window(window, |_, _, cx| {
		let page = frame.read(cx).settings().clone();
		page.update(cx, |p, cx| p.set_fixture(snap, SettingsSection::General, cx));
	})
	.unwrap();
	settle(cx, window);
}

fn check_whats_new_rules(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<String> {
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let card = rules::within(found, "reg:dialog:whats-new");
	let mut breaches = [rules::inside_the_window(&card, viewport), rules::not_covered(&card), rules::no_text_cut_off(&card), rules::hollow_boxes(&card)].concat();
	breaches.extend(tab_order::check_dialog_reach(cx, window, "reg:dialog:whats-new"));
	breaches
}

/// Full layout, interaction and picture check of Settings across all four widths.
#[test]
pub(super) fn settings_general_appearance_and_whats_new_pass_at_all_four_widths() {
	let now_ms = clock::now_ms();
	let pictures = std::env::var_os(super::GS_LAYOUT_PICTURES).is_some();

	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Settings);
		prepare_settings(&mut cx, window, &frame);

		// 1. Settings -> General
		let mut breaches = check_frame_rules(&mut cx, window, class);
		let asked = frames_asked_at_rest(&mut cx, window);
		if asked > 0 {
			breaches.push(format!("settings general asked for {asked} frames at rest"));
		}
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "settings general at {width}:\n{}", breaches.join("\n"));
		if pictures {
			headless::save_picture(&mut cx, window, &format!("settings-general-{width}"));
		}

		// 2. Settings -> Appearance
		cx.update_window(window, |_, window, cx| window.click(ctl(PAGE, "nav-appearance"), cx)).unwrap();
		settle(&mut cx, window);
		let mut app_breaches = check_frame_rules(&mut cx, window, class);
		let asked_app = frames_asked_at_rest(&mut cx, window);
		if asked_app > 0 {
			app_breaches.push(format!("settings appearance asked for {asked_app} frames at rest"));
		}
		app_breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(app_breaches.is_empty(), "settings appearance at {width}:\n{}", app_breaches.join("\n"));
		if pictures {
			headless::save_picture(&mut cx, window, &format!("settings-appearance-{width}"));
		}

		// 3. The reading font picker and the text size ladder, at the wide width.
		if (width - 1500.).abs() < 1. {
			reach::click_in_sight(&mut cx, window, ctl(PAGE, "size-4"));
			settle(&mut cx, window);
			assert!((cx.update(|cx| frame.read(cx).view_state().text_size) - 1.25).abs() < 0.01, "125% stop must update view_state");
			reach::click_in_sight(&mut cx, window, ctl(PAGE, "size-2"));
			settle(&mut cx, window);
			// Single-Tab Role::Slider keyboard navigation: Tab reaches ctl:settings:size once and
			// Right/Left/End/Home step text size cleanly.
			super::tab_to(&mut cx, window, &ctl(PAGE, "size"));
			let slider_role = cx.update_window(window, |_, window, _| window.find(ctl(PAGE, "size")).role()).unwrap();
			assert_eq!(slider_role, Some(gpui_kit::Role::Slider), "text size slider must expose Role::Slider");
			cx.update_window(window, |_, window, cx| window.press("right", cx)).unwrap();
			settle(&mut cx, window);
			assert!((cx.update(|cx| frame.read(cx).view_state().text_size) - TEXT_SIZES[3]).abs() < 0.01, "Right arrow on slider must step up");
			cx.update_window(window, |_, window, cx| window.press("home", cx)).unwrap();
			settle(&mut cx, window);
			assert!((cx.update(|cx| frame.read(cx).view_state().text_size) - TEXT_SIZES[0]).abs() < 0.01, "Home on slider must jump to smallest stop");
			cx.update_window(window, |_, window, cx| window.press("end", cx)).unwrap();
			settle(&mut cx, window);
			assert!(
				(cx.update(|cx| frame.read(cx).view_state().text_size) - TEXT_SIZES[TEXT_SIZES.len() - 1]).abs() < 0.01,
				"End on slider must jump to largest stop"
			);
			reach::click_in_sight(&mut cx, window, ctl(PAGE, "size-2"));
			settle(&mut cx, window);
			reach::click_in_sight(&mut cx, window, ctl(PAGE, "font-trigger"));
			settle(&mut cx, window);
			reach::click_in_sight(&mut cx, window, ctl(PAGE, "font-opt-4"));
			settle(&mut cx, window);
			assert_eq!(cx.update(|cx| cx.look().tokens.fonts.reading.to_string()), "Georgia");
			reach::click_in_sight(&mut cx, window, ctl(PAGE, "font-trigger"));
			settle(&mut cx, window);
			reach::click_in_sight(&mut cx, window, ctl(PAGE, "font-opt-0"));
			settle(&mut cx, window);
		}

		if pictures && (width - 1500.).abs() < 1. {
			reach::click_in_sight(&mut cx, window, ctl(PAGE, "font-trigger"));
			settle(&mut cx, window);
			headless::save_picture(&mut cx, window, "settings-font-list-1500");
			cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
			settle(&mut cx, window);
		}

		// 4. What's new dialog from Release notes
		reach::click_in_sight(&mut cx, window, ctl(PAGE, "nav-general"));
		settle(&mut cx, window);
		reach::click_in_sight(&mut cx, window, ctl(PAGE, "release-notes"));
		settle(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("dialog:whats-new")).is_some()).unwrap(), "whats-new dialog should open at {width}");
		let wn_breaches = check_whats_new_rules(&mut cx, window);
		assert!(wn_breaches.is_empty(), "whats-new dialog at {width}:\n{}", wn_breaches.join("\n"));
		if pictures && (width - 1500.).abs() < 1. {
			headless::save_picture(&mut cx, window, "whats-new-dialog-1500");
		}
		cx.update_window(window, |_, window, cx| window.click(ctl("whats-new", "done"), cx)).unwrap();
		settle(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("dialog:whats-new")).is_none()).unwrap(), "Got it must close whats-new dialog");
	}
}

/// The Updates card's three keys keep room beside their words and stand on one line.
#[test]
fn the_update_keys_keep_their_sides_and_share_one_line() {
	for width in [1500., 2200.] {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::Settings);
		prepare_settings(&mut cx, window, &frame);
		cx.update_window(window, |_, window, _| {
			let [notes, bug, check] = ["release-notes", "report-bug", "update-check"].map(|thing| window.find(ctl(PAGE, thing)).bounds());
			let words = window.find(ElementId::Name("txt:settings:release-notes".into())).bounds();
			assert!(words.left() - notes.left() >= px(8.) && notes.right() - words.right() >= px(8.), "Release notes is squeezed at {width}: {words:?} in {notes:?}");
			assert_eq!((notes.top(), bug.top()), (bug.top(), check.top()), "the update keys are not on one line at {width}");
		})
		.unwrap();
	}
}

/// The font list opens 4 points under its key in a window tall enough to hold it there (rule 14;
/// `a_floating_menu_opens_above_its_key_without_room_under_it` covers the other side).
#[test]
fn the_font_list_opens_under_its_key() {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(1400.)), |_| views::with_data(clock::now_ms()), Place::Settings);
	prepare_settings(&mut cx, window, &frame);
	cx.update_window(window, |_, window, cx| window.click(ctl(PAGE, "nav-appearance"), cx)).unwrap();
	settle(&mut cx, window);
	reach::click_in_sight(&mut cx, window, ctl(PAGE, "font-trigger"));
	settle(&mut cx, window);
	let (key, list, breaches) = cx
		.update_window(window, |_, window, _| {
			let found = Found::all(&window.elements());
			(window.find(ctl(PAGE, "font-trigger")).bounds(), window.find(reg("settings:font-menu")).bounds(), rules::key_in_sight(&found))
		})
		.unwrap();
	assert!(breaches.is_empty(), "{}", breaches.join("\n"));
	assert!((f32::from(list.top() - key.bottom()) - 4.).abs() < 0.5, "the list is not 4 pt under its key: {list:?} {key:?}");
	assert!((list.left() - key.left()).abs() < px(0.5) && (list.right() - key.right()).abs() < px(0.5), "the list's sides are not its key's: {list:?} {key:?}");
	headless::save_picture(&mut cx, window, "settings-font-list-1500");

	// Larger text grows the list's words, and the list still ends where its key does.
	press_escape(&mut cx, window);
	reach::click_in_sight(&mut cx, window, ctl(PAGE, "size-4"));
	settle(&mut cx, window);
	reach::click_in_sight(&mut cx, window, ctl(PAGE, "font-trigger"));
	settle(&mut cx, window);
	let (key, list) = cx.update_window(window, |_, window, _| (window.find(ctl(PAGE, "font-trigger")).bounds(), window.find(reg("settings:font-menu")).bounds())).unwrap();
	assert!(list.right() - key.right() < px(0.5), "larger text puts the list past its key: {list:?} {key:?}");
}

/// The font list marks the reading font in use with the check alone: the default's word shows only
/// while another font is in use, so no row has two things after its name.
#[test]
fn the_font_list_marks_the_default_when_it_is_the_pick() {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(1400.)), |_| views::with_data(clock::now_ms()), Place::Settings);
	prepare_settings(&mut cx, window, &frame);
	cx.update_window(window, |_, window, cx| window.click(ctl(PAGE, "nav-appearance"), cx)).unwrap();
	settle(&mut cx, window);
	let says_default = |cx: &mut HeadlessAppContext| {
		reach::click_in_sight(cx, window, ctl(PAGE, "font-trigger"));
		settle(cx, window);
		cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("txt:settings:font-def-tag".into())).is_some()).unwrap()
	};
	assert!(!says_default(&mut cx), "the default is in use, and its row says default instead of showing the check");
	reach::click_in_sight(&mut cx, window, ctl(PAGE, "font-opt-4"));
	settle(&mut cx, window);
	assert!(says_default(&mut cx), "another font is in use, and the default's row does not say which one it is");
}

/// A font this computer lacks would turn lessons to Helvetica while Settings names it. The list
/// leaves it out, a typed name is offered only when it loads, and a saved one is drawn and shown
/// as Literata.
#[test]
fn the_reading_font_is_one_this_computer_has() {
	let (mut cx, window, frame) = open_in(size(px(1500.), px(1400.)), |_| views::with_data(clock::now_ms()), Place::Settings);
	prepare_settings(&mut cx, window, &frame);
	cx.update_window(window, |_, window, cx| window.click(ctl(PAGE, "nav-appearance"), cx)).unwrap();
	settle(&mut cx, window);
	let shows = |cx: &mut HeadlessAppContext, id: ElementId| cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap();
	let search = |cx: &mut HeadlessAppContext, words: &str| {
		reach::click_in_sight(cx, window, ctl(PAGE, "font-trigger"));
		settle(cx, window);
		cx.update_window(window, |_, window, cx| window.input(words, cx)).unwrap();
		settle(cx, window);
	};
	let none = || ElementId::Name("txt:settings:fonts-none".into());

	search(&mut cx, "");
	let installed = cx.update(|cx| cx.text_system().all_font_names());
	for (at, family) in filter_fonts("").into_iter().enumerate() {
		let Some(family) = family else { continue };
		assert_eq!(shows(&mut cx, ctl(PAGE, &format!("font-opt-{at}"))), installed.iter().any(|name| name == family), "the list is wrong about {family}");
	}
	press_escape(&mut cx, window);

	search(&mut cx, "Palatinno");
	assert!(!shows(&mut cx, ctl(PAGE, "font-opt-custom")), "a mistyped font is offered");
	assert!(shows(&mut cx, none()), "nothing says that no font has the typed name");
	press_escape(&mut cx, window);
	search(&mut cx, "Palatino");
	assert!(!shows(&mut cx, none()), "a font this computer has is said to be missing");
	reach::click_in_sight(&mut cx, window, ctl(PAGE, "font-opt-custom"));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| cx.look().tokens.fonts.reading.to_string()), "Palatino");

	let appearance = AppearanceSettingsRecord { font_family: Some("No Such Font".into()), ..AppearanceSettingsRecord::default() };
	cx.update(|cx| {
		frame.update(cx, |frame, cx| frame.apply_appearance(appearance.clone(), cx));
		let page = frame.read(cx).settings().clone();
		page.update(cx, |page, cx| page.set_fixture(SettingsSnapshot { appearance, ..sample_settings() }, SettingsSection::Appearance, cx));
	});
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| cx.look().tokens.fonts.reading.to_string()), "Literata", "a saved font this computer lacks is not drawn as Literata");
	search(&mut cx, "");
	assert!(!shows(&mut cx, ElementId::Name("txt:settings:font-def-tag".into())), "lessons are in Literata, and the list does not show it as the pick");
}

/// A view lights one key, the one that finishes what the learner is doing (`keys::main`, found by
/// the mark a lit key carries). On General, Restart now, or Use folder while a path is typed; the
/// update's corner card over it, with no overdue deadline ahead of it, keeps a plain tile. On
/// Teacher, Save, or Send while the sign-in asks for its code.
#[test]
fn settings_lights_one_key_while_an_update_waits_a_path_is_typed_or_a_code_is_asked() {
	let lit = |cx: &mut HeadlessAppContext, window: AnyWindowHandle| cx.update_window(window, |_, window, _| rules::lit_keys(&window.elements())).unwrap();
	let data = |_| {
		let mut data = views::with_data(clock::now_ms());
		views::nothing_overdue(&mut data);
		data
	};
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), data, Place::Settings);
	prepare_settings(&mut cx, window, &frame);
	cx.update_window(window, |_, _, cx| {
		let ready = UpdateSnapshot { status: UpdateStatus::Downloaded, version: Some("0.7.0".to_owned()), percent: None, revision: 2 };
		frame.update(cx, |f, cx| f.set_update_snapshot_fixture(Some(ready), cx));
	})
	.unwrap();
	settle(&mut cx, window);
	super::reach::open_the_corner_card(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("update-banner")).is_some()).unwrap(), "the update's notice is not shown");
	assert_eq!(lit(&mut cx, window), ["ctl:settings:update-restart"]);
	cx.update_window(window, |_, window, cx| {
		let page = frame.read(cx).settings().clone();
		page.update(cx, |p, cx| p.open_vault_field(window, cx));
	})
	.unwrap();
	settle(&mut cx, window);
	assert_eq!(lit(&mut cx, window), ["ctl:settings:vault-path-save"]);

	reach::click_in_sight(&mut cx, window, ctl(PAGE, "nav-teacher"));
	settle(&mut cx, window);
	let set_login = |cx: &mut HeadlessAppContext, login: Option<AgentLoginState>| {
		cx.update_window(window, |_, window, cx| {
			let teacher = frame.read(cx).settings().read(cx).teacher.clone();
			let setup = teacher.read(cx).agent_setup.clone();
			let health = AgentHealthView { login, ..screens_first_run::unready_health() };
			setup.update(cx, |s, cx| s.set_fixture(Some(health), Some(screens_settings_agent::sample_folder()), None, cx));
			teacher.update(cx, |t, cx| t.set_command_editor_open(true, "claude --model opus", window, cx));
		})
		.unwrap();
		settle(cx, window);
	};
	set_login(&mut cx, Some(AgentLoginState::Running { url: "https://claude.ai/oauth".to_owned(), code: true }));
	assert_eq!(lit(&mut cx, window), ["ctl:agent:account-send-code"]);
	set_login(&mut cx, None);
	assert_eq!(lit(&mut cx, window), ["ctl:settings-teacher:save-command"]);
}

/// A note the disk refused, in a folder that is fine: Try again stands beside Open.
#[test]
fn a_refused_note_offers_try_again_beside_open() {
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(clock::now_ms()), Place::Settings);
		let mut snap = sample_settings();
		if let Some(vault) = &mut snap.vault {
			vault.waiting = Some(VaultWaiting { why: "The disk is full, so the note was not written.".into(), names: vec!["Limits".into()] });
		}
		cx.update(|cx| {
			let page = frame.read(cx).settings().clone();
			page.update(cx, |p, cx| p.set_fixture(snap, SettingsSection::General, cx));
		});
		settle(&mut cx, window);
		for (key, shown) in [("vault-retry", true), ("vault-open", true), ("vault-pick-again", false)] {
			let found = cx.update_window(window, |_, window, _| window.try_find(ctl(PAGE, key)).is_some()).unwrap();
			assert_eq!(found, shown, "{key} at {width}");
		}
		let breaches = check_frame_rules(&mut cx, window, class);
		assert!(breaches.is_empty(), "a refused note at {width}:\n{}", breaches.join("\n"));
	}
}

/// While the notes folder is read again or changed, every key of its card that would change it is
/// off, and so is who writes the note; after it they work again.
#[test]
fn the_notes_folder_keys_are_off_while_a_change_runs() {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::Settings);
	let page = cx.update(|cx| frame.read(cx).settings().clone());
	let missing = ["vault-retry", "vault-pick-again", "vault-unlink", "vault-teacher", "vault-mine"];
	let unlinked = ["vault-pick-0", "vault-other", "vault-teacher", "vault-mine"];
	for (state, keys) in [(VaultHealth::Missing, missing.as_slice()), (VaultHealth::None, unlinked.as_slice())] {
		for busy in [true, false] {
			let mut snap = sample_settings();
			if let Some(vault) = &mut snap.vault {
				if state == VaultHealth::None {
					vault.folder = None;
				}
				vault.state = state;
			}
			cx.update(|cx| {
				page.update(cx, |p, cx| {
					p.set_fixture(snap, SettingsSection::General, cx);
					p.vault_busy = busy;
				});
			});
			settle(&mut cx, window);
			for key in keys {
				assert_eq!(screens_settings_agent::locked(&mut cx, window, ctl(PAGE, key)), busy, "{key} with busy {busy}");
			}
		}
	}
}

/// A folder chosen in the picker while another change runs is not taken, and the card says so.
#[test]
fn a_folder_picked_while_a_change_runs_says_to_pick_it_again() {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::Settings);
	cx.update(|cx| {
		let page = frame.read(cx).settings().clone();
		page.update(cx, |p, cx| {
			p.set_fixture(sample_settings(), SettingsSection::General, cx);
			p.vault_busy = true;
			p.land_picked_folder("/Users/learner/Other", cx);
			assert_eq!(p.vault_error.as_deref(), Some("Wait for the last change to finish, then pick the folder again."));
		});
	});
	settle(&mut cx, window);
	let said = cx.update_window(window, |_, window, _| window.try_find(ElementId::Name(format!("txt:{PAGE}:vault-error").into())).is_some()).unwrap();
	assert!(said, "the card does not show the words");
}

fn press_escape(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(cx, window);
}

fn open_settings_tab(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, section: SettingsSection) {
	cx.update(|cx| {
		frame.update(cx, |f, cx| f.go(Place::Settings, cx));
		let page = frame.read(cx).settings().clone();
		let (teaching_view, segments, notes, web_search) = screens_settings_agent::sample_teaching_fixture();
		let (plugins, listed) = screens_settings_agent::sample_plugins_fixture();
		let picked = plugins.first().map(|p| p.id.clone());
		page.update(cx, |s, cx| {
			s.set_fixture(sample_settings(), section, cx);
			s.teaching.update(cx, |t, cx| t.set_fixture(teaching_view, segments, notes, web_search, cx));
			s.plugins.update(cx, |p, cx| p.set_fixture(plugins, listed, picked.as_deref(), false, false, cx));
		});
	});
	settle(cx, window);
}

/// The line saying a folder could not be found goes once the folder opens.
#[test]
fn a_folder_that_opens_clears_the_error_of_the_last_try() {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::Settings);
	prepare_settings(&mut cx, window, &frame);
	let mut found = sample_settings();
	found.vault.as_mut().and_then(|vault| vault.folder.as_mut()).expect("the sample has a notes folder").path = env!("CARGO_MANIFEST_DIR").into();
	cx.update(|cx| {
		let page = frame.read(cx).settings().clone();
		page.update(cx, |p, cx| {
			p.open_vault_folder(cx);
			assert!(p.vault_error.is_some(), "a missing notes folder says nothing");
			p.record = Read::Ready(found);
			p.open_vault_folder(cx);
			assert_eq!(p.vault_error, None, "the notes folder opened and still says it could not be found");
			p.reveal_folder("/Users/learner/Gone".into(), cx);
			assert!(p.error.is_some(), "a missing folder says nothing");
			p.reveal_folder(env!("CARGO_MANIFEST_DIR").into(), cx);
			assert_eq!(p.error, None, "the folder opened and still says it could not be found");
		});
	});
}

/// Esc in Settings closes the font menu or inline vault field first, then leaves Settings back to
/// the previous page (or to the start place when there is no earlier history).
#[test]
fn escape_closes_settings_layers_then_leaves_settings() {
	let now = clock::now_ms();
	let origin = Place::Space { id: "spc_lin".into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), origin.clone());

	// Opening and closing the Reading font dropdown never eats the next Esc that leaves Settings.
	open_settings_tab(&mut cx, window, &frame, SettingsSection::Appearance);
	reach::click_in_sight(&mut cx, window, ctl(PAGE, "font-trigger"));
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("settings:font-menu")).is_some()).unwrap());
	press_escape(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("settings:font-menu")).is_none()).unwrap());
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Settings, "first Esc only closes the font menu");
	press_escape(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), origin, "second Esc leaves Settings back to the previous page");

	// General's inline vault path box blurs on Esc, closes on Esc, then leaves Settings on Esc.
	open_settings_tab(&mut cx, window, &frame, SettingsSection::General);
	cx.update_window(window, |_, window, cx| {
		let page = frame.read(cx).settings().clone();
		page.update(cx, |s, cx| s.open_vault_field(window, cx));
	})
	.unwrap();
	settle(&mut cx, window);
	press_escape(&mut cx, window);
	assert!(cx.update(|cx| frame.read(cx).settings().read(cx).vault_typing), "first Esc only leaves the focused path input");
	press_escape(&mut cx, window);
	assert!(!cx.update(|cx| frame.read(cx).settings().read(cx).vault_typing), "second Esc closes the inline path editor");
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Settings);
	press_escape(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), origin);

	// With no history before Settings, Esc still leaves Settings to the start place.
	let (mut cx2, window2, frame2) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Settings);
	prepare_settings(&mut cx2, window2, &frame2);
	press_escape(&mut cx2, window2);
	assert_ne!(cx2.update(|cx| frame2.read(cx).place()), Place::Settings, "Esc must leave Settings even with no prior history");
}

/// Esc in Teaching, Teacher, and Plugins closes open confirmations, editors, and full-page
/// instructions views one layer at a time before leaving Settings.
#[test]
fn escape_closes_settings_agent_sublayers_then_leaves_settings() {
	let now = clock::now_ms();
	let origin = Place::Space { id: "spc_lin".into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), origin.clone());

	// Teacher: confirmation -> full-page instructions -> leave Settings.
	open_settings_tab(&mut cx, window, &frame, SettingsSection::Teacher);
	cx.update_window(window, |_, window, cx| {
		let teaching = frame.read(cx).settings().read(cx).teaching.clone();
		teaching.update(cx, |t, cx| {
			t.open_instructions(window, cx);
			t.instructions_ask = Some(InstructionsAsk::Reset);
			cx.notify();
		});
	})
	.unwrap();
	settle(&mut cx, window);
	press_escape(&mut cx, window);
	assert!(cx.update(|cx| frame.read(cx).settings().read(cx).teaching.read(cx).instructions_ask.is_none()));
	assert!(cx.update(|cx| frame.read(cx).settings().read(cx).teaching.read(cx).instructions_open));
	press_escape(&mut cx, window);
	assert!(!cx.update(|cx| frame.read(cx).settings().read(cx).teaching.read(cx).instructions_open));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Settings);
	press_escape(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), origin);

	// Teacher: custom start command editor -> leave Settings.
	open_settings_tab(&mut cx, window, &frame, SettingsSection::Teacher);
	cx.update_window(window, |_, window, cx| {
		let teacher = frame.read(cx).settings().read(cx).teacher.clone();
		teacher.update(cx, |t, cx| t.set_command_editor_open(true, "claude", window, cx));
	})
	.unwrap();
	settle(&mut cx, window);
	press_escape(&mut cx, window);
	assert!(cx.update(|cx| frame.read(cx).settings().read(cx).teacher.read(cx).changing_command.is_none()));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Settings);
	press_escape(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), origin);

	// Plugins: remove confirmation -> leave Settings.
	open_settings_tab(&mut cx, window, &frame, SettingsSection::Plugins);
	cx.update(|cx| {
		let plugins = frame.read(cx).settings().read(cx).plugins.clone();
		plugins.update(cx, |p, cx| {
			p.asking_remove = true;
			cx.notify();
		});
	});
	settle(&mut cx, window);
	press_escape(&mut cx, window);
	assert!(!cx.update(|cx| frame.read(cx).settings().read(cx).plugins.read(cx).asking_remove));
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Settings);
	press_escape(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), origin);
}
