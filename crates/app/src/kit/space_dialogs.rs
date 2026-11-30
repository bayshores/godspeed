//! Quiet's Add space and Edit space dialogs (`space-dialog.tsx`), built on `kit::dialog`,
//! `kit::field`, and `kit::choice::segmented`.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::input::{InputState, Textarea};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Focusable as _, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::contracts::space::SPACE_ICONS;
use gs_core::records::teaching_areas::RULES_MAX;

use super::choice::{ChoiceOption, segmented};
use super::dialog::{self, Card, DELETE_SPACE_ACTION, DELETE_SPACE_BODY};
use super::error_line::error_line;
use super::field::field;
use super::keys::{self, Key, KeyKind};
use super::pixel_icon::PixelGlyph;
use super::words::{Role, Words, in_role};
use super::{ctl, reg};
use crate::derive::home::month_day;
use crate::derive::space_dialog::{SignatureKind, space_icon_name};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};
use crate::pages::space_dialog::{SpaceDialogAsk, SpaceDialogMode, SpaceDialogState};
use crate::reading::math_line;

const PAGE: &str = "space-dialog";
const DIALOG_WIDTH: f32 = 540.;

/// Renders the active Add space or Edit space dialog over the window.
pub(crate) fn draw(dialog_entity: &Entity<SpaceDialogState>, teacher: &SharedString, window: &mut Window, cx: &mut App) -> AnyElement {
	let state = dialog_entity.read(cx);
	let open = state.open.clone();
	let mode = state.mode.clone();
	let loading = state.loading;
	let load_failed = state.load_failed;
	let busy = state.saving;
	let asking = state.asking;
	let error = state.error.clone();
	let close_entity = dialog_entity.clone();
	let on_close = move |window: &mut Window, cx: &mut App| close_entity.update(cx, |s, cx| s.request_close(window, cx));

	if asking == Some(SpaceDialogAsk::Delete) && matches!(mode, SpaceDialogMode::Edit { .. }) {
		return draw_delete_confirm(dialog_entity, on_close, window, cx);
	}

	let title = match mode {
		SpaceDialogMode::Create => SharedString::from("Add a space"),
		SpaceDialogMode::Edit { .. } => SharedString::from("Edit space"),
	};

	let body: AnyElement = if load_failed {
		let retry_entity = dialog_entity.clone();
		error_line(PAGE, "load-failed", "Couldn't load this space.", move |window, cx| retry_entity.update(cx, |s, cx| s.reload_edit(window, cx)), cx)
	} else if loading {
		div().h(px(280.)).flex().items_center().justify_center().child(Words::new("Loading space...", Role::Body, cx.look().tokens.text.two).named(PAGE, "loading")).into_any_element()
	} else {
		dialog_form(dialog_entity, &mode, teacher, busy, window, cx)
	};

	let err_el = error.map(|msg| Words::new(msg, Role::Ui, cx.look().tokens.status.wrong).named(PAGE, "error").wraps());
	let foot = dialog_foot(dialog_entity, &mode, asking, busy, loading || load_failed, cx);
	let scroll = dialog_entity.read(cx).scroll.clone();
	let max_body_h = (window.viewport_size().height - px(180.)).max(px(220.));
	let scrollable = div()
		.id(reg("scroll:space-dialog"))
		.w_full()
		.max_h(max_body_h)
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.child(v_flex().w_full().gap(px(14.)).child(body).children(err_el))
		.test_support();
	let content = v_flex().w_full().gap(px(16.)).child(scrollable).child(foot).into_any_element();
	let card = Card { name: PAGE, title, width: dialog::width(px(DIALOG_WIDTH), window, cx), body: content };
	dialog::draw(&open, card, on_close, window, cx)
}

