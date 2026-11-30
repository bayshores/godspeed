//! Shared Quiet agent setup cards (`draw_agent_card` and `draw_agent_compact`).
//!
//! Used by Settings → Teacher (with footer rows for teacher name, folder, and start command),
//! Onboarding, and Ask/job failure compact recovery.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px};
use gs_core::spaces::agent_folder::FolderAgent;

pub(crate) use super::agent_card_state::AgentSetupState;
use crate::derive::settings_agent::{CardRow, RowKey, RowMark, SigningPanel, agent_label, agent_ready, card_rows, compact_card};
use crate::kit::choice::{ChoiceOption, SelectSpec, segmented, select};
use crate::kit::field::field;
use crate::kit::keys;
use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::records::settings_agent::AgentModelOption;

const PAGE: &str = "agent";

/// Renders the full Quiet agent setup card (agent switcher, status rows, model picker, optional footer).
#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "mounted by Settings Teacher and Onboarding; verified in layout_check::screens_settings_agent"))]
pub(crate) fn draw_agent_card(state: &Entity<AgentSetupState>, foot: Option<AnyElement>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (agent, rows, show_model, model_list, saved_model, error, busy, copied) = {
		let s = state.read(cx);
		let health = s.health.as_ref();
		let update = s.update.as_ref().or_else(|| health.and_then(|h| h.update.as_ref()));
		let agent = s.current_agent();
		let rows = card_rows(health, update);
		let models = s.models.as_ref().filter(|m| m.agent == agent).map(|m| m.models.clone()).unwrap_or_default();
		let show_model = agent_ready(health) && !models.is_empty();
		let saved = s.folder.as_ref().and_then(|f| f.saved_model(agent)).map(str::to_owned);
		(agent, rows, show_model, models, saved, s.error.clone(), s.busy, s.copied)
	};

	let picked = usize::from(agent == FolderAgent::Codex);
	let pick_state = state.clone();
	let switcher = segmented(
		"agent-picker",
		PAGE,
		FolderAgent::ALL.iter().map(|a| ChoiceOption { id: format!("pick-{}", a.name()).into(), label: agent_label(*a).into() }).collect(),
		picked,
		Rc::new(move |idx, _, cx| {
			let next = if idx == 1 { FolderAgent::Codex } else { FolderAgent::Claude };
			pick_state.update(cx, |s, cx| s.pick_agent(next, cx));
		}),
		window,
		cx,
	);

	let drawn_rows: Vec<AnyElement> = rows.into_iter().map(|row| draw_card_row(state, row, busy, copied, window, cx)).collect();
	let model_row = show_model.then(|| draw_model_row(state, &model_list, saved_model.as_deref(), window, cx));
	let tokens = &cx.look().tokens;
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.status.wrong).named(PAGE, "error").wraps());
	let foot_box = foot.map(|el| v_flex().w_full().pt(px(14.)).gap(px(12.)).child(div().w_full().h(px(1.)).bg(tokens.surface.track)).child(el));

	v_flex()
		.id(reg("agent:card"))
		.w_full()
		.gap(px(14.))
		.child(h_flex().w_full().items_center().justify_between().gap(px(12.)).child(switcher))
		.child(v_flex().w_full().gap(px(10.)).children(drawn_rows))
		.children(model_row)
		.children(err_el)
		.children(foot_box)
		.test_support()
		.into_any_element()
}

/// Renders the one-sentence compact agent card shown on Ask or failed jobs when the agent cannot run.
#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "mounted by Ask and job failure surfaces; verified in layout_check::screens_settings_agent"))]
pub(crate) fn draw_agent_compact(state: &Entity<AgentSetupState>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let (compact, error, busy, copied) = {
		let s = state.read(cx);
		let health = s.health.as_ref();
		let update = s.update.as_ref().or_else(|| health.and_then(|h| h.update.as_ref()));
		(compact_card(health, update)?, s.error.clone(), s.busy, s.copied)
	};
	let row = compact.row;
	let keys_row = draw_row_keys(state, "compact", &row.keys, busy, cx);
	let signing_el = row.signing.map(|panel| draw_signing_panel(state, "compact", panel, busy, window, cx));
	let cmd_el = row.run_command.map(|cmd| draw_run_command(state, "compact", cmd, copied, cx));
	let tokens = &cx.look().tokens;
	let tip_el = row.tip.map(|tip| Words::new(tip, Role::Ui, tokens.text.three).named(PAGE, "compact-tip").wraps());
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.status.wrong).named(PAGE, "compact-error").wraps());

	Some(
		v_flex()
			.id(reg("agent:compact"))
			.w_full()
			.p(px(14.))
			.gap(px(10.))
			.rounded(tokens.radius.raised)
			.bg(tokens.surface.hover)
			.child(
				h_flex()
					.w_full()
					.items_center()
					.justify_between()
					.gap(px(12.))
					.child(div().flex_1().min_w_0().child(Words::new(compact.sentence, Role::Body, tokens.text.one).named(PAGE, "compact-sentence").wraps()))
					.children(keys_row),
			)
			.children(tip_el)
			.children(signing_el)
			.children(cmd_el)
			.children(err_el)
			.test_support()
			.into_any_element(),
	)
}

