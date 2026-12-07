//! Compact setup card shown above the Ask writing row whenever the picked agent needs
//! sign-in, an update, installation, or is mid-login/update.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};

use gs_core::spaces::agent_folder::FolderAgent;

use crate::derive::settings_agent::{SetupFix, agent_label};
use crate::kit::ask::PAGE;
use crate::kit::field::field;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::ask::AskModel;

fn other_agent(agent: FolderAgent) -> (&'static str, &'static str) {
	match agent {
		FolderAgent::Claude => ("codex", agent_label(FolderAgent::Codex)),
		FolderAgent::Codex => ("claude", agent_label(FolderAgent::Claude)),
	}
}

/// Renders the setup card when the picked agent is unhealthy or running sign-in/update; `None` when
/// ready and quiet.
pub(crate) fn setup_foot(model: &AskModel, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let health = &model.health;
	let show = !health.askable
		|| health.login_url.is_some()
		|| health.updating
		|| health.login_failed.is_some()
		|| health.update_failed.is_some()
		|| model.setup_error.is_some();
	if !show {
		return None;
	}

	let agent = FolderAgent::from_name(&health.agent).unwrap_or(FolderAgent::Claude);
	let label = agent_label(agent);
	let (other_id, other_label) = other_agent(agent);
	let title: SharedString = if health.updating {
		let verb = if matches!(health.fix, Some(SetupFix::RunInstall)) { "Installing" } else { "Updating" };
		format!("{verb} {label}...").into()
	} else if health.login_url.is_some() {
		format!("Finish signing in to {label} in your browser.").into()
	} else {
		health.title.clone().unwrap_or_else(|| format!("{label} needs attention.").into())
	};

	let error_line = model
		.setup_error
		.clone()
		.or_else(|| health.login_failed.clone())
		.or_else(|| health.update_failed.clone());
	let detail_line = health.update_line.clone().or_else(|| health.detail.clone());

	let code_row = health.login_takes_code.then(|| {
		let input = field(PAGE, "login-code", &model.login_code_input, None, window, cx);
		let ask_submit = model.ask.clone();
		let ask_cancel = model.ask.clone();
		let tokens = &cx.look().tokens;
		h_flex()
			.w_full()
			.flex_wrap()
			.items_center()
			.gap(px(8.))
			.child(div().flex_1().min_w(px(180.)).child(input))
			.child(
				Key::new(ctl(PAGE, "login-submit"), KeyKind::Main)
					.h(tokens.size.key)
					.px(tokens.space.key_side)
					.when(model.setup_busy, |el| el.opacity(0.6))
					.child(Words::new("Submit code", Role::MainKey, tokens.text.on_main).named(PAGE, "login-submit"))
					.on_click(move |_, window, cx| ask_submit.update(cx, |page, cx| page.submit_login_code(window, cx))),
			)
			.child(
				Key::new(ctl(PAGE, "login-cancel"), KeyKind::Flat)
					.h(tokens.size.key)
					.px(tokens.space.key_side)
					.child(Words::new("Cancel", Role::Key, tokens.text.two).named(PAGE, "login-cancel"))
					.on_click(move |_, _, cx| ask_cancel.update(cx, |page, cx| page.cancel_setup_login(cx))),
			)
	});

	let fix_key = if health.login_url.is_some() && !health.login_takes_code {
		let ask = model.ask.clone();
		let tokens = &cx.look().tokens;
		Some(
			Key::new(ctl(PAGE, "setup-cancel"), KeyKind::Plain)
				.h(tokens.size.key)
				.px(tokens.space.key_side)
				.child(Words::new("Cancel sign-in", Role::Key, tokens.text.one).named(PAGE, "setup-cancel"))
				.on_click(move |_, _, cx| ask.update(cx, |page, cx| page.cancel_setup_login(cx))),
		)
	} else if health.updating {
		None
	} else {
		health.fix.as_ref().map(|fix| fix_button(model, fix, cx))
	};

	let ask_switch = model.ask.clone();
	let tokens = &cx.look().tokens;
	let switch_key = Key::new(ctl(PAGE, "setup-switch"), KeyKind::Flat)
		.h(tokens.size.key)
		.px(tokens.space.key_side)
		.child(Words::new(format!("Use {other_label}"), Role::Key, tokens.text.two).named(PAGE, "setup-switch"))
		.on_click(move |_, _, cx| ask_switch.update(cx, |page, cx| page.switch_agent(other_id, cx)));

	let actions = h_flex().w_full().flex_wrap().items_center().gap(px(8.)).children(fix_key).child(switch_key);

	Some(
		sheet(None, cx)
			.id(reg("study:setup-foot"))
			.w_full()
			.flex()
			.flex_col()
			.px(px(18.))
			.py(px(16.))
			.gap(px(8.))
			.child(Words::new(title, Role::Section, tokens.text.one).named(PAGE, "setup-title").wraps())
			.children(detail_line.map(|line| Words::new(line, Role::Ui, tokens.text.two).named(PAGE, "setup-detail").wraps()))
			.children(error_line.map(|err| Words::new(err, Role::Ui, tokens.status.wrong).named(PAGE, "setup-error").wraps()))
			.children(code_row)
			.child(actions)
			.test_support()
			.into_any_element(),
	)
}

fn fix_button(model: &AskModel, fix: &SetupFix, cx: &App) -> Key {
	let ask = model.ask.clone();
	let tokens = &cx.look().tokens;
	match fix {
		SetupFix::SignIn => Key::new(ctl(PAGE, "setup-fix"), KeyKind::Main)
			.h(tokens.size.key)
			.px(tokens.space.key_side)
			.child(Words::new("Sign in", Role::MainKey, tokens.text.on_main).named(PAGE, "setup-fix"))
			.on_click(move |_, _, cx| ask.update(cx, |page, cx| page.start_setup_login(cx))),
		SetupFix::Update => Key::new(ctl(PAGE, "setup-fix"), KeyKind::Main)
			.h(tokens.size.key)
			.px(tokens.space.key_side)
			.child(Words::new("Update", Role::MainKey, tokens.text.on_main).named(PAGE, "setup-fix"))
			.on_click(move |_, _, cx| ask.update(cx, |page, cx| page.start_setup_update(cx))),
		SetupFix::RunInstall => Key::new(ctl(PAGE, "setup-fix"), KeyKind::Main)
			.h(tokens.size.key)
			.px(tokens.space.key_side)
			.child(Words::new("Install", Role::MainKey, tokens.text.on_main).named(PAGE, "setup-fix"))
			.on_click(move |_, _, cx| ask.update(cx, |page, cx| page.start_setup_update(cx))),
		SetupFix::Install { link } => {
			let url = link.clone();
			Key::new(ctl(PAGE, "setup-fix"), KeyKind::Main)
				.h(tokens.size.key)
				.px(tokens.space.key_side)
				.child(Words::new("Install", Role::MainKey, tokens.text.on_main).named(PAGE, "setup-fix"))
				.on_click(move |_, _, cx| ask.update(cx, |page, cx| page.open_setup_link(&url, cx)))
		}
		SetupFix::Recheck => Key::new(ctl(PAGE, "setup-fix"), KeyKind::Plain)
			.h(tokens.size.key)
			.px(tokens.space.key_side)
			.child(Words::new("Check again", Role::Key, tokens.text.one).named(PAGE, "setup-fix"))
			.on_click(move |_, _, cx| ask.update(cx, |page, cx| page.recheck_setup(cx))),
	}
}
