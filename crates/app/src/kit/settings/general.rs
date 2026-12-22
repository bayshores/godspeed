//! Settings -> General: Sounds, Reminders (Deadline reminders + Mac Menu bar countdown),
//! Notes folder / Obsidian vault, Folders (Data & godspeed folder reveal), and Updates
//! (Version, Release notes -> What's new, Report a bug, Check for updates, Automatic updates).

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, Window, div, px};
use gs_services::vault::{VaultHealth, VaultStatus};

use super::{PAGE, folder_line, folder_title, open_label, pick_line, settings_group, settings_row, vault_head, waiting_line};
use crate::kit::choice::{ChoiceOption, segmented, switch};
use crate::kit::field::field;
use crate::os::open::file_browser_name;
use crate::kit::keys;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::update_banner::update_status_text;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::settings::SettingsPage;
use crate::records::settings_page::SettingsSnapshot;
use crate::updater::{UpdateSnapshot, UpdateStatus};

const AUTO_UPDATE_HINT: &str = "Check at startup and every 24 hours. Turning this off does not stop updates already in progress or ready to install.";

struct VaultUiState<'a> {
	busy: bool,
	error: Option<&'a SharedString>,
	typing: bool,
	path_input: &'a Entity<gpui_kit::component::input::InputState>,
}

/// Renders Settings -> General's `.lh-sheet` cards in a responsive 1/2/3-column grid.
pub(crate) fn general_section(
	page: &Entity<SettingsPage>,
	snap: &SettingsSnapshot,
	update_snapshot: Option<&UpdateSnapshot>,
	room_w: f32,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (vault_busy, vault_error, vault_typing, vault_input) = {
		let s = page.read(cx);
		(s.vault_busy, s.vault_error.clone(), s.vault_typing, s.vault_path_input.clone())
	};

	let vault_ui = VaultUiState { busy: vault_busy, error: vault_error.as_ref(), typing: vault_typing, path_input: &vault_input };
	let mut cards = vec![sounds_group(page, snap, window, cx), reminders_group(page, snap, window, cx)];
	if let Some(vault_card) = notes_folder_group(page, snap, &vault_ui, window, cx) {
		cards.push(vault_card);
	}
	cards.push(folders_group(page, snap, cx));
	cards.push(updates_group(page, snap, update_snapshot, window, cx));

	let cols = if room_w >= 1280. { 3 } else if room_w >= 960. { 2 } else { 1 };
	if cols == 1 {
		return v_flex().w_full().gap(px(24.)).children(cards).into_any_element();
	}
	let mut rows = v_flex().w_full().gap(px(24.));
	let mut iter = cards.into_iter();
	loop {
		let chunk: Vec<AnyElement> = iter.by_ref().take(cols).collect();
		if chunk.is_empty() {
			break;
		}
		let pad = cols - chunk.len();
		let mut row = h_flex().w_full().items_stretch().gap(px(24.));
		for card in chunk {
			row = row.child(div().flex_1().min_w_0().flex().items_stretch().child(card));
		}
		for _ in 0..pad {
			row = row.child(div().flex_1().min_w_0());
		}
		rows = rows.child(row);
	}
	rows.into_any_element()
}

fn sounds_group(page: &Entity<SettingsPage>, snap: &SettingsSnapshot, window: &mut Window, cx: &mut App) -> AnyElement {
	let p_start = page.clone();
	let start_sw = switch(
		PAGE,
		"startup-sound",
		snap.general.startup_sound,
		"Startup sound",
		Rc::new(move |on, _, cx| p_start.update(cx, |p, cx| p.toggle_general_bool("startupSound", on, cx))),
		window,
		cx,
	);
	let p_sounds = page.clone();
	let sounds_sw = switch(
		PAGE,
		"sounds",
		snap.general.sounds,
		"Sounds",
		Rc::new(move |on, _, cx| p_sounds.update(cx, |p, cx| p.toggle_general_bool("sounds", on, cx))),
		window,
		cx,
	);
	settings_group(
		"sounds",
		"Sounds",
		vec![
			settings_row("startup-sound", "Startup sound", None, start_sw, cx),
			settings_row("sounds", "Sounds", Some("Setup, right or wrong answers and Noise".into()), sounds_sw, cx),
		],
		cx,
	)
}