fn draw_delete_confirm(dialog_entity: &Entity<SpaceDialogState>, on_close: impl Fn(&mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
	let state = dialog_entity.read(cx);
	let open = state.open.clone();
	let space_name = state.name_input.read(cx).value().to_string();
	let busy = state.saving;
	let error = state.error.clone();
	let tokens = &cx.look().tokens;
	let title = SharedString::from(format!("Delete {}?", if space_name.trim().is_empty() { "this space" } else { space_name.trim() }));
	let cancel_entity = dialog_entity.clone();
	let confirm_entity = dialog_entity.clone();
	let mut cancel = keys::quiet(PAGE, "delete-cancel", dialog::CANCEL, cx);
	let mut confirm = keys::danger(PAGE, "delete-confirm", DELETE_SPACE_ACTION, cx);
	if busy {
		cancel = cancel.opacity(0.5);
		confirm = confirm.opacity(0.5);
	} else {
		cancel = cancel.on_click(move |_, _, cx| cancel_entity.update(cx, SpaceDialogState::cancel_ask));
		confirm = confirm.on_click(move |_, window, cx| confirm_entity.update(cx, |s, cx| s.confirm_delete(window, cx)));
	}
	let err = error.map(|msg| Words::new(msg, Role::Ui, tokens.status.wrong).named(PAGE, "delete-error").wraps());
	let body = v_flex()
		.w_full()
		.gap(px(16.))
		.child(Words::new(DELETE_SPACE_BODY, Role::Body, tokens.text.two).named(PAGE, "delete-body").wraps())
		.children(err)
		.child(h_flex().w_full().justify_end().gap(px(8.)).child(cancel).child(confirm))
		.into_any_element();
	let card = Card { name: PAGE, title, width: dialog::width(tokens.dialog.width, window, cx), body };
	dialog::draw(&open, card, on_close, window, cx)
}

fn dialog_form(dialog_entity: &Entity<SpaceDialogState>, mode: &SpaceDialogMode, teacher: &SharedString, busy: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let state = dialog_entity.read(cx);
	let name_input = state.name_input.clone();
	let desc_input = state.desc_input.clone();
	let sig_kind = state.sig_kind;
	let sig_input = state.sig_input.clone();
	let picked_icon = state.icon.clone();
	let picked_color = state.color;

	let name_block = v_flex()
		.w_full()
		.gap(px(6.))
		.child(Words::new("Name", Role::Ui, cx.look().tokens.text.two).named(PAGE, "name-label"))
		.child(field(PAGE, "name", &name_input, None, window, cx));

	let desc_focused = desc_input.read(cx).focus_handle(cx).is_focused(window);
	let move_focus = cx.look().moves.focus;
	let (fill_rest, fill_focused, radius) = {
		let f = &cx.look().tokens.field;
		(f.fill, f.focused, f.radius)
	};
	let desc_fill = window.with_element_namespace(ctl(PAGE, "description"), |window| {
		motion::to("fill", if desc_focused { fill_focused } else { fill_rest }, move_focus, Travel::Tone, window, cx)
	});
	let tokens = &cx.look().tokens;
	let desc_area = Textarea::new(&desc_input)
		.appearance(false)
		.font_family(tokens.fonts.ui)
		.text_size(tokens.type_.body.size)
		.line_height(tokens.type_.body.line)
		.text_color(tokens.text.one);
	let desc_block = v_flex()
		.w_full()
		.gap(px(6.))
		.child(Words::new("Description", Role::Ui, tokens.text.two).named(PAGE, "desc-label"))
		.child(div().id(ctl(PAGE, "description")).w_full().min_h(px(80.)).px(px(10.)).py(px(8.)).rounded(radius).bg(desc_fill).child(desc_area).test_support());

	let mut stack = v_flex().w_full().gap(px(14.)).child(name_block).child(desc_block);
	if matches!(mode, SpaceDialogMode::Edit { .. }) {
		stack = stack
			.child(icon_field(dialog_entity, picked_icon.as_deref(), teacher, busy, cx))
			.child(color_field(dialog_entity, picked_color, busy, cx))
			.child(signature_field(dialog_entity, sig_kind, &sig_input, window, cx))
			.child(rules_field(dialog_entity, teacher, window, cx));
	}
	stack.into_any_element()
}

fn icon_field(dialog_entity: &Entity<SpaceDialogState>, picked: Option<&str>, teacher: &SharedString, busy: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let buttons = SPACE_ICONS.iter().map(|(id, label)| {
		let is_picked = picked == Some(*id);
		let color = if is_picked { tokens.text.one } else { tokens.text.two };
		let entity = dialog_entity.clone();
		let chosen = SharedString::from(*id);
		let key = Key::new(ctl(PAGE, &format!("icon-{id}")), if is_picked { KeyKind::Plain } else { KeyKind::Flat })
			.size(px(36.))
			.justify_center()
			.selected(is_picked)
			.tip(*label)
			.child(Icon::new(space_icon_name(id)).size(px(18.)).text_color(color));
		if busy {
			key.opacity(0.5)
		} else {
			key.on_click(move |_, _, cx| entity.update(cx, |s, cx| s.set_icon(chosen.clone(), cx)))
		}
	});
	v_flex()
		.w_full()
		.gap(px(6.))
		.child(Words::new("Icon", Role::Ui, tokens.text.two).named(PAGE, "icon-label"))
		.child(h_flex().w_full().flex_wrap().gap(px(6.)).children(buttons))
		.child(Words::new(format!("{teacher} picks one when it sets up the space. Pick another here any time."), Role::Ui, tokens.text.three).named(PAGE, "icon-hint").wraps())
		.into_any_element()
}

fn color_field(dialog_entity: &Entity<SpaceDialogState>, picked: usize, busy: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let swatches = (0..tokens.spaces.len()).map(|idx| {
		let num = idx + 1;
		let is_picked = num == picked;
		let fill = tokens.spaces[idx].fill;
		let entity = dialog_entity.clone();
		let swatch = div()
			.id(ctl(PAGE, &format!("color-{num}")))
			.size(px(28.))
			.rounded(tokens.radius.block)
			.bg(fill)
			.flex()
			.items_center()
			.justify_center()
			.cursor_pointer()
			.when(is_picked, |el| el.border_2().border_color(tokens.text.one).child(Icon::new(IconName::Check).size(px(14.)).text_color(tokens.text.on_space)))
			.test_support();
		if busy {
			swatch.opacity(0.5).into_any_element()
		} else {
			swatch.on_click(move |_, _, cx| entity.update(cx, |s, cx| s.set_color(num, cx))).into_any_element()
		}
	});
	v_flex()
		.w_full()
		.gap(px(6.))
		.child(Words::new("Color", Role::Ui, tokens.text.two).named(PAGE, "color-label"))
		.child(h_flex().w_full().gap(px(8.)).children(swatches))
		.into_any_element()
}

fn signature_field(dialog_entity: &Entity<SpaceDialogState>, kind: SignatureKind, sig_input: &Entity<InputState>, window: &mut Window, cx: &mut App) -> AnyElement {
	let options: Vec<ChoiceOption> = SignatureKind::ALL.iter().map(|k| ChoiceOption { id: SharedString::from(format!("sig-{}", k.as_str())), label: SharedString::from(k.label()) }).collect();
	let seg_entity = dialog_entity.clone();
	let selector = segmented(
		"space-sig-kind",
		PAGE,
		options,
		kind.index(),
		Rc::new(move |idx, window, cx| seg_entity.update(cx, |s, cx| s.set_sig_kind(SignatureKind::from_index(idx), window, cx))),
		window,
		cx,
	);
	let input = field(PAGE, "signature", sig_input, None, window, cx);
	let trimmed = sig_input.read(cx).value().trim().to_owned();
	let tokens = &cx.look().tokens;
	let preview = (!trimmed.is_empty()).then(|| {
		let rendered: AnyElement = match kind {
			SignatureKind::Math => in_role(Role::Section, tokens.text.one, cx)
				.w_full()
				.child(math_line("space-sig-preview", SharedString::from(format!("$$\n{trimmed}\n$$"))))
				.into_any_element(),
			SignatureKind::Code => div().font_family(tokens.fonts.mono).text_size(tokens.type_.body.size).text_color(tokens.text.one).child(trimmed).into_any_element(),
			SignatureKind::Text => Words::new(trimmed, Role::Section, tokens.text.one).named(PAGE, "sig-preview").cut().into_any_element(),
		};
		div().id(reg("space-dialog:sig-preview")).w_full().px(px(12.)).py(px(8.)).rounded(tokens.radius.block).bg(tokens.surface.hover).child(rendered).test_support()
	});
	v_flex()
		.w_full()
		.gap(px(6.))
		.child(Words::new("Signature", Role::Ui, tokens.text.two).named(PAGE, "sig-label"))
		.child(h_flex().w_full().items_center().gap(px(8.)).child(selector).child(div().flex_1().min_w_0().child(input)))
		.children(preview)
		.into_any_element()
}

fn rules_field(dialog_entity: &Entity<SpaceDialogState>, teacher: &SharedString, window: &mut Window, cx: &mut App) -> AnyElement {
	let state = dialog_entity.read(cx);
	let space_name = state.name_input.read(cx).value().to_string();
	let rules = state.rules.clone();
	let rule_input = state.rule_input.clone();
	let saved_rules = state.saved_rules.clone();
	let busy = state.saving;
	let tokens = &cx.look().tokens;
	let subtitle = if space_name.trim().is_empty() {
		"Added to your rules in every lesson in this space".to_owned()
	} else {
		format!("Added to your rules in every {} lesson", space_name.trim())
	};
	let chips: Vec<AnyElement> = rules
		.iter()
		.enumerate()
		.map(|(at, rule)| {
			let saved_by = saved_rules.get(rule).map(|iso| {
				let day = iso.get(..10).map(month_day).filter(|d| !d.is_empty());
				let label = Words::new(format!("Saved by {teacher}"), Role::Ui, tokens.text.three).named(PAGE, &format!("rule-saved-{at}"));
				let mut wrap = div().id(ctl(PAGE, &format!("rule-saved-tip-{at}"))).flex_none().child(label);
				if let Some(tip) = day {
					let tip = SharedString::from(tip);
					wrap = wrap.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx));
				}
				wrap
			});
			let rm_entity = dialog_entity.clone();
			let rule_copy = rule.clone();
			let mut rm = keys::icon(PAGE, &format!("rule-rm-{at}"), PixelGlyph::Close, "Remove rule", cx).size(px(22.));
			if !busy {
				rm = rm.on_click(move |_, _, cx| rm_entity.update(cx, |s, cx| s.remove_rule(&rule_copy, cx)));
			}
			h_flex()
				.items_center()
				.gap(px(6.))
				.pl(px(10.))
				.pr(px(4.))
				.py(px(4.))
				.rounded(tokens.radius.block)
				.bg(tokens.surface.hover)
				.child(Words::new(rule.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("rule-{at}")).wraps())
				.children(saved_by)
				.child(rm)
				.into_any_element()
		})
		.collect();
	let add_input = (rules.len() < RULES_MAX).then(|| field(PAGE, "rule-add", &rule_input, None, window, cx));
	let tokens = &cx.look().tokens;
	v_flex()
		.w_full()
		.gap(px(6.))
		.child(Words::new("Rules for this space", Role::Ui, tokens.text.two).named(PAGE, "rules-label"))
		.child(Words::new(subtitle, Role::Ui, tokens.text.three).named(PAGE, "rules-hint").wraps())
		.children((!chips.is_empty()).then(|| h_flex().w_full().flex_wrap().gap(px(6.)).children(chips)))
		.children(add_input)
		.into_any_element()
}

