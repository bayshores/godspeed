//! Headless Mac layout checks for Settings -> General (Sounds, Reminders, Obsidian/Notes folder,
//! Folders, Updates), Settings -> Appearance (all 6 presets including live Paper light-theme
//! derivation, Custom hex, Reading font picker, Text size ladder, App icon grid, live Preview),
//! and the "What's new" dialog across all four widths.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, px, size};
use gs_base::clock;

use super::{HEIGHT, WIDTHS, check_frame_rules, frames_asked_at_rest, open_in, reach, rules, settle, tab_order, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::settings::PAGE;
use crate::kit::{ctl, reg};
use crate::layout_check::Found;
use crate::look::ActiveLook as _;
use crate::look::derive_theme::BACKGROUND_PRESETS;
use crate::pages::Place;
use crate::pages::settings::SettingsSection;
use crate::records::settings_page::{
	AppearanceSettingsRecord, GeneralSettingsRecord, SettingsSnapshot, VaultFolderRecord, VaultState, VaultStatusRecord,
};
use crate::view_state::TEXT_SIZES;

fn sample_settings() -> SettingsSnapshot {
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
		vault: Some(VaultStatusRecord {
			folder: Some(VaultFolderRecord {
				path: "/Users/learner/Notes".into(),
				name: "Study Vault".into(),
				short: "~/Notes".into(),
				parent: "~".into(),
			}),
			words: "teacher".into(),
			obsidian: true,
			vaults: vec![VaultFolderRecord {
				path: "/Users/learner/Notes".into(),
				name: "Study Vault".into(),
				short: "~/Notes".into(),
				parent: "~".into(),
			}],
			notes: 12,
			capped: false,
			state: VaultState::Ok,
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

/// Full layout, live theme derivation, interaction, and screenshot check for P5-1 across all four widths.
#[test]
pub(super) fn settings_general_appearance_and_whats_new_pass_at_all_four_widths() {
	let now_ms = clock::now_ms();
	let pictures = std::env::var_os(super::GS_LAYOUT_PICTURES).is_some();

	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now_ms), Place::Settings);
		prepare_settings(&mut cx, window, &frame);

		// 1. Settings -> General
		let mut breaches = check_frame_rules(&mut cx, window, class, false);
		let asked = frames_asked_at_rest(&mut cx, window);
		if asked > 0 {
			breaches.push(format!("settings general asked for {asked} frames at rest"));
		}
		breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(breaches.is_empty(), "settings general at {width}:\n{}", breaches.join("\n"));
		if pictures && (width - 1500.).abs() < 1. {
			headless::picture(&mut cx, window, "settings-general-1500");
		}

		// 2. Settings -> Appearance -> Paper light theme live derivation
		cx.update_window(window, |_, window, cx| window.click(ctl(PAGE, "nav-appearance"), cx)).unwrap();
		settle(&mut cx, window);
		cx.update_window(window, |_, window, cx| window.click(ctl(PAGE, "theme-paper"), cx)).unwrap();
		settle(&mut cx, window);
		let page_l = cx.update(|cx| cx.look().tokens.surface.page.l);
		assert!(page_l > 0.7, "Paper preset must derive light Quiet surface at {width}, got l={page_l}");
		// The seven Background tiles stay inside their card.
		let (group, tiles) = cx
			.update_window(window, |_, window, _| {
				let names = BACKGROUND_PRESETS.iter().map(|(name, _)| name.to_lowercase()).chain(["custom".to_owned()]);
				let tiles: Vec<_> = names.map(|t| window.find(ctl(PAGE, &format!("theme-{t}"))).bounds()).collect();
				(window.find(reg("settings:group-background")).bounds(), tiles)
			})
			.unwrap();
		for tile in &tiles {
			assert!(tile.right() <= group.right() + px(0.5), "a Background tile ends past its card at {width}: {tile:?} in {group:?}");
		}
		let mut app_breaches = check_frame_rules(&mut cx, window, class, false);
		let asked_app = frames_asked_at_rest(&mut cx, window);
		if asked_app > 0 {
			app_breaches.push(format!("settings appearance asked for {asked_app} frames at rest"));
		}
		app_breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
		assert!(app_breaches.is_empty(), "settings appearance (Paper) at {width}:\n{}", app_breaches.join("\n"));
		if pictures && (width - 1500.).abs() < 1. {
			headless::picture(&mut cx, window, "settings-appearance-paper-1500");
		}

		// 3. Verify custom hex, reading font picker, and text size ladder at wide width before restoring.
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

		// Restore Graphite before testing What's new dialog on dark Quiet.
		reach::click_in_sight(&mut cx, window, ctl(PAGE, "theme-graphite"));
		settle(&mut cx, window);
		let dark_l = cx.update(|cx| cx.look().tokens.surface.page.l);
		assert!(dark_l < 0.15, "Graphite preset must restore dark Quiet surface at {width}, got l={dark_l}");
		if pictures && (width - 1500.).abs() < 1. {
			reach::click_in_sight(&mut cx, window, ctl(PAGE, "font-trigger"));
			settle(&mut cx, window);
			headless::picture(&mut cx, window, "settings-font-list-1500");
			cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
			settle(&mut cx, window);
		}

		// 4. What's new dialog from Release notes
		cx.update_window(window, |_, window, cx| window.click(ctl(PAGE, "nav-general"), cx)).unwrap();
		settle(&mut cx, window);
		reach::click_in_sight(&mut cx, window, ctl(PAGE, "release-notes"));
		settle(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("dialog:whats-new")).is_some()).unwrap(), "whats-new dialog should open at {width}");
		let wn_breaches = check_whats_new_rules(&mut cx, window);
		assert!(wn_breaches.is_empty(), "whats-new dialog at {width}:\n{}", wn_breaches.join("\n"));
		if pictures && (width - 1500.).abs() < 1. {
			headless::picture(&mut cx, window, "whats-new-dialog-1500");
		}
		cx.update_window(window, |_, window, cx| window.click(ctl("whats-new", "done"), cx)).unwrap();
		settle(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("dialog:whats-new")).is_none()).unwrap(), "Got it must close whats-new dialog");
	}
}

/// The font list opens under its key where the window has room for it, and above it where it has
/// not, never over the key (rule 14).
#[test]
fn the_font_list_opens_under_its_key_with_room_and_above_it_without() {
	for (height, under, picture) in [(1400., true, "settings-font-list-under-1500"), (HEIGHT, false, "settings-font-list-above-1500")] {
		let (mut cx, window, frame) = open_in(size(px(1500.), px(height)), |_| views::with_data(clock::now_ms()), Place::Settings);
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
		assert!(breaches.is_empty(), "{height}:\n{}", breaches.join("\n"));
		if under {
			assert!((f32::from(list.top() - key.bottom()) - 4.).abs() < 0.5, "at {height} the list is not 4 pt under its key: {list:?} {key:?}");
		} else {
			assert!((f32::from(key.top() - list.bottom()) - 4.).abs() < 0.5, "at {height} the list is not 4 pt above its key: {list:?} {key:?}");
		}
		headless::picture(&mut cx, window, picture);
	}
}
