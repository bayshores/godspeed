//! The lesson's Top Bar crumb and right-side page words:
//! - Crumb (`lesson_bar_crumb`): live lesson title on the lit space color block (click or `F2`
//!   turns it into an inline field `ctl:head:rename-field`).
//! - Actions (`lesson_bar_actions`): `Document` / `Cheat sheet` dock toggles, installed lesson
//!   plugin words, and `Find` (which replaces the other lesson words while open).

use std::rc::Rc;

use gpui_kit::component::h_flex;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, MouseButton, SharedString, Window, div, px};

use super::bar_find::{BarFind, Found, OnBar, bar_find};
use super::top_bar::bar_word;
use crate::derive::lesson_dock::DockPanelKind;
use crate::kit::ctl;
use crate::kit::field;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::lesson::more::lesson_more;
use crate::kit::words::{Role, TipPlace, Words};
use crate::lesson_bar::LessonBar;
use crate::look::ActiveLook as _;
use crate::pages::lesson::LessonPage;

/// Draws the lesson's live title (or inline rename field) plus its compact vertical actions
/// trigger over the lit Space tab's sliding surface.
pub(super) fn lesson_bar_crumb(lesson: &Entity<LessonPage>, (ink, bg): (Hsla, Hsla), narrow: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let (title, renaming) = {
		let state = lesson.read(cx);
		(state.title().clone(), state.panels.rename.as_ref().map(|r| (r.field.clone(), r.error.clone())))
	};
	let rename_page = lesson.clone();
	let crumb = session_bar_crumb(title, renaming.clone(), (ink, bg), narrow, move |window, cx| rename_page.update(cx, |p, cx| p.start_rename(window, cx)), window, cx);
	let more = renaming.is_none().then(|| lesson_more(lesson, (ink, bg), window, cx));
	h_flex().min_w_0().flex_shrink(1.).items_center().child(crumb).children(more).into_any_element()
}

fn session_bar_crumb(
	title: SharedString,
	renaming: Option<(Entity<InputState>, Option<SharedString>)>,
	(ink, bg): (Hsla, Hsla),
	narrow: bool,
	on_rename: impl Fn(&mut Window, &mut App) + 'static,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	if let Some((rename_field, error)) = &renaming {
		let box_w = if narrow { px(130.) } else { px(200.) };
		return div()
			.w(box_w)
			.h_full()
			.min_w_0()
			.flex_shrink(1.)
			.flex()
			.items_center()
			.pr(px(8.))
			.occlude()
			.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
			.child(field::in_bar("head", "rename-field", rename_field, error.clone(), window, cx))
			.into_any_element();
	}
	let max_w = if narrow { px(180.) } else { px(320.) };
	let words = Words::new(title.clone(), Role::Ui, ink).fixed().named("head", "where").medium().cut().publish_cut();
	Key::new(ctl("head", "title"), KeyKind::Bar)
		.on_lit(ink, bg)
		.min_w_0()
		.flex_shrink(1.)
		.max_w(max_w)
		.h(cx.look().tokens.size.bar_word_h())
		.px(px(8.))
		.corner(px(0.))
		.aria_label(title.clone())
		.cut_tip(title, "head:where", TipPlace::BelowBarAuto)
		.child(words)
		.on_click(move |_, window, cx| on_rename(window, cx))
		.into_any_element()
}

/// Draws the lesson's right-side Top Bar words (optional Space `Graph`, plugins, `Document` when
/// not in a wide Space workspace where `File` lives in the right switcher, `Cheat sheet`, and
/// `Find`). When Find is open, its field replaces the rest.
pub(super) fn lesson_bar_actions(
	lesson: &Entity<LessonPage>,
	plugins: Option<&Entity<LessonBar>>,
	graph_word: Option<AnyElement>,
	wide_workspace: bool,
	narrow: bool,
	cx: &mut App,
) -> AnyElement {
	let (finding, has_docs, has_sheets, active_dock, has_space) = {
		let state = lesson.read(cx);
		(
			state.find.as_ref().map(|find| (find.field.clone(), find.places.len(), find.at)),
			state.panels.has_documents(),
			state.panels.has_sheets(),
			state.panels.active_dock(),
			state.space.is_some(),
		)
	};
	let find = lesson_find(lesson, finding.as_ref().map(|(field, count, at)| (field, *count, *at)), narrow, cx);
	if finding.is_some() {
		return find;
	}
	let pad = if narrow { px(7.) } else { px(10.) };
	let show_doc = has_docs && !(wide_workspace && has_space);
	let doc_key = show_doc.then(|| {
		let page = lesson.clone();
		bar_word("head", "document", "Document", active_dock == Some(DockPanelKind::Document), cx)
			.px(pad)
			.on_click(move |_, _, cx| page.update(cx, |p, cx| p.toggle_dock(DockPanelKind::Document, cx)))
	});
	let sheet_key = has_sheets.then(|| {
		let page = lesson.clone();
		bar_word("head", "cheat-sheet", "Cheat sheet", active_dock == Some(DockPanelKind::Sheet), cx)
			.px(pad)
			.on_click(move |_, _, cx| page.update(cx, |p, cx| p.toggle_dock(DockPanelKind::Sheet, cx)))
	});
	let plugin_el = plugins.map(|plugins| plugin_words(plugins, cx));
	h_flex()
		.flex_none()
		.items_center()
		.children(graph_word)
		.children(plugin_el)
		.children(doc_key)
		.children(sheet_key)
		.child(find)
		.into_any_element()
}

/// Find in the lesson's text: the glass, or the field with how many places it found.
fn lesson_find(lesson: &Entity<LessonPage>, finding: Option<(&Entity<InputState>, usize, Option<usize>)>, narrow: bool, cx: &App) -> AnyElement {
	let toggle = |lesson: &Entity<LessonPage>| -> OnBar {
		let lesson = lesson.clone();
		Rc::new(move |window, cx| lesson.update(cx, |lesson, cx| lesson.toggle_find(window, cx)))
	};
	let found = finding.map(|(field, count, at)| {
		let said = if field.read(cx).value().is_empty() {
			None
		} else if count == 0 {
			Some("No match".to_owned())
		} else {
			at.map(|at| format!("{} of {count}", at + 1))
		};
		let lesson = lesson.clone();
		Found { said, step: Rc::new(move |forward, _, cx| lesson.update(cx, |lesson, cx| lesson.find_step(forward, cx))) }
	});
	bar_find(BarFind { label: "Find in lesson", field: finding.map(|(field, _, _)| field), found, on_open: toggle(lesson), on_close: toggle(lesson), narrow }, cx)
}

/// Installed lesson plugin words in the Top Bar; lit while their plugin window is open.
fn plugin_words(plugins: &Entity<LessonBar>, cx: &App) -> AnyElement {
	let bar = plugins.read(cx);
	let listed = bar.plugins().and_then(|listed| listed.as_ref().ok()).map_or(&[][..], Vec::as_slice);
	let open = bar.open_plugin();
	let bar_t = cx.look().tokens.bar;
	let failed = bar.failed().map(|failed| Words::new(format!("{} didn't load.", failed.name), Role::Small, bar_t.muted).fixed().named("head", "plugin-failed"));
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
