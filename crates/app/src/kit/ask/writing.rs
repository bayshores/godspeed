//! Ask's part of the shared writing row: its Stop and Send keys, the upward model picker, and its
//! failure sentence with the key that tries again or reloads.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, SharedString, Window, px};

use super::PAGE;
use crate::derive::talk::{TalkRetry, talk_error};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::menu::{self, MenuItem, MenuLead};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words};
use crate::kit::writing_row::{self, Failure, RowKey, WritingRow, row_key};
use crate::kit::ctl;
use crate::look::ActiveLook as _;
use crate::pages::ask::AskModel;

/// Ask's writing row with `leading` at its left (the space picker on a new chat, Ideas in an open
/// one), then the model picker, Stop while the teacher works, and Send.
pub(crate) fn writing_row(model: &AskModel, leading: Option<AnyElement>, window: &mut Window, cx: &mut App) -> AnyElement {
	let failure = model.failure.as_ref().map(|raw| {
		let (sentence, retry) = talk_error(raw);
		let retry = retry.map(|kind| {
			let reload_only = kind == TalkRetry::Read;
			let ask = model.ask.clone();
			RowKey {
				thing: "retry",
				words: if reload_only { "Reload" } else { "Try again" }.into(),
				bright: !model.can_send,
				off: false,
				on_press: Rc::new(move |_, cx| ask.update(cx, |page, cx| page.retry_turn(reload_only, cx))),
			}
		});
		Failure { sentence, retry }
	});
	let mut trailing: Vec<AnyElement> = model_key(model, window, cx).into_iter().collect();
	if model.running {
		let ask = model.ask.clone();
		trailing.push(row_key(PAGE, RowKey { thing: "stop", words: "Stop".into(), bright: false, off: false, on_press: Rc::new(move |_, cx| ask.update(cx, |page, cx| page.stop_turn(cx))) }, window, cx));
	}
	let ask = model.ask.clone();
	trailing.push(row_key(PAGE, RowKey { thing: "send", words: "Send".into(), bright: model.can_send, off: !model.can_send, on_press: Rc::new(move |_, cx| ask.update(cx, |page, cx| page.submit_box(cx))) }, window, cx));
	writing_row::writing_row(WritingRow { page: PAGE, writing: model.writing.clone().into_any_element(), leading, trailing, failure, dim: !model.health.askable }, window, cx)
}

/// Model picker button opening upward above the writing row (`Anchor::BottomRight`): the agent's
/// models, then under an "Effort" heading the current model's effort levels, which hold for this
/// chat only.
fn model_key(model: &AskModel, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if model.models.is_empty() {
		return None;
	}
	let label = model.current_model_label.clone().unwrap_or_else(|| "Model".into());
	let tokens = &cx.look().tokens;
	let trigger = Key::new(ctl(PAGE, "model"), KeyKind::Flat)
		.h(tokens.size.key)
		.px(px(10.))
		.gap(px(4.))
		.child(Words::new(label, Role::Key, tokens.text.two).named(PAGE, "model").cut())
		.child(PixelIcon::new(PixelGlyph::Chevron).rotate(270).color(tokens.text.three));

	let active_id = model.current_model_id.as_deref();
	let items: Vec<MenuItem> = model
		.models
		.iter()
		.enumerate()
		.map(|(at, option)| {
			let picked = active_id.map_or(option.is_default, |id| id == option.id);
			let (ask, next_id) = (model.ask.clone(), SharedString::from(option.id.clone()));
			MenuItem {
				id: SharedString::from(format!("ask-model-{at}")),
				lead: if picked { MenuLead::Icon(IconName::Check) } else { MenuLead::Blank },
				label: option.name.clone().into(),
				hint: None,
				tip: None,
				danger: false,
				on_pick: Rc::new(move |_, cx| ask.update(cx, |page, cx| page.pick_model(next_id.clone(), cx))),
			}
		})
		.chain(model.efforts.iter().enumerate().map(|(at, choice)| {
			let (ask, level) = (model.ask.clone(), choice.level.clone().map(SharedString::from));
			MenuItem {
				id: SharedString::from(format!("ask-effort-{at}")),
				lead: if at == model.effort_picked { MenuLead::Icon(IconName::Check) } else { MenuLead::Blank },
				label: choice.label.clone().into(),
				hint: None,
				tip: None,
				danger: false,
				on_pick: Rc::new(move |_, cx| ask.update(cx, |page, cx| page.pick_effort(level.clone(), cx))),
			}
		}))
		.collect();

	let first_effort = model.models.len();
	Some(if model.efforts.is_empty() {
		menu::menu("ask-model", trigger, Anchor::BottomRight, items, window, cx)
	} else {
		menu::menu_headed("ask-model", trigger, Anchor::BottomRight, items, (first_effort, "Effort".into()), window, cx)
	})
}
