//! The lesson's head: its space's square and name, a slash, and the live lesson title (click or
//! `F2` turns it into an inline Quiet field); at the right, optional Document and Cheat sheet dock
//! toggles, lesson plugin words, Find and the Lesson More menu (plus its Lesson stats card).

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px, relative};

use crate::derive::lesson_dock::DockPanelKind;
use crate::frame::{Frame, go_to};
use crate::kit::ctl;
use crate::kit::field::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::lesson::more::lesson_more;
use crate::kit::marks::square;
use crate::kit::words::{Role, Words};
use crate::lesson_bar::LessonBar;
use crate::look::ActiveLook as _;
use crate::look::compose::Width;
use crate::pages::lesson::LessonPage;
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;

pub(super) fn lesson_head(
	frame: &Entity<Frame>,
	(space, lesson, plugins): (Option<&Space>, &Entity<LessonPage>, Option<&Entity<LessonBar>>),
	width: Width,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let narrow = width == Width::Narrow;
	let place = space.map(|space| {
		let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
		let name = Words::new(space.name.clone(), Role::Body, tokens.text.two).named("head", "space").cut();
		let link = Key::new(ctl("head", "space"), KeyKind::Flat)
			.flex_shrink(1.)
			.min_w_0()
			.h(tokens.size.bar_key)
			.px(px(6.))
			.gap(px(8.))
			.child(square(space.color_index, cx))
			.child(name)
			.on_click(go_to(frame, progress, window));
		h_flex()
			.min_w_0()
			.max_w(relative(if narrow { 0.30 } else { 0.36 }))
			.flex_shrink(1.)
			.gap(px(4.))
			.child(link)
			.child(Words::new("/", Role::Body, tokens.text.four).named("head", "slash"))
	});
	let (lesson_title, finding, renaming, has_docs, has_sheets, active_dock) = {
		let state = lesson.read(cx);
		(
			state.title().clone(),
			state.find.as_ref().map(|find| (find.field.clone(), find.places.len(), find.at)),
			state.panels.rename.as_ref().map(|r| (r.field.clone(), r.error.clone())),
			state.panels.has_documents(),
			state.panels.has_sheets(),
			state.panels.active_dock(),
		)
	};
	let middle = if let Some((find_field, count, at)) = &finding {
		find_row(lesson, find_field, *count, *at, cx)
	} else if let Some((rename_field, error)) = &renaming {
		let box_w = if narrow { px(180.) } else { px(260.) };
		div().w(box_w).min_w_0().child(field("head", "rename-field", rename_field, error.clone(), window, cx)).into_any_element()
	} else {
		let tip_title = lesson_title.clone();
		let rename_page = lesson.clone();
		let tokens = &cx.look().tokens;
		let title = Words::new(lesson_title, Role::Body, tokens.text.one).named("head", "where").medium().cut();
		Key::new(ctl("head", "title"), KeyKind::Flat)
			.min_w_0()
			.max_w(relative(if narrow { 0.34 } else { 0.44 }))
			.h(tokens.size.bar_key)
			.px(px(6.))
			.tip(tip_title)
			.child(title)
			.on_click(move |_, window, cx| rename_page.update(cx, |p, cx| p.start_rename(window, cx)))
			.into_any_element()
	};
	let doc_key = has_docs.then(|| {
		let page = lesson.clone();
		let tokens = &cx.look().tokens;
		Key::new(ctl("head", "document"), KeyKind::Flat)
			.h(tokens.size.bar_key)
			.px(px(8.))
			.selected(active_dock == Some(DockPanelKind::Document))
			.child(Words::new("Document", Role::Ui, tokens.text.two).named("head", "document"))
			.on_click(move |_, _, cx| page.update(cx, |p, cx| p.toggle_dock(DockPanelKind::Document, cx)))
	});
	let sheet_key = has_sheets.then(|| {
		let page = lesson.clone();
		let tokens = &cx.look().tokens;
		Key::new(ctl("head", "cheat-sheet"), KeyKind::Flat)
			.h(tokens.size.bar_key)
			.px(px(8.))
			.selected(active_dock == Some(DockPanelKind::Sheet))
			.child(Words::new("Cheat sheet", Role::Ui, tokens.text.two).named("head", "cheat-sheet"))
			.on_click(move |_, _, cx| page.update(cx, |p, cx| p.toggle_dock(DockPanelKind::Sheet, cx)))
	});
	let plugins = plugins.filter(|_| !narrow).map(|plugins| plugin_words(plugins, cx));
	let find = {
		let lesson = lesson.clone();
		keys::icon("head", "find", IconName::Search, "Find", cx)
			.selected(finding.is_some())
			.on_click(move |_, window, cx| lesson.update(cx, |lesson, cx| lesson.toggle_find(window, cx)))
	};
	let more = lesson_more(lesson, window, cx);
	h_flex()
		.flex_1()
		.min_w_0()
		.gap(px(4.))
		.children(place)
		.child(middle)
		.child(div().flex_1())
		.children(doc_key)
		.children(sheet_key)
		.children(plugins)
		.child(find)
		.child(more)
		.into_any_element()
}

