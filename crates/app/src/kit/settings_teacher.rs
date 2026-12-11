//! Quiet UI for Settings → Teacher: `"Your teacher"` card (`draw_agent_card`) paired with a
//! `"Workspace"` card for Teacher name, godspeed folder, per-agent custom start command, and the
//! terminal command.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px};

use crate::derive::settings_agent::takes_code;
use crate::kit::agent_card::draw_agent_card;
use crate::kit::choice::switch;
use crate::kit::command_copy::command_copy_key;
use crate::kit::field::field;
use crate::kit::keys;
use crate::kit::reg;
use crate::kit::settings::settings_row;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
#[cfg(all(test, target_os = "macos"))]
use crate::look::compose::Room;
use crate::os::terminal_command::CommandState;
use crate::pages::settings_teacher::SettingsTeacherPage;

const PAGE: &str = "settings-teacher";

/// Minimum room width in logical pixels for placing `"Your teacher"` and `"Workspace"` side by side.
pub(crate) const TEACHER_TWO_COL_AT: f32 = 1000.;

/// Renders Settings → Teacher inside its own scrolling page region (used by standalone layout checks).
#[cfg(all(test, target_os = "macos"))]
pub(crate) fn draw(page: &Entity<SettingsTeacherPage>, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let side = tokens.space.page_side.at(room.width);
	let page_max_w = tokens.size.page_max_w;
	let wide = f32::from(room.size.width) >= TEACHER_TWO_COL_AT;
	let content = draw_section(page, wide, window, cx);
	v_flex()
		.id(reg(&format!("scroll:settings-teacher:{}", room.width.name())))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.px(side)
		.py(px(24.))
		.items_center()
		.child(div().w_full().max_w(page_max_w).child(content))
		.test_support()
		.into_any_element()
}

/// Renders the `"Your teacher"` and `"Workspace"` Quiet section cards side by side when wide, or
/// stacked when narrow, matching General and Appearance.
pub(crate) fn draw_section(page: &Entity<SettingsTeacherPage>, wide: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let (setup, name_input, command_input, changing_command, use_own_tools, busy, error, folder_short, start_command) = {
		let s = page.read(cx);
		let agent_setup = s.agent_setup.clone();
		let (folder_short, start_command) = {
			let a = agent_setup.read(cx);
			let agent = a.current_agent();
			let short = a.folder.as_ref().map(|f| f.short.clone()).unwrap_or_default();
			let cmd = a.folder.as_ref().and_then(|f| f.start_command(agent)).map(str::to_owned);
			(short, cmd)
		};
		(agent_setup, s.name_input.clone(), s.command_input.clone(), s.changing_command, s.use_own_tools, s.busy, s.error.clone(), folder_short, start_command)
	};

	let card_inner = draw_agent_card(&setup, window, cx);
	let foot = draw_foot(page, &name_input, (&command_input, changing_command), (&folder_short, start_command.as_deref()), (use_own_tools, busy, error), window, cx);
	let tokens = &cx.look().tokens;

	let teacher_card = sheet(cx)
		.id(reg("settings-teacher:card"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(12.))
		.child(h_flex().w_full().min_h(px(48.)).items_center().child(Words::new("Your teacher", Role::Display, tokens.text.one).named(PAGE, "heading")))
		.child(card_inner)
		.test_support();

	let workspace_card = sheet(cx)
		.id(reg("settings-teacher:workspace"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(12.))
		.child(h_flex().w_full().min_h(px(48.)).items_center().child(Words::new("Workspace", Role::Display, tokens.text.one).named(PAGE, "workspace-heading")))
		.child(foot)
		.test_support();

	if wide {
		h_flex()
			.w_full()
			.items_stretch()
			.gap(px(24.))
			.child(div().flex_1().min_w_0().flex().items_stretch().child(teacher_card))
			.child(div().flex_1().min_w_0().flex().items_stretch().child(workspace_card))
			.into_any_element()
	} else {
		v_flex().w_full().gap(px(24.)).child(teacher_card).child(workspace_card).into_any_element()
	}
}

fn draw_foot(
	page: &Entity<SettingsTeacherPage>,
	name_input: &Entity<gpui_kit::component::input::InputState>,
	(command_input, changing_command): (&Entity<gpui_kit::component::input::InputState>, bool),
	(folder_short, start_command): (&str, Option<&str>),
	(use_own_tools, busy, error): (bool, bool, Option<gpui_kit::SharedString>),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let name_field = field(PAGE, "name", name_input, None, window, cx);

	let folder_page = page.clone();
	let change_folder = keys::quiet(PAGE, "change-folder", "Change folder", cx)
		.disabled(busy)
		.on_click(move |_, _, cx| folder_page.update(cx, SettingsTeacherPage::pick_folder_dialog));

	let own_page = page.clone();
	let own_sw = switch(
		PAGE,
		"own-tools",
		use_own_tools,
		"Own skills and tools",
		Rc::new(move |on, _, cx| own_page.update(cx, |p, cx| p.toggle_own_tools(on, cx))),
		window,
		cx,
	);

	let cmd_block = draw_start_command_row(page, command_input, changing_command, start_command, busy, window, cx);
	let tokens = &cx.look().tokens;
	let folder_label = if folder_short.is_empty() { "Not set" } else { folder_short };
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.status.wrong).named(PAGE, "error").wraps());

	// Settings rows: the folder's path in the quiet ink, the command in code.
	let folder_value = h_flex().min_w_0().items_center().gap(px(12.)).child(div().min_w_0().child(Words::new(folder_label.to_owned(), Role::Ui, tokens.text.two).named(PAGE, "folder-path").wraps())).child(change_folder);
	v_flex()
		.w_full()
		.child(settings_row("name", "Name", None, div().w(px(200.)).child(name_field).into_any_element(), cx))
		.child(settings_row("folder", "Folder", None, folder_value.into_any_element(), cx))
		.child(cmd_block)
		.children(draw_terminal_row(page, busy, cx))
		.child(settings_row(
			"own-tools",
			"Own skills and tools",
			Some("Load your agent's installed skills, plugins, and MCP servers in lessons and chats".into()),
			own_sw,
			cx,
		))
		.children(err_el)
		.into_any_element()
}

