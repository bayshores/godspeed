//! The lesson's Top Bar crumb and right-side page words:
//! - Crumb (`lesson_bar_crumb`): live lesson title on the lit space color block (click or `F2`
//!   turns it into an inline field `ctl:head:rename-field`).
//! - Actions (`lesson_bar_actions`): `Document` / `Cheat sheet` dock toggles, installed lesson
//!   plugin words, `Find` (which replaces the other lesson words while open), and `More`.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, TestSupportExt as _, Window, div, px};

use super::top_bar::{WORD_H, bar_word};
use crate::derive::lesson_dock::DockPanelKind;
use crate::kit::ctl;
use crate::kit::field::on_page;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::lesson::more::lesson_more;
use crate::kit::words::{Role, Words};
use crate::lesson_bar::LessonBar;
use crate::look::ActiveLook as _;
use crate::pages::lesson::LessonPage;

/// Draws the lesson's live title (or inline rename field) on the lit space block.
pub(super) fn lesson_bar_crumb(lesson: &Entity<LessonPage>, (ink, block_bg): (Hsla, Hsla), narrow: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let (lesson_title, renaming) = {
		let state = lesson.read(cx);
		(state.title().clone(), state.panels.rename.as_ref().map(|r| (r.field.clone(), r.error.clone())))
	};
	if let Some((rename_field, error)) = &renaming {
		let box_w = if narrow { px(130.) } else { px(200.) };
		return div().w(box_w).min_w_0().flex_shrink(1.).child(on_page("head", "rename-field", rename_field, error.clone(), window, cx)).into_any_element();
	}
	let tip_title = lesson_title.clone();
	let rename_page = lesson.clone();
	let max_w = if narrow { px(100.) } else { px(480.) };
	let title = Words::new(lesson_title, Role::Ui, ink).named("head", "where").medium().cut();
	Key::new(ctl("head", "title"), KeyKind::Bar)
		.fill(block_bg)
		.min_w_0()
		.flex_shrink(1.)
		.max_w(max_w)
		.h(px(WORD_H))
		.px(px(6.))
		.corner(px(0.))
		.tip(tip_title)
		.child(title)
		.on_click(move |_, window, cx| rename_page.update(cx, |p, cx| p.start_rename(window, cx)))
		.into_any_element()
}

/// Draws the lesson's right-side Top Bar words (`Document`, `Cheat sheet`, plugins, `Find`, `More`).
/// When Find is open, its field takes the place of the other lesson words.
pub(super) fn lesson_bar_actions(
	lesson: &Entity<LessonPage>,
	plugins: Option<&Entity<LessonBar>>,
	narrow: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (finding, has_docs, has_sheets, active_dock) = {
		let state = lesson.read(cx);
		(
			state.find.as_ref().map(|find| (find.field.clone(), find.places.len(), find.at)),
			state.panels.has_documents(),
			state.panels.has_sheets(),
			state.panels.active_dock(),
		)
	};
	if let Some((find_field, count, at)) = &finding {
		return find_row(lesson, find_field, *count, *at, narrow, cx);
	}
	let doc_key = has_docs.then(|| {
		let page = lesson.clone();
		bar_word("head", "document", "Document", active_dock == Some(DockPanelKind::Document), cx)
			.on_click(move |_, _, cx| page.update(cx, |p, cx| p.toggle_dock(DockPanelKind::Document, cx)))
	});
	let sheet_key = has_sheets.then(|| {
		let page = lesson.clone();
		bar_word("head", "cheat-sheet", "Cheat sheet", active_dock == Some(DockPanelKind::Sheet), cx)
			.on_click(move |_, _, cx| page.update(cx, |p, cx| p.toggle_dock(DockPanelKind::Sheet, cx)))
	});
	let plugin_el = plugins.map(|plugins| plugin_words(plugins, cx));
	let find = {
		let lesson = lesson.clone();
		let bar = cx.look().tokens.bar;
		Key::new(ctl("head", "find"), KeyKind::Bar)
			.h(px(WORD_H))
			.px(px(10.))
			.corner(px(0.))
			.gap(px(8.))
			.tip("Find")
			.child(PixelIcon::new(PixelGlyph::Search).color(bar.ink))
			// Compact, the glass alone, so the lesson's bar words still fit.
			.children((!narrow).then(|| keys::keycap("find", bar.ink, "head", "find-key")).flatten())
			.on_click(move |_, window, cx| lesson.update(cx, |lesson, cx| lesson.toggle_find(window, cx)))
	};
	let more = lesson_more(lesson, window, cx);
	h_flex()
		.flex_none()
		.items_center()
		.children(plugin_el)
		.child(find)
		.children(doc_key)
		.children(sheet_key)
		.child(more)
		.into_any_element()
}

