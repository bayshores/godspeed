//! The Ask page's writing row: a crisp notched input well (`WritingBox` + attachments),
//! optional Ideas pop-up trigger, upward `ModelKey` picker, Stop / Send row, and inline error well
//! with retry.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};

use super::PAGE;
use crate::derive::talk::{TalkRetry, talk_error};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::menu::{self, MenuItem, MenuLead};
use crate::kit::pixel;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::ask::AskModel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};

/// Renders the Ask writing row with an optional leading slot (`Ideas` popup trigger in active
/// chats), the upward model picker, `Stop` / `Send`, and any failure well above it.
pub(crate) fn writing_row(model: &AskModel, leading: Option<AnyElement>, window: &mut Window, cx: &mut App) -> AnyElement {
	let error_row = model.failure.as_ref().map(|raw| {
		let (sentence, retry) = talk_error(raw);
		let retry_key = retry.map(|kind| {
			let label = match kind {
				TalkRetry::Again => "Try again",
				TalkRetry::Read => "Reload",
			};
			let reload_only = kind == TalkRetry::Read;
			let ask = model.ask.clone();
			let tokens = &cx.look().tokens;
			let btn_kind = if model.can_send { KeyKind::Plain } else { KeyKind::Main };
			let fg = if btn_kind == KeyKind::Main { tokens.text.on_main } else { tokens.text.one };
			Key::new(ctl(PAGE, "retry"), btn_kind)
				.h(tokens.size.small_key)
				.px(px(12.))
				.child(Words::new(label, btn_kind.words_role(), fg).named(PAGE, "retry"))
				.on_click(move |_, _, cx| ask.update(cx, |page, cx| page.retry_turn(reload_only, cx)))
		});
		let tokens = &cx.look().tokens;
		h_flex()
			.id(reg("ask:error"))
			.w_full()
			.items_center()
			.gap(px(12.))
			.px(px(14.))
			.py(px(10.))
			.rounded(tokens.radius.field)
			.bg(tokens.surface.sheet)
			.border_1()
			.border_color(tokens.status.wrong.opacity(0.45))
			.child(div().flex_1().min_w_0().child(Words::new(sentence, Role::Ui, tokens.status.wrong).named(PAGE, "error").wraps()))
			.children(retry_key)
			.test_support()
	});

	let model_picker = model_key(model, window, cx);
	let stop_btn = model.running.then(|| {
		let ask = model.ask.clone();
		let tokens = &cx.look().tokens;
		Key::new(ctl(PAGE, "stop"), KeyKind::Plain)
			.h(tokens.size.key)
			.px(tokens.space.key_side)
			.child(Words::new("Stop", Role::Key, tokens.text.one).named(PAGE, "stop"))
			.on_click(move |_, _, cx| ask.update(cx, |page, cx| page.stop_turn(cx)))
	});
	let send_btn = {
		let ask = model.ask.clone();
		let enabled = model.can_send;
		let tokens = &cx.look().tokens;
		let (kind, fg) = if enabled { (KeyKind::Main, tokens.text.on_main) } else { (KeyKind::Plain, tokens.text.two) };
		Key::new(ctl(PAGE, "send"), kind)
			.h(tokens.size.key)
			.px(tokens.space.key_side)
			.when(!enabled, |k| k.opacity(0.5))
			.child(Words::new("Send", kind.words_role(), fg).named(PAGE, "send"))
			.on_click(move |_, _, cx| {
				if enabled {
					ask.update(cx, |page, cx| page.submit_box(cx));
				}
			})
	};

	let controls = h_flex()
		.w_full()
		.min_h(px(40.))
		.flex_none()
		.items_center()
		.gap(px(8.))
		.children(leading)
		.child(div().flex_1())
		.children(model_picker)
		.children(stop_btn)
		.child(send_btn);

	// A notched well, a step lighter than the sheet the Ask page sets it on.
	let box_card = div()
		.id(reg("ask:writing"))
		.relative()
		.w_full()
		.flex_none()
		.flex()
		.flex_col()
		.child(pixel::notched_backdrop(cx.look().tokens.surface.hover, None))
		.pt(px(12.))
		.px(px(16.))
		.pb(px(10.))
		.gap(px(8.))
		.when(!model.health.askable, |el| el.opacity(0.55))
		.child(div().id(ctl(PAGE, "writing")).w_full().child(model.writing.clone()).test_support())
		.child(controls)
		.test_support();

	v_flex().w_full().gap(px(10.)).children(error_row).child(box_card).into_any_element()
}

/// Model picker button opening upward above the writing row (`Anchor::BottomRight`).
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
			let picked = active_id.map_or(option.default, |id| id == option.id.as_ref());
			let (ask, next_id) = (model.ask.clone(), option.id.clone());
			MenuItem {
				id: SharedString::from(format!("ask-model-{at}")),
				lead: if picked { MenuLead::Icon(IconName::Check) } else { MenuLead::Blank },
				label: option.label.clone(),
				hint: None,
				tip: None,
				danger: false,
				on_pick: Rc::new(move |_, cx| ask.update(cx, |page, cx| page.pick_model(next_id.clone(), cx))),
			}
		})
		.collect();

	Some(menu::menu("ask-model", trigger, Anchor::BottomRight, items, window, cx))
}
