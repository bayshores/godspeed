//! `v0.6.83` Study page TopicBox: `.lh-sheet` / `.lh-well` container with AttachmentTray,
//! multiline `17 px` Literata textarea (Enter starts, Shift+Enter inserts newline), `"Start from
//! facts"` chip + `"Clear"`, `"Add pictures or PDFs"` button with drag-and-drop, optional space
//! selector chip, and bright `"Study"` main key.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Focusable as _, SharedString, TestSupportExt as _, Window, div, px};

use crate::kit::files_in::{DropSpec, drop_zone};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::menu;
use crate::kit::pixel_icon::PixelGlyph;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};
use crate::pages::study::{StudyModel, StudyPage};
use crate::writing::attachments::draw_tray;

/// Draws the `v0.6.83` TopicBox well for the Study page.
pub(crate) fn topic_box(model: &StudyModel, window: &mut Window, cx: &mut App) -> AnyElement {
	let page = model.page.clone();
	let busy = model.frame.read(cx).lesson_start_busy();
	let (field_entity, picks_count, has_text, tray) = {
		let state = page.read(cx);
		let has_text = state.can_start_typed(cx);
		let remove_page = page.clone();
		let tray = draw_tray(&state.attachments, move |id, cx| remove_page.update(cx, |p, cx| p.remove_attachment(id, cx)), cx);
		(state.field.clone(), state.picks.len(), has_text, tray)
	};
	let focused = field_entity.read(cx).focus_handle(cx).is_focused(window);
	let moves_focus = cx.look().moves.focus;
	let tokens = &cx.look().tokens;
	let (border_rest, border_focus) = (tokens.surface.border, tokens.field.focus_border);
	let border = window.with_element_namespace(reg("study:topic-box"), |window| motion::to("border", if focused { border_focus } else { border_rest }, moves_focus, Travel::Tone, window, cx));

	let tokens = &cx.look().tokens;
	let textarea = Textarea::new(&field_entity)
		.appearance(false)
		.font_family(tokens.fonts.ui)
		.text_size(tokens.type_.section.size)
		.line_height(tokens.type_.section.line)
		.text_color(tokens.text.one);

	let can_pick = !model.facts.is_empty() || picks_count > 0;
	let facts_label = if picks_count == 0 {
		SharedString::from("Start from facts")
	} else if picks_count == 1 {
		SharedString::from("1 fact picked")
	} else {
		SharedString::from(format!("{picks_count} facts picked"))
	};
	let facts_btn = {
		let key = keys::plain("study", "facts-chip", facts_label, cx);
		if can_pick {
			let open_page = page.clone();
			key.on_click(move |_, window, cx| open_page.update(cx, |p, cx| p.open_picker(window, cx))).into_any_element()
		} else {
			div().opacity(0.45).child(key).into_any_element()
		}
	};
	let clear_btn = (picks_count > 0).then(|| {
		let clear_page = page.clone();
		keys::quiet("study", "facts-clear", "Clear", cx).on_click(move |_, _, cx| clear_page.update(cx, StudyPage::clear_picks))
	});

	let attach_btn = {
		let attach_page = page.clone();
		keys::icon("study", "attach", PixelGlyph::Plus, "Add pictures or PDFs", cx).on_click(move |_, _, cx| attach_page.update(cx, StudyPage::pick_attachments))
	};

	let space_chip = (model.open_spaces.len() >= 2).then(|| space_picker(model, window, cx));
	let tokens = &cx.look().tokens;

	let study_key = {
		let kind = if has_text && !busy { KeyKind::Main } else { KeyKind::Plain };
		let (words, mark) = if kind == KeyKind::Main { (tokens.text.on_main, tokens.text.main_mark) } else { (tokens.text.one, tokens.text.three) };
		let key = Key::new(ctl("study", "start"), kind)
			.h(tokens.size.key)
			.px(tokens.space.key_side)
			.gap(px(6.))
			.child(Words::new("Study", kind.words_role(), words).named("study", "start"))
			.child(Icon::new(IconName::CornerDownLeft).size(px(14.)).text_color(mark));
		if busy {
			div().opacity(0.5).child(key).into_any_element()
		} else {
			let start_page = page.clone();
			key.on_click(move |_, window, cx| start_page.update(cx, |p, cx| p.start_typed(window, cx))).into_any_element()
		}
	};

	let left_tools = h_flex()
		.flex_1()
		.min_w_0()
		.flex_wrap()
		.items_center()
		.gap(px(8.))
		.child(div().flex_none().child(facts_btn))
		.children(clear_btn.map(|btn| div().flex_none().child(btn)))
		.child(div().flex_none().child(attach_btn))
		.children(space_chip);

	let controls = h_flex().w_full().items_center().justify_between().gap(px(8.)).child(left_tools).child(div().flex_none().child(study_key));

	let space_color = model.active_space.as_ref().map(|s| s.color_index);
	let box_el = sheet(space_color, cx)
		.id(reg("study:topic-box"))
		.w_full()
		.min_h(px(172.))
		.flex()
		.flex_col()
		.pt(px(14.))
		.px(px(18.))
		.pb(px(14.))
		.gap(px(12.))
		.border_2()
		.border_color(border)
		.children(tray)
		.child(div().id(ctl("study", "topic")).w_full().flex_1().min_h(px(86.)).child(textarea).test_support())
		.child(controls)
		.test_support();

	let drop_page = page.clone();
	let spec = DropSpec { id: reg("study:drop"), page: "study", thing: "topic".into(), label: "Drop pictures or PDFs".into() };
	drop_zone(spec, box_el, Rc::new(move |paths, cx| drop_page.update(cx, |p, cx| p.add_paths(&paths, cx))), cx)
}

fn space_picker(model: &StudyModel, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let trigger = match &model.active_space {
		Some(space) => Key::new(ctl("study", "space"), KeyKind::Flat)
			.h(tokens.size.key)
			.min_w_0()
			.max_w(px(200.))
			.px(px(8.))
			.gap(px(8.))
			.child(square(space.color_index, cx).size(px(10.)))
			.child(Words::new(space.name.clone(), Role::Key, tokens.text.two).named("study", "space").cut())
			.child(Icon::new(IconName::ChevronDown).size(px(14.)).text_color(tokens.text.three)),
		None => Key::new(ctl("study", "space"), KeyKind::Flat)
			.h(tokens.size.key)
			.min_w_0()
			.px(px(8.))
			.gap(px(6.))
			.child(Words::new("No space", Role::Key, tokens.text.two).named("study", "space").cut())
			.child(Icon::new(IconName::ChevronDown).size(px(14.)).text_color(tokens.text.three)),
	};
	let page = model.page.clone();
	div()
		.min_w_0()
		.child(menu::spaces("study-space", trigger, &model.open_spaces, move |space, _, cx| page.update(cx, |p, cx| p.choose_space(Some(space), cx)), window, cx))
		.into_any_element()
}
