//! Quiet UI for Settings → Teacher: "Your teacher" card wrapping `draw_agent_card` with footer
//! rows for Teacher name, godspeed folder, and per-agent custom start command.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px};

use crate::kit::agent_card::draw_agent_card;
use crate::kit::field::field;
use crate::kit::keys;
use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::settings_teacher::SettingsTeacherPage;

const PAGE: &str = "settings-teacher";

/// Renders Settings → Teacher inside its own scrolling page region (used standalone and by layout checks).
#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "mounted by the Settings shell; verified in layout_check::screens_settings_agent"))]
pub(crate) fn draw(page: &Entity<SettingsTeacherPage>, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let side = cx.look().tokens.space.page_side.at(room.width);
	let scroll = page.read(cx).scroll.clone();
	let content = draw_section(page, window, cx);
	v_flex()
		.id(reg(&format!("scroll:settings-teacher:{}", room.width.name())))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.px(side)
		.py(px(24.))
		.items_center()
		.child(div().w_full().max_w(px(620.)).child(content))
		.test_support()
		.into_any_element()
}

/// Renders the `"Your teacher"` Quiet section card so the Settings shell can embed it directly.
#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "mounted by the Settings shell; verified in layout_check::screens_settings_agent"))]
pub(crate) fn draw_section(page: &Entity<SettingsTeacherPage>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (setup, name_input, teacher_name, command_input, changing_command, busy, error, folder_short, start_command) = {
		let s = page.read(cx);
		let agent_setup = s.agent_setup.clone();
		let (folder_short, start_command) = {
			let a = agent_setup.read(cx);
			let agent = a.current_agent();
			let short = a.folder.as_ref().map(|f| f.short.clone()).unwrap_or_default();
			let cmd = a.folder.as_ref().and_then(|f| f.start_command(agent)).map(str::to_owned);
			(short, cmd)
		};
		(agent_setup, s.name_input.clone(), s.teacher_name.clone(), s.command_input.clone(), s.changing_command, s.busy, s.error.clone(), folder_short, start_command)
	};

	let name_dirty = name_input.read(cx).value().trim() != teacher_name.as_ref();
	let foot = draw_foot(page, (&name_input, name_dirty), (&command_input, changing_command), (&folder_short, start_command.as_deref()), (busy, error), window, cx);
	let card_inner = draw_agent_card(&setup, Some(foot), window, cx);
	let tokens = &cx.look().tokens;

	v_flex()
		.id(reg("settings-teacher:card"))
		.w_full()
		.gap(px(16.))
		.child(
			v_flex()
				.w_full()
				.gap(px(4.))
				.child(Words::new("Your teacher", Role::Section, tokens.text.one).named(PAGE, "heading"))
				.child(
					Words::new("Which agent runs your lessons, what you call it, and where godspeed keeps its folder.", Role::Ui, tokens.text.two)
						.named(PAGE, "about")
						.wraps(),
				),
		)
		.child(
			v_flex()
				.w_full()
				.p(px(20.))
				.rounded(tokens.radius.raised)
				.bg(tokens.surface.hover)
				.child(card_inner),
		)
		.test_support()
		.into_any_element()
}