fn dialog_foot(dialog_entity: &Entity<SpaceDialogState>, mode: &SpaceDialogMode, asking: Option<SpaceDialogAsk>, busy: bool, disabled: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	if asking == Some(SpaceDialogAsk::Discard) {
		let note = match mode {
			SpaceDialogMode::Create => "What you typed here hasn't been saved.",
			SpaceDialogMode::Edit { .. } => "What you changed here hasn't been saved.",
		};
		let keep_entity = dialog_entity.clone();
		let go_entity = dialog_entity.clone();
		let keep = keys::quiet(PAGE, "discard-keep", "Keep editing", cx).on_click(move |_, _, cx| keep_entity.update(cx, SpaceDialogState::cancel_ask));
		let discard = keys::plain(PAGE, "discard-confirm", "Discard", cx).on_click(move |_, window, cx| go_entity.update(cx, |s, cx| s.close_now(window, cx)));
		return h_flex()
			.id(reg("space-dialog:discard"))
			.w_full()
			.items_center()
			.justify_between()
			.gap(px(12.))
			.child(
				v_flex()
					.flex_1()
					.min_w_0()
					.gap(px(2.))
					.child(Words::new("Discard your changes?", Role::Key, tokens.text.one).named(PAGE, "discard-line"))
					.child(Words::new(note, Role::Ui, tokens.text.two).named(PAGE, "discard-note").wraps()),
			)
			.child(h_flex().flex_none().gap(px(6.)).child(keep).child(discard))
			.test_support()
			.into_any_element();
	}

	let edit_left = matches!(mode, SpaceDialogMode::Edit { .. }).then(|| {
		let close_entity = dialog_entity.clone();
		let del_entity = dialog_entity.clone();
		let mut close_btn = keys::quiet(PAGE, "close-space", "Close space", cx);
		let mut del_btn = Key::new(ctl(PAGE, "delete-space"), KeyKind::Flat)
			.h(tokens.size.key)
			.px(tokens.space.key_side)
			.child(Words::new("Delete space", Role::Key, tokens.status.wrong).named(PAGE, "delete-space"));
		if busy || disabled {
			close_btn = close_btn.opacity(0.5);
			del_btn = del_btn.opacity(0.5);
		} else {
			close_btn = close_btn.on_click(move |_, window, cx| close_entity.update(cx, |s, cx| s.close_space(window, cx)));
			del_btn = del_btn.on_click(move |_, _, cx| del_entity.update(cx, SpaceDialogState::ask_delete));
		}
		h_flex().gap(px(4.)).child(close_btn).child(del_btn)
	});

	let save_label = match mode {
		SpaceDialogMode::Create => "Add space",
		SpaceDialogMode::Edit { .. } => "Save",
	};
	let save_entity = dialog_entity.clone();
	let mut save_btn = keys::main(PAGE, "save", save_label, cx);
	if busy || disabled {
		save_btn = save_btn.opacity(0.5);
	} else {
		save_btn = save_btn.on_click(move |_, window, cx| save_entity.update(cx, |s, cx| s.save(window, cx)));
	}
	h_flex().w_full().items_center().justify_between().gap(px(8.)).children(edit_left).child(div().flex_1()).child(save_btn).into_any_element()
}