fn reminders_group(page: &Entity<SettingsPage>, snap: &SettingsSnapshot, window: &mut Window, cx: &mut App) -> AnyElement {
	let p_rem = page.clone();
	let rem_sw = switch(
		PAGE,
		"deadline-reminders",
		snap.general.deadline_reminders,
		"Deadline reminders",
		Rc::new(move |on, _, cx| p_rem.update(cx, |p, cx| p.toggle_general_bool("deadlineReminders", on, cx))),
		window,
		cx,
	);
	let mut rows = vec![settings_row(
		"deadline-reminders",
		"Deadline reminders",
		Some("One notification a day when a deadline is 3 days away or less".into()),
		rem_sw,
		cx,
	)];
	if cfg!(target_os = "macos") {
		let p_menu = page.clone();
		let menu_sw = switch(
			PAGE,
			"menu-bar-countdown",
			snap.general.menu_bar_countdown,
			"Menu bar countdown",
			Rc::new(move |on, _, cx| p_menu.update(cx, |p, cx| p.toggle_general_bool("menuBarCountdown", on, cx))),
			window,
			cx,
		);
		rows.push(settings_row("menu-bar-countdown", "Menu bar countdown", None, menu_sw, cx));
	}
	settings_group("reminders", "Reminders", rows, cx)
}

fn notes_folder_group(page: &Entity<SettingsPage>, snap: &SettingsSnapshot, ui: &VaultUiState<'_>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let Some(status) = &snap.vault else {
		if !snap.vault_read_failed {
			return None;
		}
		let err = Words::new("The notes folder could not be read.", Role::Ui, cx.look().tokens.error_ink()).named(PAGE, "vault-read-err").wraps().into_any_element();
		return Some(settings_group("vault", "Notes folder", vec![err], cx));
	};
	let folder_el = vault_folder_block(page, status, ui, window, cx);
	let who_el = vault_who_writes(page, status, &snap.general.teacher_name, window, cx);
	Some(settings_group("vault", vault_head(status), vec![folder_el, who_el], cx))
}