fn draw_foot(
	page: &Entity<SettingsTeacherPage>,
	(name_input, name_dirty): (&Entity<gpui_kit::component::input::InputState>, bool),
	(command_input, changing_command): (&Entity<gpui_kit::component::input::InputState>, bool),
	(folder_short, start_command): (&str, Option<&str>),
	(busy, error): (bool, Option<gpui_kit::SharedString>),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let name_field = field(PAGE, "name", name_input, None, window, cx);
	let save_page = page.clone();
	let mut save_name = keys::plain(PAGE, "save-name", "Save", cx);
	if busy || !name_dirty {
		save_name = save_name.opacity(0.5);
	} else {
		save_name = save_name.on_click(move |_, window, cx| save_page.update(cx, |p, cx| p.save_name(window, cx)));
	}

	let folder_page = page.clone();
	let mut change_folder = keys::quiet(PAGE, "change-folder", "Change folder", cx);
	if busy {
		change_folder = change_folder.opacity(0.5);
	} else {
		change_folder = change_folder.on_click(move |_, _, cx| folder_page.update(cx, SettingsTeacherPage::pick_folder_dialog));
	}

	let cmd_block = draw_start_command_row(page, command_input, changing_command, start_command, busy, window, cx);
	let tokens = &cx.look().tokens;
	let folder_label = if folder_short.is_empty() { "Not set" } else { folder_short };
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.status.wrong).named(PAGE, "error").wraps());

	v_flex()
		.w_full()
		.gap(px(14.))
		.child(
			h_flex()
				.w_full()
				.items_center()
				.justify_between()
				.gap(px(12.))
				.child(Words::new("Teacher name", Role::Body, tokens.text.two).named(PAGE, "name-label"))
				.child(
					h_flex()
						.w(px(260.))
						.flex_none()
						.items_center()
						.gap(px(8.))
						.child(div().flex_1().min_w_0().child(name_field))
						.child(save_name),
				),
		)
		.child(
			h_flex()
				.w_full()
				.items_center()
				.justify_between()
				.gap(px(12.))
				.child(
					v_flex()
						.flex_1()
						.min_w_0()
						.gap(px(2.))
						.child(Words::new("godspeed folder", Role::Body, tokens.text.two).named(PAGE, "folder-label"))
						.child(Words::new(folder_label.to_owned(), Role::Code, tokens.text.three).named(PAGE, "folder-path").cut()),
				)
				.child(change_folder),
		)
		.child(cmd_block)
		.children(err_el)
		.into_any_element()
}

fn draw_start_command_row(
	page: &Entity<SettingsTeacherPage>,
	command_input: &Entity<gpui_kit::component::input::InputState>,
	changing: bool,
	current: Option<&str>,
	busy: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	if !changing {
		let open_page = page.clone();
		let mut edit_btn = keys::quiet(PAGE, "edit-command", "Change", cx);
		if busy {
			edit_btn = edit_btn.opacity(0.5);
		} else {
			edit_btn = edit_btn.on_click(move |_, window, cx| open_page.update(cx, |p, cx| p.open_command_editor(window, cx)));
		}
		let tokens = &cx.look().tokens;
		let display = current.unwrap_or("Default");
		return h_flex()
			.w_full()
			.items_center()
			.justify_between()
			.gap(px(12.))
			.child(
				v_flex()
					.flex_1()
					.min_w_0()
					.gap(px(2.))
					.child(Words::new("Start command", Role::Body, tokens.text.two).named(PAGE, "command-label"))
					.child(Words::new(display.to_owned(), Role::Code, tokens.text.three).named(PAGE, "command-value").cut()),
			)
			.child(edit_btn)
			.into_any_element();
	}

	let cmd_field = field(PAGE, "command", command_input, None, window, cx);
	let save_page = page.clone();
	let reset_page = page.clone();
	let cancel_page = page.clone();
	let mut save_btn = keys::main(PAGE, "save-command", "Save", cx);
	let mut reset_btn = keys::quiet(PAGE, "reset-command", "Reset to default", cx);
	let cancel_btn = keys::quiet(PAGE, "cancel-command", "Cancel", cx).on_click(move |_, _, cx| cancel_page.update(cx, SettingsTeacherPage::close_command_editor));
	if busy {
		save_btn = save_btn.opacity(0.5);
		reset_btn = reset_btn.opacity(0.5);
	} else {
		save_btn = save_btn.on_click(move |_, _, cx| save_page.update(cx, |p, cx| p.save_command(None, cx)));
		reset_btn = reset_btn.on_click(move |_, _, cx| reset_page.update(cx, |p, cx| p.save_command(Some(String::new()), cx)));
	}
	let tokens = &cx.look().tokens;
	v_flex()
		.w_full()
		.gap(px(8.))
		.child(Words::new("Start command", Role::Body, tokens.text.two).named(PAGE, "command-label"))
		.child(cmd_field)
		.child(Words::new("Leave blank to use godspeed's default start command.", Role::Ui, tokens.text.three).named(PAGE, "command-hint").wraps())
		.child(h_flex().w_full().items_center().justify_between().gap(px(8.)).child(reset_btn).child(h_flex().gap(px(8.)).child(cancel_btn).child(save_btn)))
		.into_any_element()
}