fn draw_mark(mark: RowMark, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let box_el = div().size(px(16.)).flex_none().flex().items_center().justify_center();
	match mark {
		RowMark::Tick => box_el.child(Icon::new(IconName::Check).size(px(14.)).text_color(tokens.status.right)).into_any_element(),
		RowMark::Busy => {
			if cx.reduce_motion() {
				box_el.child(div().size(px(6.)).rounded(px(3.)).bg(tokens.text.three)).into_any_element()
			} else {
				box_el.child(Spinner::new().color(tokens.text.two).with_size(px(13.))).into_any_element()
			}
		}
		RowMark::Need => box_el.child(div().size(px(7.)).rounded(px(4.)).bg(tokens.status.wrong)).into_any_element(),
		RowMark::Wait => box_el.child(div().size(px(7.)).rounded(px(4.)).bg(tokens.status.soon)).into_any_element(),
		RowMark::None => box_el.child(div().size(px(6.)).rounded(px(3.)).bg(tokens.text.four)).into_any_element(),
	}
}

fn draw_card_row(state: &Entity<AgentSetupState>, row: CardRow, busy: bool, copied: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let id = row.id;
	let keys_row = draw_row_keys(state, id, &row.keys, busy, cx);
	let signing_el = row.signing.map(|panel| draw_signing_panel(state, id, panel, busy, window, cx));
	let cmd_el = row.run_command.map(|cmd| draw_run_command(state, id, cmd, copied, cx));
	let mark = draw_mark(row.mark, cx);
	let tokens = &cx.look().tokens;
	let fact_el = row.fact.map(|fact| Words::new(fact, Role::Ui, tokens.text.two).named(PAGE, &format!("{id}-fact")).cut());
	let note_el = row.note.map(|note| Words::new(note, Role::Ui, tokens.status.right).named(PAGE, &format!("{id}-note")));
	let tip_el = row.tip.map(|tip| Words::new(tip, Role::Ui, tokens.text.three).named(PAGE, &format!("{id}-tip")).wraps());

	v_flex()
		.w_full()
		.gap(px(6.))
		.child(
			h_flex()
				.w_full()
				.min_h(px(28.))
				.items_center()
				.justify_between()
				.gap(px(10.))
				.child(
					h_flex()
						.flex_1()
						.min_w_0()
						.items_center()
						.gap(px(8.))
						.child(mark)
						.child(Words::new(row.name, Role::Body, tokens.text.one).named(PAGE, &format!("{id}-name")))
						.children(fact_el)
						.children(note_el),
				)
				.children(keys_row),
		)
		.children(tip_el.map(|el| div().pl(px(24.)).w_full().child(el)))
		.children(signing_el.map(|el| div().pl(px(24.)).w_full().child(el)))
		.children(cmd_el.map(|el| div().pl(px(24.)).w_full().child(el)))
		.into_any_element()
}

fn draw_row_keys(state: &Entity<AgentSetupState>, prefix: &str, row_keys: &[RowKey], busy: bool, cx: &App) -> Option<AnyElement> {
	if row_keys.is_empty() {
		return None;
	}
	let buttons: Vec<AnyElement> = row_keys
		.iter()
		.enumerate()
		.map(|(i, key)| draw_action_key(state, &format!("{prefix}-key-{i}"), key.clone(), i == 0 && !matches!(key, RowKey::Cancel), busy, cx))
		.collect();
	Some(h_flex().flex_none().items_center().gap(px(8.)).children(buttons).into_any_element())
}