fn vault_folder_block(page: &Entity<SettingsPage>, status: &VaultStatus, ui: &VaultUiState<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (busy, error, typing, path_input) = (ui.busy, ui.error, ui.typing, ui.path_input);
	let browser = file_browser_name();
	let problem = matches!(status.state, VaultHealth::Missing | VaultHealth::Failed);
	let tokens = &cx.look().tokens;

	let body: AnyElement = if let Some(folder) = &status.folder {
		let line_color = if problem { tokens.error_ink() } else { tokens.text.two };
		// A note the disk refused can be tried again in a folder that is fine otherwise.
		let retry = (problem || status.waiting.is_some()).then(|| {
			let p_retry = page.clone();
			let mut retry = keys::plain(PAGE, "vault-retry", "Try again", cx);
			if !busy {
				retry = retry.on_click(move |_, _, cx| p_retry.update(cx, SettingsPage::retry_vault));
			}
			retry
		});
		let action = if problem {
			let p_pick = page.clone();
			let mut pick = keys::plain(PAGE, "vault-pick-again", "Pick folder again", cx);
			if !busy {
				pick = pick.on_click(move |_, window, cx| p_pick.update(cx, |p, cx| p.pick_vault_folder(window, cx)));
			}
			pick
		} else {
			let p_open = page.clone();
			keys::quiet(PAGE, "vault-open", open_label(status.obsidian, browser), cx)
				.on_click(move |_, _, cx| p_open.update(cx, SettingsPage::open_vault_folder))
		};
		let p_unlink = page.clone();
		let mut unlink = keys::quiet(PAGE, "vault-unlink", "Unlink", cx).snug().disabled(busy);
		if !busy {
			unlink = unlink.on_click(move |_, _, cx| p_unlink.update(cx, SettingsPage::unlink_vault));
		}
		let waiting_el = status
			.waiting
			.as_ref()
			.map(|waiting| Words::new(waiting_line(waiting, status.obsidian), Role::Ui, tokens.status.soon).named(PAGE, "vault-waiting").wraps());
		let title_row = h_flex()
			.w_full()
			.items_center()
			.gap(px(6.))
			.children(status.obsidian.then(|| PixelIcon::new(PixelGlyph::Crystal).color(tokens.text.one)))
			.child(div().flex_1().min_w_0().child(Words::new(folder_title(folder, status.obsidian), Role::Section, tokens.text.one).named(PAGE, "vault-title").wraps()));
		v_flex()
			.w_full()
			.gap(px(10.))
			.child(
				v_flex()
					.w_full()
					.gap(px(3.))
					.child(title_row)
					.child(Words::new(folder_line(status, browser), Role::Ui, line_color).named(PAGE, "vault-line").wraps())
					.children(waiting_el),
			)
			.child(h_flex().w_full().flex_wrap().items_center().gap(px(8.)).children(retry).child(action).child(div().flex_1()).child(unlink))
			.into_any_element()
	} else {
		let vault_btns: Vec<AnyElement> = status
			.vaults
			.iter()
			.enumerate()
			.map(|(i, v)| {
				let (p, path) = (page.clone(), v.path.clone());
				let mut btn = keys::plain(PAGE, &format!("vault-pick-{i}"), v.name.clone(), cx);
				if !busy {
					btn = btn.on_click(move |_, _, cx| p.update(cx, |p, cx| p.link_vault(&path, cx)));
				}
				btn.into_any_element()
			})
			.collect();
		let p_other = page.clone();
		let mut other = keys::plain(PAGE, "vault-other", "Other folder…", cx);
		if !busy {
			other = other.on_click(move |_, window, cx| p_other.update(cx, |p, cx| p.pick_vault_folder(window, cx)));
		}
		v_flex()
			.w_full()
			.gap(px(10.))
			.child(Words::new(pick_line(status), Role::Ui, tokens.text.two).named(PAGE, "vault-pick-line").wraps())
			.child(h_flex().w_full().flex_wrap().items_center().gap(px(8.)).children(vault_btns).child(other))
			.into_any_element()
	};

	let typing_row = typing.then(|| {
		let (p_go, p_cancel) = (page.clone(), page.clone());
		let input_el = field(PAGE, "vault-path", path_input, None, window, cx);
		let go = keys::main(PAGE, "vault-path-save", "Use folder", cx).on_click(move |_, _, cx| p_go.update(cx, SettingsPage::submit_vault_field));
		let cancel = keys::quiet(PAGE, "vault-path-cancel", "Cancel", cx).on_click(move |_, _, cx| p_cancel.update(cx, SettingsPage::cancel_vault_field));
		h_flex().w_full().items_center().gap(px(8.)).child(div().flex_1().min_w_0().child(input_el)).child(cancel).child(go)
	});
	let err_el = error.map(|msg| Words::new(msg.clone(), Role::Ui, cx.look().tokens.error_ink()).named(PAGE, "vault-error").wraps());

	v_flex().w_full().gap(px(10.)).py(px(14.)).child(body).children(typing_row).children(err_el).into_any_element()
}

fn vault_who_writes(page: &Entity<SettingsPage>, status: &VaultStatus, teacher_name: &str, window: &mut Window, cx: &mut App) -> AnyElement {
	let options = vec![
		ChoiceOption { id: "vault-teacher".into(), label: format!("{teacher_name} writes it").into() },
		ChoiceOption { id: "vault-mine".into(), label: "I add my own words".into() },
	];
	let picked = usize::from(status.words == "mine");
	let p = page.clone();
	let seg = segmented(
		"vault-words",
		PAGE,
		options,
		picked,
		Rc::new(move |idx, _, cx| {
			let next = if idx == 1 { "mine" } else { "teacher" };
			p.update(cx, |p, cx| p.set_vault_words(next, cx));
		}),
		window,
		cx,
	);
	let text_one = cx.look().tokens.text.one;
	v_flex()
		.w_full()
		.gap(px(12.))
		.pt(px(10.))
		.pb(px(14.))
		.child(Words::new("Who writes the note", Role::Section, text_one).named(PAGE, "vault-who-lbl"))
		.child(h_flex().child(seg))
		.into_any_element()
}

