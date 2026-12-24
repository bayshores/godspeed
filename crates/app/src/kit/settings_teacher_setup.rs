//! The Setup card of Settings → Teacher, folded shut until asked for: the godspeed folder, the
//! start command, the terminal command and the full instructions.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px};

use super::settings_teacher::PAGE;
use crate::derive::settings_agent::takes_code;
use crate::kit::command_copy::command_copy_key;
use crate::kit::field::field;
use crate::kit::fold::{FoldSpec, fold};
use crate::kit::keys;
use crate::kit::settings::settings_row;
use crate::kit::settings_teaching::card_shell;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide_open;
use crate::derive::settings_agent::instruction_parts;
use crate::os::terminal_command::CommandState;
use crate::pages::settings_teacher::SettingsTeacherPage;
use crate::pages::settings_teaching::SettingsTeachingPage;

/// The card: its head, one quiet line naming what is inside while it is shut, and its rows.
pub(super) fn draw_setup(page: &Entity<SettingsTeacherPage>, teaching: &Entity<SettingsTeachingPage>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (open, busy, error, has_terminal) = {
		let s = page.read(cx);
		(s.setup_open, s.busy, s.error.clone(), s.terminal_command != CommandState::Unavailable)
	};
	let rows = v_flex()
		.w_full()
		.child(draw_folder_row(page, busy, cx))
		.child(draw_start_command_row(page, busy, window, cx))
		.children(draw_terminal_row(page, busy, cx))
		.child(draw_instructions_row(page, teaching, cx))
		.children(error.map(|msg| Words::new(msg, Role::Ui, cx.look().tokens.error_ink()).named(PAGE, "error").wraps()));
	let inside = if has_terminal { "Folder, start command, terminal command, full instructions" } else { "Folder, start command, full instructions" };
	let inside = Words::new(inside, Role::Ui, cx.look().tokens.text.two).named(PAGE, "setup-inside").wraps();
	let toggle = page.clone();
	let spec = FoldSpec { page: PAGE, thing: "setup".into(), motion_key: "settings-teacher:setup".into(), title: "Setup".into(), count: None, open, card: true };
	let folded = fold(spec, rows, move |_, _, cx| toggle.update(cx, SettingsTeacherPage::toggle_setup), window, cx);
	card_shell("settings-teacher:setup-card", cx)
		.child(folded)
		// The line gives way as the rows it names come out.
		.child(glide_open("settings-teacher:setup-inside", !open, div().w_full().pt(px(4.)).child(inside), window, cx))
		.test_support()
		.into_any_element()
}

fn draw_folder_row(page: &Entity<SettingsTeacherPage>, busy: bool, cx: &App) -> AnyElement {
	let short = page.read(cx).agent_setup.read(cx).folder.as_ref().map(|f| f.short.clone()).unwrap_or_default();
	let folder_page = page.clone();
	let change = keys::quiet(PAGE, "change-folder", "Change folder", cx)
		.disabled(busy)
		.on_click(move |_, _, cx| folder_page.update(cx, SettingsTeacherPage::pick_folder_dialog));
	let label = if short.is_empty() { "Not set".to_owned() } else { short };
	let path = Words::new(label, Role::Ui, cx.look().tokens.text.two).named(PAGE, "folder-path").wraps();
	let value = h_flex().min_w_0().items_center().gap(px(12.)).child(div().min_w_0().child(path)).child(change);
	settings_row("folder", "Folder", None, value.into_any_element(), cx)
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

fn draw_start_command_row(page: &Entity<SettingsTeacherPage>, busy: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let (command_input, changing, current, asks_code) = {
		let s = page.read(cx);
		let setup = s.agent_setup.read(cx);
		let current = setup.folder.as_ref().and_then(|f| f.start_command(setup.current_agent())).map(str::to_owned);
		(s.command_input.clone(), s.changing_command.is_some(), current, setup.health.as_ref().is_some_and(takes_code))
	};
	if !changing {
		let open_page = page.clone();
		let edit_btn = keys::quiet(PAGE, "edit-command", "Change", cx)
			.disabled(busy)
			.on_click(move |_, window, cx| open_page.update(cx, |p, cx| p.open_command_editor(window, cx)));
		let display = current.unwrap_or_else(|| "Default".to_owned());
		let value = h_flex().items_center().gap(px(12.)).child(Words::new(display, Role::Code, cx.look().tokens.text.two).named(PAGE, "command-value").cut()).child(edit_btn);
		return settings_row("command", "Start command", None, value.into_any_element(), cx);
	}

	let cmd_field = field(PAGE, "command", "Start command", &command_input, None, window, cx);
	let save_page = page.clone();
	let reset_page = page.clone();
	let cancel_page = page.clone();
	// While the sign-in asks for its code, Send is the lit key and Save stays plain.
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
		.py(px(14.))
		// The row keeps its name's look while it is changed, as every row in Settings names itself.
		.child(Words::new("Start command", Role::Section, tokens.text.one).named(PAGE, "command-label"))
		.child(cmd_field)
		.child(Words::new("Leave blank to use godspeed's default start command.", Role::Ui, tokens.text.two).named(PAGE, "command-hint").wraps())
		.child(h_flex().w_full().items_center().justify_between().gap(px(8.)).child(reset_btn).child(h_flex().gap(px(8.)).child(cancel_btn).child(save_btn)))
		.into_any_element()
}

/// The way into the texts the teacher reads before every lesson.
fn draw_instructions_row(page: &Entity<SettingsTeacherPage>, teaching: &Entity<SettingsTeachingPage>, cx: &App) -> AnyElement {
	let teacher = page.read(cx).teacher_name.clone();
	let changed = teaching.read(cx).segments.ready().is_some_and(|segs| instruction_parts(segs).iter().any(|seg| seg.override_text.is_some()));
	let hint = format!("What {teacher} reads before every lesson.{}", if changed { " You changed these." } else { "" });
	let open_page = teaching.clone();
	let edit = keys::quiet(PAGE, "edit-instructions", "Edit", cx).on_click(move |_, window, cx| open_page.update(cx, |p, cx| p.open_instructions(window, cx)));
	settings_row("full-instructions", "Full instructions", Some(hint.into()), edit.into_any_element(), cx)
}
