//! Compact setup card shown above the Ask writing row whenever the picked agent needs
//! sign-in, an update, installation, or is mid-login/update.

use std::rc::Rc;

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};

use gs_core::spaces::agent_folder::FolderAgent;

use crate::derive::settings_agent::SetupFix;
use crate::kit::agent_card::{AgentSwitcher, agent_switcher};
use crate::kit::ask::PAGE;
use crate::kit::field::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::ask::SetupCard;

/// Renders the setup card when the picked agent is unhealthy or running sign-in/update; `None` when
/// ready and quiet.
pub(crate) fn setup_foot(model: &SetupCard, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let health = &model.health;
	// The failure stays up while the agent is checked again. While the agent runs, a switch that was
	// not saved is said in the model card, where it was made.
	let show = health.title.is_some()
		|| health.login_url.is_some()
		|| health.updating.is_some()
		|| health.login_failed.is_some()
		|| health.update_failed.is_some()
		|| (model.error.is_some() && !model.runs);
	if !show {
		return None;
	}

	let agent = FolderAgent::from_name(&health.agent).unwrap_or(FolderAgent::Claude);
	let label = agent.label();
	let title: SharedString = if let Some(updating) = &health.updating {
		updating.clone()
	} else if health.login_url.is_some() {
		format!("Finish signing in to {label} in your browser.").into()
	} else {
		health.title.clone().unwrap_or_else(|| format!("{label} needs attention.").into())
	};

	let error_line = model
		.error
		.clone()
		.or_else(|| health.login_failed.clone())
		.or_else(|| health.update_failed.clone());
	let detail_line = health.update_line.clone().or_else(|| health.detail.clone());

	let setup = model.setup.clone();
	let switcher = agent_switcher(
		AgentSwitcher {
			segmented_id: "ask-agent-picker",
			page: PAGE,
			id_prefix: "setup-pick-",
			agent,
			busy: model.busy,
			fill: false,
			on_pick: Rc::new(move |next, _, cx| setup.update(cx, |setup, cx| setup.pick_agent(next, cx))),
		},
		window,
		cx,
	);

	let code_row = health.login_takes_code.then(|| {
		let input = field(PAGE, "login-code", &model.code_input, None, window, cx);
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
				Key::new(ctl(PAGE, "login-submit"), KeyKind::Tile)
					.h(tokens.size.key)
					.px(tokens.space.key_side)
					.disabled(model.busy)
					.child(Words::new("Submit code", Role::MainKey, tokens.text.on_main).named(PAGE, "login-submit"))
					.on_click(move |_, window, cx| ask_submit.update(cx, |page, cx| page.submit_login_code(window, cx))),
			)
			.child(keys::quiet(PAGE, "login-cancel", "Cancel", cx).disabled(model.busy).on_click(move |_, _, cx| ask_cancel.update(cx, |page, cx| page.cancel_setup_login(cx))))
	});

	let fix_key = if health.login_url.is_some() && !health.login_takes_code {
		let ask = model.ask.clone();
		let tokens = &cx.look().tokens;
		Some(
			Key::new(ctl(PAGE, "setup-cancel"), KeyKind::Tile)
				.h(tokens.size.key)
				.px(tokens.space.key_side)
				.disabled(model.busy)
				.child(Words::new("Cancel sign-in", Role::Key, tokens.text.one).named(PAGE, "setup-cancel"))
				.on_click(move |_, _, cx| ask.update(cx, |page, cx| page.cancel_setup_login(cx))),
		)
	} else if health.updating.is_some() {
		None
	} else {
		health.fix.as_ref().map(|fix| fix_button(model, "setup-fix", fix, cx))
	};
	let first_key = health.first.as_ref().map(|first| fix_button(model, "setup-first", first, cx));

	let tokens = &cx.look().tokens;
	let actions = fix_key.map(|key| h_flex().w_full().flex_wrap().items_center().gap(px(8.)).children(first_key).child(key));

	Some(
		sheet(cx)
			.id(reg("study:setup-foot"))
			.w_full()
			.flex()
			.flex_col()
			.px(px(18.))
			.py(px(16.))
			.gap(px(10.))
			.child(h_flex().w_full().items_center().child(switcher))
			.child(Words::new(title, Role::Section, tokens.text.one).named(PAGE, "setup-title").wraps())
			.children(detail_line.map(|line| Words::new(line, Role::Ui, tokens.text.two).named(PAGE, "setup-detail").wraps()))
			.children(error_line.map(|err| Words::new(err, Role::Ui, tokens.error_ink()).named(PAGE, "setup-error").wraps()))
			.children(code_row)
			.children(actions)
			.test_support()
			.into_any_element(),
	)
}

/// The key named `thing` that does `fix`, off while the setup runs something. A page still opens then.
fn fix_button(model: &SetupCard, thing: &str, fix: &SetupFix, cx: &App) -> Key {
	let ask = model.ask.clone();
	let tokens = &cx.look().tokens;
	// The key of what comes first is the main one then.
	let (install_role, install_ink) = if model.health.first.is_some() { (Role::Key, tokens.text.one) } else { (Role::MainKey, tokens.text.on_main) };
	let key = match fix {
		SetupFix::SignIn => Key::new(ctl(PAGE, thing), KeyKind::Tile)
			.h(tokens.size.key)
			.px(tokens.space.key_side)
			.child(Words::new("Sign in", Role::MainKey, tokens.text.on_main).named(PAGE, thing))
			.on_click(move |_, window, cx| ask.update(cx, |page, cx| page.start_setup_login(window, cx))),
		SetupFix::Update => Key::new(ctl(PAGE, thing), KeyKind::Tile)
			.h(tokens.size.key)
			.px(tokens.space.key_side)
			.child(Words::new("Update", Role::MainKey, tokens.text.on_main).named(PAGE, thing))
			.on_click(move |_, _, cx| ask.update(cx, |page, cx| page.start_setup_update(cx))),
		SetupFix::RunInstall => Key::new(ctl(PAGE, thing), KeyKind::Tile)
			.h(tokens.size.key)
			.px(tokens.space.key_side)
			.child(Words::new("Install", install_role, install_ink).named(PAGE, thing))
			.on_click(move |_, _, cx| ask.update(cx, |page, cx| page.start_setup_update(cx))),
		SetupFix::Open { label, link } => {
			let url = link.clone();
			Key::new(ctl(PAGE, thing), KeyKind::Tile)
				.h(tokens.size.key)
				.px(tokens.space.key_side)
				.child(Words::new(*label, Role::MainKey, tokens.text.on_main).named(PAGE, thing))
				.on_click(move |_, _, cx| ask.update(cx, |page, cx| page.open_setup_link(&url, cx)))
		}
		SetupFix::Recheck => Key::new(ctl(PAGE, thing), KeyKind::Tile)
			.h(tokens.size.key)
			.px(tokens.space.key_side)
			.child(Words::new("Check again", Role::Key, tokens.text.one).named(PAGE, thing))
			.on_click(move |_, _, cx| ask.update(cx, |page, cx| page.recheck_setup(cx))),
	};
	key.disabled(model.busy && !matches!(fix, SetupFix::Open { .. }))
}
