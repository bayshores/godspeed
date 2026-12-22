//! Shared Quiet agent setup cards (`draw_agent_card` and `draw_agent_compact`).
//!
//! Used by Settings → Teacher, Onboarding, and Ask/job failure compact recovery.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::spaces::agent_folder::FolderAgent;

pub(crate) use super::agent_card_state::AgentSetupState;
use crate::derive::settings_agent::{CardRow, RowKey, RowMark, SigningPanel, agent_short_label, card_rows, compact_card};
use crate::kit::choice::{ChoiceOption, segmented};
use crate::kit::command_copy::command_copy_key;
use crate::kit::field::field;
use crate::kit::{keys, marks};
use crate::kit::reg;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;

const PAGE: &str = "agent";

pub(crate) type OnPickAgent = Rc<dyn Fn(FolderAgent, &mut Window, &mut App)>;

/// Configuration for the shared 3-way segmented agent switcher (`Claude | Codex | Antigravity`).
/// Each surface gives its own `segmented_id` so sliding-pill motion state never collides across
/// screens.
pub(crate) struct AgentSwitcher<'a> {
	pub(crate) segmented_id: &'a str,
	pub(crate) page: &'static str,
	pub(crate) id_prefix: &'a str,
	pub(crate) agent: FolderAgent,
	pub(crate) busy: bool,
	pub(crate) on_pick: OnPickAgent,
}

/// Shared 3-way segmented switcher (`Claude | Codex | Antigravity`) used on Settings, Onboarding,
/// the compact setup card, and Ask's setup foot.
pub(crate) fn agent_switcher(spec: AgentSwitcher<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let picked = FolderAgent::ALL.iter().position(|candidate| *candidate == spec.agent).unwrap_or(0);
	let options: Vec<ChoiceOption> = FolderAgent::ALL
		.iter()
		.map(|candidate| ChoiceOption {
			id: format!("{}{}", spec.id_prefix, candidate.name()).into(),
			label: agent_short_label(*candidate).into(),
		})
		.collect();
	let (busy, on_pick) = (spec.busy, spec.on_pick);
	segmented(
		spec.segmented_id,
		spec.page,
		options,
		picked,
		Rc::new(move |idx, window, cx| {
			if busy {
				return;
			}
			let Some(&next) = FolderAgent::ALL.get(idx) else { return };
			on_pick(next, window, cx);
		}),
		window,
		cx,
	)
}

/// The card's error line, left out when a row already says it: a sign-in that could not start is
/// kept on the Account row and also answered to the key that started it.
fn error_beside(error: Option<SharedString>, rows: &[CardRow]) -> Option<SharedString> {
	error.filter(|msg| rows.iter().all(|row| row.tip.as_deref() != Some(&**msg)))
}

/// Renders the full Quiet agent setup card (agent switcher and status rows).
pub(crate) fn draw_agent_card(state: &Entity<AgentSetupState>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (agent, rows, error, busy, copied) = {
		let s = state.read(cx);
		let health = s.health.as_ref();
		let update = s.update.as_ref().or_else(|| health.and_then(|h| h.update.as_ref()));
		let agent = s.current_agent();
		let rows = card_rows(health, update);
		let error = error_beside(s.error.clone(), &rows);
		(agent, rows, error, s.busy, s.copied)
	};

	let pick_state = state.clone();
	let switcher = agent_switcher(
		AgentSwitcher {
			segmented_id: "agent-picker",
			page: PAGE,
			id_prefix: "pick-",
			agent,
			busy,
			on_pick: Rc::new(move |next, _, cx| pick_state.update(cx, |s, cx| s.pick_agent(next, cx))),
		},
		window,
		cx,
	);

	let drawn_rows: Vec<AnyElement> = rows.into_iter().map(|row| draw_card_row(state, row, busy, copied, window, cx)).collect();
	let tokens = &cx.look().tokens;
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.error_ink()).named(PAGE, "error").wraps());
	// Its parts 16 px apart, the rows close with their own room.
	v_flex()
		.id(reg("agent:card"))
		.w_full()
		.gap(px(16.))
		.child(h_flex().w_full().items_center().justify_between().gap(px(12.)).child(switcher))
		.child(v_flex().w_full().children(drawn_rows))
		.children(err_el)
		.test_support()
		.into_any_element()
}