/// The command that opens a chat in a terminal: its Install key, then what to type. None where
/// there is no such command.
fn draw_terminal_row(page: &Entity<SettingsTeacherPage>, busy: bool, cx: &App) -> Option<AnyElement> {
	let state = page.read(cx);
	let teacher = &state.teacher_name;
	let (hint, control) = match &state.terminal_command {
		CommandState::Unavailable => return None,
		CommandState::Missing => {
			let install_page = page.clone();
			let install = keys::quiet(PAGE, "install-terminal", "Install", cx)
				.disabled(busy)
				.on_click(move |_, _, cx| install_page.update(cx, SettingsTeacherPage::install_terminal_command));
			(format!("Talk to {teacher} in your code editor's terminal."), install.into_any_element())
		}
		CommandState::Ready(command) => {
			let typed = Words::new(command.clone(), Role::Code, cx.look().tokens.text.two).named(PAGE, "terminal-value").cut();
			let copy_page = page.clone();
			let copy = command_copy_key(PAGE, "copy-terminal", command.clone(), state.terminal_copied, move |cx| copy_page.update(cx, SettingsTeacherPage::mark_terminal_copied), cx);
			let hint = format!("Type this in your code editor's terminal, in your code's folder. {command} new begins another chat there. In a chat, /test runs a coding problem's test.");
			(hint, h_flex().min_w_0().gap(px(8.)).items_center().child(div().min_w_0().child(typed)).child(copy).into_any_element())
		}
	};
	Some(settings_row("terminal", "Terminal command", Some(hint.into()), control, cx))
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
		let edit_btn = keys::quiet(PAGE, "edit-command", "Change", cx)
			.disabled(busy)
			.on_click(move |_, window, cx| open_page.update(cx, |p, cx| p.open_command_editor(window, cx)));
		let tokens = &cx.look().tokens;
		let display = current.unwrap_or("Default");
		let value = h_flex().items_center().gap(px(12.)).child(Words::new(display.to_owned(), Role::Code, tokens.text.two).named(PAGE, "command-value").cut()).child(edit_btn);
		return settings_row("command", "Start command", None, value.into_any_element(), cx);
	}

	let cmd_field = field(PAGE, "command", command_input, None, window, cx);
	let save_page = page.clone();
	let reset_page = page.clone();
	let cancel_page = page.clone();
	// While the sign-in asks for its code, Send is the lit key and Save stays plain.
	let asks_code = page.read(cx).agent_setup.read(cx).health.as_ref().is_some_and(takes_code);
	let save_btn = if asks_code { keys::plain(PAGE, "save-command", "Save", cx) } else { keys::main(PAGE, "save-command", "Save", cx) };
	let save_btn = save_btn
		.disabled(busy)
		.on_click(move |_, _, cx| save_page.update(cx, |p, cx| p.save_command(None, cx)));
	let reset_btn = keys::quiet(PAGE, "reset-command", "Reset to default", cx)
		.disabled(busy)
		.on_click(move |_, _, cx| reset_page.update(cx, |p, cx| p.save_command(Some(String::new()), cx)));
	let cancel_btn = keys::quiet(PAGE, "cancel-command", "Cancel", cx).on_click(move |_, _, cx| cancel_page.update(cx, SettingsTeacherPage::close_command_editor));
	let tokens = &cx.look().tokens;
	v_flex()
		.w_full()
		.gap(px(8.))
		// The row keeps its name's look while it is changed, as every row in Settings names itself.
		.child(Words::new("Start command", Role::Section, tokens.text.one).named(PAGE, "command-label"))
		.child(cmd_field)
		.child(Words::new("Leave blank to use godspeed's default start command.", Role::Ui, tokens.text.two).named(PAGE, "command-hint").wraps())
		.child(h_flex().w_full().items_center().justify_between().gap(px(8.)).child(reset_btn).child(h_flex().gap(px(8.)).child(cancel_btn).child(save_btn)))
		.into_any_element()
}