fn folders_group(page: &Entity<SettingsPage>, snap: &SettingsSnapshot, cx: &App) -> AnyElement {
	let browser = file_browser_name();
	let (p_data, data_path) = (page.clone(), snap.data_dir.clone());
	let data_btn = keys::quiet(PAGE, "reveal-data", format!("Show in {browser}"), cx)
		.on_click(move |_, _, cx| p_data.update(cx, |p, cx| p.reveal_folder(data_path.clone(), cx)));
	let (p_gs, gs_path) = (page.clone(), snap.godspeed_dir.clone());
	let gs_btn = keys::quiet(PAGE, "reveal-godspeed", format!("Show in {browser}"), cx)
		.on_click(move |_, _, cx| p_gs.update(cx, |p, cx| p.reveal_folder(gs_path.clone(), cx)));
	settings_group(
		"folders",
		"Folders",
		vec![
			settings_row("data-folder", "Data folder", Some(snap.data_dir_short.clone()), data_btn.into_any_element(), cx),
			settings_row("godspeed-folder", "godspeed folder", Some(snap.godspeed_dir_short.clone()), gs_btn.into_any_element(), cx),
		],
		cx,
	)
}

fn updates_group(page: &Entity<SettingsPage>, snap: &SettingsSnapshot, update: Option<&UpdateSnapshot>, window: &mut Window, cx: &mut App) -> AnyElement {
	let p_notes = page.clone();
	let notes_btn = keys::quiet(PAGE, "release-notes", "Release notes", cx)
		.on_click(move |_, window, cx| p_notes.update(cx, |p, cx| p.open_release_notes(window, cx)));
	let p_bug = page.clone();
	let bug_btn = keys::plain(PAGE, "report-bug", "Report a bug", cx)
		.snug()
		.on_click(move |_, _, cx| p_bug.update(cx, SettingsPage::report_bug));

	let update_state = update.map(|u| u.status);
	let status_line: Option<SharedString> = update.and_then(update_status_text).map(SharedString::from);
	let update_action = if update_state == Some(UpdateStatus::Downloaded) {
		let p_restart = page.clone();
		// One key is lit: Use folder while a path is typed, since that finishes what the learner is doing.
		let restart = if page.read(cx).vault_typing { keys::plain(PAGE, "update-restart", "Restart now", cx) } else { keys::main(PAGE, "update-restart", "Restart now", cx) };
		restart
			.on_click(move |_, window, cx| p_restart.update(cx, |p, cx| p.restart_to_update(window, cx)))
			.into_any_element()
	} else {
		let busy_or_disabled = matches!(update_state, Some(UpdateStatus::Checking | UpdateStatus::Downloading | UpdateStatus::Disabled | UpdateStatus::MustMove));
		let label = match update_state {
			Some(UpdateStatus::Checking) => "Checking…",
			Some(UpdateStatus::Downloading) => "Downloading…",
			_ => "Check for updates",
		};
		let mut btn = keys::plain(PAGE, "update-check", label, cx).snug();
		if busy_or_disabled {
			btn = btn.disabled(true);
		} else {
			let p_check = page.clone();
			btn = btn.on_click(move |_, _, cx| p_check.update(cx, SettingsPage::check_updates));
		}
		btn.into_any_element()
	};

	let actions = h_flex().w_full().flex_wrap().items_center().gap(px(8.)).child(notes_btn).child(bug_btn).child(update_action).into_any_element();
	let version_label = format!("Version {}", if snap.version.is_empty() { "unknown" } else { snap.version.as_ref() });
	let p_auto = page.clone();
	let auto_sw = switch(
		PAGE,
		"auto-update",
		snap.general.auto_update,
		"Automatic updates",
		Rc::new(move |on, _, cx| p_auto.update(cx, |p, cx| p.toggle_general_bool("autoUpdate", on, cx))),
		window,
		cx,
	);
	settings_group(
		"updates",
		"Updates",
		vec![
			settings_row("version", version_label, status_line, actions, cx),
			settings_row("auto-update", "Automatic updates", Some(AUTO_UPDATE_HINT.into()), auto_sw, cx),
		],
		cx,
	)
}