/// Renders the one-sentence compact agent card shown on Onboarding, Ask, or failed jobs when the agent cannot run.
pub(crate) fn draw_agent_compact(state: &Entity<AgentSetupState>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let (agent, compact, error, busy, copied) = {
		let s = state.read(cx);
		let health = s.health.as_ref();
		let update = s.update.as_ref().or_else(|| health.and_then(|h| h.update.as_ref()));
		(s.current_agent(), compact_card(health, update)?, s.error.clone(), s.busy, s.copied)
	};
	let row = compact.row;
	let error = error_beside(error, std::slice::from_ref(&row));
	let switch_state = state.clone();
	let switcher = agent_switcher(
		AgentSwitcher {
			segmented_id: "agent-picker-compact",
			page: PAGE,
			id_prefix: "compact-pick-",
			agent,
			busy,
			on_pick: Rc::new(move |next, _, cx| switch_state.update(cx, |s, cx| s.pick_agent(next, cx))),
		},
		window,
		cx,
	);
	let keys_row = draw_row_keys(state, "compact", &row.keys, busy, cx);
	let signing_el = row.signing.map(|panel| draw_signing_panel(state, "compact", panel, busy, window, cx));
	let cmd_el = row.run_command.map(|cmd| draw_run_command(state, "compact", cmd, copied, cx));
	let tokens = &cx.look().tokens;
	let tip_el = row.tip.map(|tip| Words::new(tip, Role::Ui, tokens.text.three).named(PAGE, "compact-tip").wraps());
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.error_ink()).named(PAGE, "compact-error").wraps());

	Some(
		sheet(cx)
			.id(reg("agent:compact"))
			.flex()
			.flex_col()
			.w_full()
			.px(px(20.))
			.py(px(16.))
			.gap(px(12.))
			.child(h_flex().w_full().items_center().child(switcher))
			.child(
				h_flex()
					.w_full()
					.flex_wrap()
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
				box_el.child(div().size(px(6.)).rounded(tokens.radius.square).bg(tokens.text.three)).into_any_element()
			} else {
				box_el.child(marks::spinner(tokens.text.two, px(13.))).into_any_element()
			}
		}
		RowMark::Need => box_el.child(div().size(px(7.)).rounded(tokens.radius.square).bg(tokens.status.wrong)).into_any_element(),
		RowMark::Wait => box_el.child(div().size(px(7.)).rounded(tokens.radius.square).bg(tokens.status.soon)).into_any_element(),
		RowMark::None => box_el.child(div().size(px(6.)).rounded(tokens.radius.square).bg(tokens.text.four)).into_any_element(),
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
		.py(px(8.))
		.gap(px(6.))
		.child(
			h_flex()
				.w_full()
				.min_h(px(40.))
				.items_center()
				.justify_between()
				.gap(px(12.))
				.child(
					h_flex()
						.flex_1()
						.min_w_0()
						.items_center()
						.gap(px(12.))
						.child(mark)
						.child(Words::new(row.name, Role::Section, tokens.text.one).named(PAGE, &format!("{id}-name")))
						.children(fact_el)
						.children(note_el),
				)
				.children(keys_row),
		)
		.children(tip_el.map(|el| div().pl(px(28.)).w_full().child(el)))
		.children(signing_el.map(|el| div().pl(px(28.)).w_full().child(el)))
		.children(cmd_el.map(|el| div().pl(px(28.)).w_full().child(el)))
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
		return btn.disabled(true).into_any_element();
	}
	let state = state.clone();
	btn = btn.on_click(move |_, _, cx| match &key {
		RowKey::Open { href, .. } => state.update(cx, |s, cx| s.open_link(href, cx)),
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
			send_btn = send_btn.disabled(true);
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
	let copy_btn = command_copy_key(PAGE, &format!("{prefix}-copy-cmd"), command.clone(), copied, move |cx| copy_state.update(cx, AgentSetupState::mark_copied), cx);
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
				.bg(tokens.surface.well)
				.child(div().flex_1().min_w_0().child(Words::new(command, Role::Code, tokens.text.one).named(PAGE, &format!("{prefix}-cmd")).cut()))
				.child(copy_btn),
		)
		.into_any_element()
}