/// The find field in the top bar's actions slot, with match count and prev/next/close keys.
fn find_row(lesson: &Entity<LessonPage>, field: &Entity<gpui_kit::component::input::InputState>, count: usize, at: Option<usize>, narrow: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let well = div()
		.w(if narrow { px(150.) } else { px(200.) })
		.h(px(30.))
		.px(px(8.))
		.flex()
		.items_center()
		.rounded(tokens.radius.field)
		.bg(bar.card)
		.border_1()
		.border_color(bar.edge)
		.child(Input::new(field).appearance(false).font_family(tokens.fonts.ui).text_size(tokens.type_.ui.size).text_color(bar.ink));
	let said = if field.read(cx).value().is_empty() {
		None
	} else if count == 0 {
		Some("No match".to_owned())
	} else {
		at.map(|at| format!("{} of {count}", at + 1))
	};
	let step = |thing: &str, turn: i32, tip: &'static str, forward: bool| {
		let lesson = lesson.clone();
		Key::new(ctl("head", thing), KeyKind::Bar)
			.size(px(30.))
			.justify_center()
			.tip(tip)
			.child(PixelIcon::new(PixelGlyph::Chevron).rotate(turn).color(bar.ink))
			.on_click(move |_, _, cx| lesson.update(cx, |lesson, cx| lesson.find_step(forward, cx)))
	};
	let close = {
		let lesson = lesson.clone();
		Key::new(ctl("head", "find-close"), KeyKind::Bar)
			.size(px(30.))
			.justify_center()
			.tip("Close find")
			.child(Icon::new(IconName::Close).size(px(14.)).text_color(bar.ink))
			.on_click(move |_, window, cx| lesson.update(cx, |lesson, cx| lesson.toggle_find(window, cx)))
	};
	h_flex()
		.id(ctl("head", "find-field"))
		.flex_none()
		.items_center()
		.gap(px(4.))
		.child(well)
		.children(said.map(|said| Words::new(said, Role::Count, bar.muted).named("head", "found")))
		.child(step("find-before", 270, "Place before", false))
		.child(step("find-after", 90, "Place after", true))
		.child(close)
		.test_support()
		.into_any_element()
}

/// Installed lesson plugin words in the Top Bar; lit while their plugin window is open.
fn plugin_words(plugins: &Entity<LessonBar>, cx: &App) -> AnyElement {
	let bar = plugins.read(cx);
	let listed = bar.plugins().and_then(|listed| listed.as_ref().ok()).map_or(&[][..], Vec::as_slice);
	let open = bar.open_plugin();
	let bar_t = cx.look().tokens.bar;
	let failed = bar.failed().map(|failed| Words::new(format!("{} didn't load.", failed.name), Role::Small, bar_t.muted).named("head", "plugin-failed"));
	let words = listed.iter().enumerate().map(|(at, view)| {
		let thing = format!("plugin-{at}");
		let label = view["manifest"]["lesson"]["label"]
			.as_str()
			.filter(|s| !s.is_empty())
			.or_else(|| view["manifest"]["name"].as_str().filter(|s| !s.is_empty()))
			.or_else(|| view["id"].as_str())
			.unwrap_or_default()
			.to_owned();
		let plugins = plugins.clone();
		bar_word("head", &thing, label, open == Some(at), cx).on_click(move |_, _, cx| {
			plugins.update(cx, |bar, cx| bar.toggle_plugin(at, true, cx));
		})
	});
	h_flex().flex_none().items_center().children(failed).children(words).into_any_element()
}
