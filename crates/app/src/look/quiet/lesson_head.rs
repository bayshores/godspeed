//! The lesson's head: its space's square and name, which lead to the space's Progress, a slash and
//! the lesson's own title, at most half the head; at the right the words of the plugins that show
//! in lessons, after a line naming the window that last could not be opened, Find and More. Find puts a field in the title's place, with how many places it found
//! and keys to step through them.

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::input::Input;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px, relative};

use crate::frame::{Frame, go_to};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::not_built;
use crate::kit::words::{Role, Words};
use crate::kit::ctl;
use crate::lesson_bar::LessonBar;
use crate::look::ActiveLook as _;
use crate::look::compose::Width;
use crate::pages::lesson::LessonPage;
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;

pub(super) fn lesson_head(frame: &Entity<Frame>, (space, lesson, plugins): (Option<&Space>, &Entity<LessonPage>, Option<&Entity<LessonBar>>), width: Width, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let place = space.map(|space| {
		let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
		let name = Words::new(space.name.clone(), Role::Body, tokens.text.two).named("head", "space").cut();
		let link = Key::new(ctl("head", "space"), KeyKind::Flat).flex_shrink(1.).min_w_0().h(tokens.size.bar_key).px(px(6.)).gap(px(8.)).child(square(space.color_index, cx)).child(name).on_click(go_to(frame, progress, window));
		h_flex().min_w_0().max_w(relative(0.4)).flex_shrink(1.).gap(px(4.)).child(link).child(Words::new("/", Role::Body, tokens.text.four).named("head", "slash"))
	});
	let (lesson_title, finding) = {
		let state = lesson.read(cx);
		(state.title().clone(), state.find.as_ref().map(|find| (find.field.clone(), find.places.len(), find.at)))
	};
	let middle = match &finding {
		Some((field, count, at)) => find_row(lesson, field, *count, *at, cx),
		None => {
			let tip_title = lesson_title.clone();
			let title = Words::new(lesson_title, Role::Body, tokens.text.one).named("head", "where").medium().cut();
			div().id("lesson-title").min_w_0().max_w(relative(0.5)).px(px(6.)).child(title).tooltip(move |window, cx| Tooltip::new(tip_title.clone()).build(window, cx)).into_any_element()
		}
	};
	let plugins = plugins.filter(|_| width != Width::Narrow).map(|plugins| plugin_words(plugins, cx));
	let find = {
		let lesson = lesson.clone();
		keys::icon("head", "find", IconName::Search, "Find", cx).selected(finding.is_some()).on_click(move |_, window, cx| lesson.update(cx, |lesson, cx| lesson.toggle_find(window, cx)))
	};
	let more = keys::icon("head", "more", IconName::Ellipsis, "More", cx).tip(not_built::tip("The lesson's menu"));
	h_flex().flex_1().min_w_0().gap(px(4.)).children(place).child(middle).child(div().flex_1()).children(plugins).child(find).child(more).into_any_element()
}

/// The find field in the title's place, "3 of 12", and the keys to the place before and after.
fn find_row(lesson: &Entity<LessonPage>, field: &Entity<gpui_kit::component::input::InputState>, count: usize, at: Option<usize>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let well = div().w(px(220.)).h(tokens.size.bar_key).px(px(8.)).flex().items_center().rounded(tokens.radius.key).bg(tokens.surface.raised).child(Input::new(field).appearance(false).text_size(tokens.type_.ui.size));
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
		let label = view["manifest"]["lesson"]["label"].str_or_empty().to_owned();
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
