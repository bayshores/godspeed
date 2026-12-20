//! The lesson's Top Bar crumb and right-side page words:
//! - Crumb (`lesson_bar_crumb`): live lesson title on the lit space color block (click or `F2`
//!   turns it into an inline field `ctl:head:rename-field`).
//! - Words (`lesson_bar_words`): the `Document` dock toggle, installed lesson plugin words, and `Find` (which replaces the other lesson words while open).

use std::rc::Rc;

use gpui_kit::component::h_flex;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, MouseButton, SharedString, Window, div, px};

use super::bar_find::{BarFind, Found, OnBar, bar_find};
use super::top_bar::{BarWord, between_looks};
use crate::kit::{bar_tile, ctl};
use crate::kit::field;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::lesson::more::lesson_more;
use crate::kit::words::{Role, TipPlace, Words, bar_width_of};
use crate::lesson_bar::LessonBar;
use crate::look::ActiveLook as _;
use crate::pages::lesson::LessonPage;

/// Draws the lesson's live title (or inline rename field) plus its compact vertical actions
/// trigger over the lit Space tab's sliding surface.
/// The most a chat's title takes in the bar's crumb, in the compact look and in the wide one.
pub(super) const TITLE_ROOM: (f32, f32) = (180., 320.);

pub(super) fn lesson_bar_crumb(lesson: &Entity<LessonPage>, ink: Hsla, wide: f32, in_tab: bool, hide_title: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	if hide_title {
		return lesson_more(lesson, ink, window, cx);
	}
	let (title, renaming) = {
		let state = lesson.read(cx);
		(state.title().clone(), state.panels.rename.as_ref().map(|r| (r.field.clone(), r.error.clone())))
	};
	let rename_page = lesson.clone();
	let crumb = session_bar_crumb(title, renaming.clone(), ink, (wide, in_tab), move |window, cx| rename_page.update(cx, |p, cx| p.start_rename(window, cx)), window, cx);
	let more = renaming.is_none().then(|| lesson_more(lesson, ink, window, cx));
	h_flex().min_w_0().flex_shrink(1.).items_center().child(crumb).children(more).into_any_element()
}

fn session_bar_crumb(
	title: SharedString,
	renaming: Option<(Entity<InputState>, Option<SharedString>)>,
	ink: Hsla,
	(wide, in_tab): (f32, bool),
	on_rename: impl Fn(&mut Window, &mut App) + 'static,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	if let Some((rename_field, error)) = &renaming {
		let box_w = px(between_looks(130., 200., wide));
		return div()
			.w(box_w)
			.h_full()
			.min_w_0()
			.flex_shrink(1.)
			.flex()
			.items_center()
			.pl(px(if in_tab { 0. } else { 6. }))
			.pr(px(8.))
			.occlude()
			.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
			.child(field::in_bar("head", "rename-field", rename_field, error.clone(), window, cx))
			.into_any_element();
	}
	let max_w = px(between_looks(TITLE_ROOM.0, TITLE_ROOM.1, wide));
	let words = Words::new(title.clone(), Role::Ui, ink).fixed().named("head", "where").medium().cut().publish_cut();
	Key::new(ctl("head", "title"), KeyKind::Bar)
		.min_w_0()
		.flex_shrink(1.)
		.max_w(max_w)
		.h(cx.look().tokens.size.bar_tile_h())
		.pl(px(if in_tab { 8. } else { bar_tile::PAD_X }))
		.pr(px(8.))
		.corner(cx.look().tokens.radius.key)
		.aria_label(title.clone())
		.cut_tip(title, "head:where", TipPlace::BelowBarAuto)
		.child(words)
		.on_click(move |_, window, cx| on_rename(window, cx))
		.into_any_element()
}

/// The lesson's own words in the Top Bar (optional Space `Graph`, plugins, `Document` when not in a
/// wide Space workspace where `File` lives in the right switcher, and `Find`). When Find is open,
/// its field replaces the rest.
pub(super) fn lesson_bar_words(
	lesson: &Entity<LessonPage>,
	plugins: Option<&Entity<LessonBar>>,
	graph_word: Option<BarWord>,
	wide_workspace: bool,
	wide: f32,
	window: &Window,
	cx: &App,
) -> Vec<BarWord> {
	let (finding, has_docs, document_open, has_space) = {
		let state = lesson.read(cx);
		(
			state.find.as_ref().map(|find| (find.field.clone(), find.places.len(), find.at)),
			state.panels.has_documents(),
			state.panels.document_open(),
			state.space.is_some(),
		)
	};
	let find = lesson_find(lesson, finding.as_ref().map(|(field, count, at)| (field, *count, *at)), wide, window, cx);
	if finding.is_some() {
		return vec![find];
	}
	let show_doc = has_docs && !(wide_workspace && has_space);
	let doc_key = show_doc.then(|| {
		let page = lesson.clone();
		BarWord::new("head:document", bar_tile::words_width("Document", window, cx), move |_, cx| {
			let page = page.clone();
			bar_tile::words("head", "document", "Document", cx).aria_expanded(document_open).on_click(move |_, _, cx| page.update(cx, |p, cx| p.toggle_document(cx))).into_any_element()
		})
	});
	let plugin_words = plugins.map(|plugins| plugin_words(plugins, window, cx)).unwrap_or_default();
	graph_word.into_iter().chain(plugin_words).chain(doc_key).chain([find]).collect()
}

/// Find in the lesson's text: the glass, or the field with how many places it found.
fn lesson_find(lesson: &Entity<LessonPage>, finding: Option<(&Entity<InputState>, usize, Option<usize>)>, wide: f32, window: &Window, cx: &App) -> BarWord {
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
	bar_find(BarFind { label: "Find in lesson", field: finding.map(|(field, _, _)| field.clone()), found, on_open: toggle(lesson), on_close: toggle(lesson), wide }, window, cx)
}

/// Installed lesson plugin words in the Top Bar, after a line naming one that did not load; each
/// says its window is open while it is.
fn plugin_words(plugins: &Entity<LessonBar>, window: &Window, cx: &App) -> Vec<BarWord> {
	let bar = plugins.read(cx);
	let listed = bar.plugins().and_then(|listed| listed.as_ref().ok()).map_or(&[][..], Vec::as_slice);
	let open = bar.open_plugin();
	let failed = bar.failed().map(|failed| {
		let said = format!("{} didn't load.", failed.name);
		BarWord::new("head:plugin-failed", f32::from(bar_width_of(&said, Role::Small, false, window, cx)), move |_, cx| {
			Words::new(said.clone(), Role::Small, cx.look().tokens.bar.muted).fixed().named("head", "plugin-failed").into_any_element()
		})
	});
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
		BarWord::new(&format!("head:{thing}"), bar_tile::words_width(&label, window, cx), move |_, cx| {
			let plugins = plugins.clone();
			bar_tile::words("head", &thing, label.clone(), cx).aria_expanded(open == Some(at)).on_click(move |_, _, cx| {
				plugins.update(cx, |bar, cx| bar.toggle_plugin(at, true, cx));
			})
			.into_any_element()
		})
	});
	failed.into_iter().chain(words).collect()
}