/// The find field in the title's place, "3 of 12", and the keys to the place before and after.
fn find_row(lesson: &Entity<LessonPage>, field: &Entity<gpui_kit::component::input::InputState>, count: usize, at: Option<usize>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let well = div()
		.w(px(220.))
		.h(tokens.size.bar_key)
		.px(px(8.))
		.flex()
		.items_center()
		.rounded(tokens.radius.key)
		.bg(tokens.surface.raised)
		.child(Input::new(field).appearance(false).text_size(tokens.type_.ui.size));
	let said = if field.read(cx).value().is_empty() {
		None
	} else if count == 0 {
		Some("No match".to_owned())
	} else {
		at.map(|at| format!("{} of {count}", at + 1))
	};
	let step = |thing: &str, icon: IconName, tip: &'static str, forward: bool| {
		let lesson = lesson.clone();
		keys::icon("head", thing, icon, tip, cx).on_click(move |_, _, cx| lesson.update(cx, |lesson, cx| lesson.find_step(forward, cx)))
	};
	let close = {
		let lesson = lesson.clone();
		keys::icon("head", "find-close", IconName::Close, "Close find", cx).on_click(move |_, window, cx| lesson.update(cx, |lesson, cx| lesson.toggle_find(window, cx)))
	};
	h_flex()
		.id(ctl("head", "find-field"))
		.min_w_0()
		.gap(px(4.))
		.child(well)
		.children(said.map(|said| Words::new(said, Role::Ui, tokens.text.three).named("head", "found")))
		.child(step("find-before", IconName::ChevronUp, "Place before", false))
		.child(step("find-after", IconName::ChevronDown, "Place after", true))
		.child(close)
		.test_support()
		.into_any_element()
}

/// "Name didn't load." for the window that last could not be opened, as today's lesson frame says
/// it, and a word for each installed plugin that shows in lessons; each opens its plugin's window,
/// and is picked while that window is open. A list that could not be read gives no words.
fn plugin_words(plugins: &Entity<LessonBar>, cx: &App) -> AnyElement {
	let bar = plugins.read(cx);
	let listed = bar.plugins().and_then(|listed| listed.as_ref().ok()).map_or(&[][..], Vec::as_slice);
	let open = bar.open_plugin();
	let tokens = &cx.look().tokens;
	let failed = bar.failed().map(|failed| Words::new(format!("{} didn't load.", failed.name), Role::Ui, tokens.text.three).named("head", "plugin-failed"));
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
		Key::new(ctl("head", &thing), KeyKind::Flat)
			.h(tokens.size.bar_key)
			.px(px(8.))
			.selected(open == Some(at))
			.child(Words::new(label, Role::Ui, tokens.text.two).named("head", &thing))
			.on_click(move |_, _, cx| {
				plugins.update(cx, |bar, cx| bar.toggle_plugin(at, true, cx));
			})
	});
	h_flex().flex_none().gap(px(2.)).children(failed).children(words).into_any_element()
}