fn draw_action_key(state: &Entity<AgentSetupState>, thing: &str, key: RowKey, primary: bool, busy: bool, cx: &App) -> AnyElement {
	let label = key.label();
	let mut btn = if matches!(key, RowKey::Cancel) || !primary { keys::quiet(PAGE, thing, label, cx) } else { keys::plain(PAGE, thing, label, cx) };
	if busy {
		return btn.opacity(0.6).into_any_element();
	}
	let state = state.clone();
	btn = btn.on_click(move |_, _, cx| match &key {
		RowKey::Open { href, .. } => cx.open_url(href),
		RowKey::Login { .. } => state.update(cx, AgentSetupState::start_login),
		RowKey::Cancel => state.update(cx, AgentSetupState::cancel_login),
		RowKey::Update { .. } => state.update(cx, AgentSetupState::start_update),
		RowKey::Check => state.update(cx, AgentSetupState::check_again),
	});
	btn.into_any_element()
}

fn draw_signing_panel(state: &Entity<AgentSetupState>, prefix: &str, panel: SigningPanel, busy: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let code_box = panel.takes_code.then(|| {
		let input = state.read(cx).code_input.clone();
		let send_state = state.clone();
		let mut send_btn = keys::main(PAGE, &format!("{prefix}-send-code"), "Send", cx);
		if busy {
			send_btn = send_btn.opacity(0.6);
		} else {
			send_btn = send_btn.on_click(move |_, window, cx| send_state.update(cx, |s, cx| s.send_code(window, cx)));
		}
		h_flex()
			.w_full()
			.items_center()
			.gap(px(8.))
			.child(div().flex_1().min_w_0().child(field(PAGE, &format!("{prefix}-code"), &input, None, window, cx)))
			.child(send_btn)
	});
	let action_keys = draw_row_keys(state, &format!("{prefix}-sign"), &panel.keys, busy, cx);
	v_flex().w_full().gap(px(8.)).children(code_box).children(action_keys).into_any_element()
}

fn draw_run_command(state: &Entity<AgentSetupState>, prefix: &str, command: String, copied: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let copy_state = state.clone();
	let cmd_copy = command.clone();
	let copy_btn = keys::quiet(PAGE, &format!("{prefix}-copy-cmd"), if copied { "Copied" } else { "Copy" }, cx)
		.on_click(move |_, _, cx| copy_state.update(cx, |s, cx| s.copy_command(cmd_copy.clone(), cx)));
	v_flex()
		.w_full()
		.gap(px(6.))
		.child(Words::new("Or run this in Terminal:", Role::Ui, tokens.text.three).named(PAGE, &format!("{prefix}-cmd-label")))
		.child(
			h_flex()
				.w_full()
				.items_center()
				.justify_between()
				.gap(px(8.))
				.px(px(10.))
				.py(px(6.))
				.rounded(tokens.radius.field)
				.bg(tokens.surface.frame)
				.child(div().flex_1().min_w_0().child(Words::new(command, Role::Code, tokens.text.one).named(PAGE, &format!("{prefix}-cmd")).cut()))
				.child(copy_btn),
		)
		.into_any_element()
}

fn draw_model_row(state: &Entity<AgentSetupState>, models: &[AgentModelOption], saved: Option<&str>, window: &mut Window, cx: &mut App) -> AnyElement {
	let default_name = models.iter().find(|m| m.is_default).map(|m| m.name.as_str());
	let default_label = match default_name {
		Some(name) => format!("Default ({name})"),
		None => "Default".to_owned(),
	};
	let mut options = vec![ChoiceOption { id: "model-default".into(), label: default_label.into() }];
	let mut ids: Vec<Option<String>> = vec![None];
	for m in models {
		options.push(ChoiceOption { id: format!("model-{}", m.id).into(), label: m.name.clone().into() });
		ids.push(Some(m.id.clone()));
	}
	let picked = saved.and_then(|s| models.iter().position(|m| m.id == s).map(|i| i + 1)).or(Some(0));
	let pick_state = state.clone();
	let control = select(
		SelectSpec { id: "agent-model".into(), page: PAGE, thing: "model".into(), placeholder: "Default".into(), options, picked },
		Rc::new(move |idx, _, cx| {
			let choice = ids.get(idx).cloned().flatten();
			pick_state.update(cx, |s, cx| s.pick_model(choice, cx));
		}),
		window,
		cx,
	);
	let tokens = &cx.look().tokens;
	h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(16.))
		.child(Words::new("Model", Role::Body, tokens.text.two).named(PAGE, "model-label"))
		.child(div().w(px(220.)).flex_none().child(control))
		.into_any_element()
}
