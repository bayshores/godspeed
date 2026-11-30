//! `v0.6.83` `.lh-popup` corner notice for retired setups left on the computer (the old Claude
//! Code plugin or the old Codex MCP config entry) with `Remove old setup` and `Dismiss` actions.
//! Uses `tokens.bar.*` dark pop-up tones for contrast on both dark Graphite and light Paper.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, SharedString, TestSupportExt as _, px};

use super::keys::{Key, KeyKind};
use super::popup::OnAction;
use super::update_banner::BANNER_WIDTH;
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::look::ActiveLook as _;

const PAGE: &str = "old-setup";

/// Sentences describing what remains of the retired Claude Code plugin or Codex MCP block.
pub(crate) fn old_setup_lines(plugin: bool, codex: bool, short: &str) -> Vec<String> {
	let mut lines = Vec::new();
	if plugin {
		lines.push(format!("The old godspeed plugin is still on this computer. It lets Claude Code chats outside {short} use godspeed."));
	}
	if codex {
		lines.push(format!("An old godspeed entry is still in Codex's settings. It lets Codex chats outside {short} use godspeed."));
	}
	lines
}

/// Confirmation sentence shown after removing the retired setup.
pub(crate) fn removed_note(plugin: bool, codex: bool) -> String {
	let chats = match (plugin, codex) {
		(true, true) => "Claude Code and Codex",
		(true, false) => "Claude Code",
		(false, true) => "Codex",
		(false, false) => "agent",
	};
	format!("Removed. Restart any open {chats} chats to finish.")
}

fn split_sentence(text: &str) -> (&str, &str) {
	match text.find(". ") {
		Some(at) => (&text[..=at], &text[at + 2..]),
		None => (text, ""),
	}
}

/// State and callbacks needed to draw the old-setup corner notice.
pub(crate) struct OldSetupNoticeModel {
	pub(crate) plugin: bool,
	pub(crate) codex: bool,
	pub(crate) short: SharedString,
	pub(crate) removed: Option<(bool, bool)>,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	pub(crate) on_remove: OnAction,
	pub(crate) on_dismiss: OnAction,
}

/// Draws the `.lh-popup` corner card when a retired setup was detected (or just removed).
pub(crate) fn old_setup_notice(model: OldSetupNoticeModel, max_w: Pixels, cx: &App) -> Option<AnyElement> {
	let lines = old_setup_lines(model.plugin, model.codex, model.short.as_ref());
	if lines.is_empty() && model.removed.is_none() {
		return None;
	}
	let tokens = &cx.look().tokens;
	let bar = &tokens.bar;
	let width = max_w.min(px(BANNER_WIDTH));

	let (title, body_lines): (String, Vec<String>) = if let Some((p, c)) = model.removed {
		(removed_note(p, c), Vec::new())
	} else {
		let mut iter = lines.into_iter();
		let first = iter.next().unwrap_or_default();
		let (head, rest) = split_sentence(&first);
		let mut extra = Vec::new();
		if !rest.is_empty() {
			extra.push(rest.to_owned());
		}
		extra.extend(iter);
		(head.to_owned(), extra)
	};

	let body_els: Vec<AnyElement> = body_lines
		.into_iter()
		.enumerate()
		.map(|(i, line)| Words::new(line, Role::Ui, bar.muted).named(PAGE, &format!("body-{i}")).wraps().into_any_element())
		.collect();
	let err_el = model.error.map(|msg| Words::new(msg, Role::Ui, bar.wrong).named(PAGE, "error").wraps());

	let actions = if model.removed.is_some() {
		let on_dismiss = model.on_dismiss;
		let ok_btn = Key::new(ctl(PAGE, "ok"), KeyKind::Bar)
			.fill(bar.ink)
			.h(tokens.size.small_key)
			.px(px(12.))
			.child(Words::new("OK", Role::Key, bar.fill).named(PAGE, "ok"))
			.on_click(move |_, window, cx| on_dismiss(window, cx));
		h_flex().w_full().justify_end().pt(px(4.)).child(ok_btn)
	} else {
		let on_dismiss = model.on_dismiss;
		let on_remove = model.on_remove;
		let dismiss = Key::new(ctl(PAGE, "dismiss"), KeyKind::Bar)
			.h(tokens.size.small_key)
			.px(px(10.))
			.child(Words::new("Dismiss", Role::Key, bar.muted).named(PAGE, "dismiss"))
			.on_click(move |_, window, cx| on_dismiss(window, cx));
		let mut remove = Key::new(ctl(PAGE, "remove"), KeyKind::Bar)
			.fill(bar.ink)
			.h(tokens.size.small_key)
			.px(px(12.))
			.child(Words::new(if model.busy { "Removing…" } else { "Remove old setup" }, Role::Key, bar.fill).named(PAGE, "remove"));
		if model.busy {
			remove = remove.opacity(0.5);
		} else {
			remove = remove.on_click(move |_, window, cx| on_remove(window, cx));
		}
		h_flex().w_full().justify_end().gap(px(8.)).pt(px(4.)).child(dismiss).child(remove)
	};

	Some(
		v_flex()
			.id(reg("old-setup-notice"))
			.w(width)
			.px(px(18.))
			.py(px(16.))
			.gap(px(8.))
			.bg(bar.fill)
			.border_1()
			.border_color(bar.rim)
			.rounded(tokens.card.radius)
			.occlude()
			.child(Words::new(title, Role::Section, bar.ink).named(PAGE, "title").wraps())
			.children(body_els)
			.children(err_el)
			.child(actions)
			.test_support()
			.into_any_element(),
	)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn old_setup_copy_matches_plugin_and_codex_combinations() {
		assert!(old_setup_lines(false, false, "~/godspeed").is_empty());
		let both = old_setup_lines(true, true, "~/godspeed");
		assert_eq!(both.len(), 2);
		assert!(both[0].contains("Claude Code chats outside ~/godspeed"));
		assert!(both[1].contains("Codex chats outside ~/godspeed"));
		assert_eq!(removed_note(true, false), "Removed. Restart any open Claude Code chats to finish.");
		assert_eq!(removed_note(false, true), "Removed. Restart any open Codex chats to finish.");
		assert_eq!(removed_note(true, true), "Removed. Restart any open Claude Code and Codex chats to finish.");
	}
}
