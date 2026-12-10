//! The top bar's tabs: Home and each open space, a glass tile as wide as its name with room kept for
//! the name in Medium, so opening a tab never moves the others. A space's tile also says, in its
//! own size at the quiet tone, how many files are new and how many days are left to its nearest
//! deadline. The open tab holds the crumb or its `⋮` on the lit glass.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Hsla, MouseButton, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use super::lit::lit_glass;
use super::menus::space_more_control;
use super::super::lesson_head::lesson_bar_crumb;
use super::super::mock::mock_bar_crumb;
use crate::frame::{Frame, go_to};
use crate::kit::bar_tile::{self, INSIDE_GAP, PAD_X};
use crate::kit::cheat_sheet::head::cheat_sheet_bar_crumb;
use crate::kit::popup;
use crate::kit::words::{Role, TipPlace, Words, bar_width_of};
use crate::look::ActiveLook as _;
use crate::look::compose::{DeadlineHead, FrameParts, Head};
use crate::look::tokens::BAR_MORE_W;
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;

/// One tab of the bar.
pub(super) struct Tab {
	/// Its key among the row's tiles: "home" or "space:<id>".
	pub(super) key: SharedString,
	/// The space it opens; none for Home.
	pub(super) space: Option<Space>,
	pub(super) open: bool,
	/// The open tab holds the crumb of where the learner is inside it.
	pub(super) crumb: bool,
	/// The words after the name, each with its name: "2 New", "3 days".
	pub(super) tags: Vec<(String, SharedString)>,
}

impl Tab {
	pub(super) fn name(&self) -> SharedString {
		self.space.as_ref().map_or_else(|| SharedString::from("Home"), |space| space.name.clone())
	}

	fn thing(&self) -> String {
		self.space.as_ref().map_or_else(|| "home".to_owned(), |space| format!("space-{}", space.id))
	}

	/// The open space's tab shows its `⋮` while it holds no crumb.
	fn has_more(&self) -> bool {
		self.open && !self.crumb && self.space.is_some()
	}
}

/// How the tabs are drawn this frame.
#[derive(Clone, Copy)]
pub(super) struct TabLook {
	pub(super) compact: bool,
	/// A chat's crumb sits in the bar (a narrow window), so the other tabs' tags give way.
	pub(super) session_crumb: bool,
}

/// The most a tab's name takes before it is cut, as today's bar capped a tab.
fn name_cap(open: bool, look: TabLook) -> f32 {
	let tab = match (look.compact, look.session_crumb, open) {
		(true, true, true) => 180.,
		(true, true, false) => 132.,
		(true, false, true) => 200.,
		(true, false, false) => 160.,
		(false, _, _) => 460.,
	};
	tab - 2. * PAD_X
}

/// The tabs in the bar's order: Home, then each open space.
pub(super) fn tabs(parts: &FrameParts, (open_space, home_open): (Option<&str>, bool), (crumb_in_space, crumb_in_home): (bool, bool), look: TabLook) -> Vec<Tab> {
	let home = Tab { key: "home".into(), space: None, open: home_open, crumb: crumb_in_home, tags: Vec::new() };
	let spaces = parts.spaces.iter().map(|space| {
		let open = open_space == Some(space.id.as_ref());
		let crumb = open && crumb_in_space;
		let shows_tags = !look.compact && !crumb && (!look.session_crumb || open);
		let fresh = parts.new_files.get(&space.id).copied().unwrap_or_default();
		let mut tags = Vec::new();
		if shows_tags && fresh > 0 {
			tags.push((format!("work-{}", space.id), SharedString::from(format!("{fresh} New"))));
		}
		if let Some(days) = parts.space_days.get(&space.id).filter(|_| shows_tags) {
			tags.push((format!("days-{}", space.id), days.clone()));
		}
		Tab { key: format!("space:{}", space.id).into(), space: Some(space.clone()), open, crumb, tags }
	});
	std::iter::once(home).chain(spaces).collect()
}

/// The room a tab's name keeps: its width in Medium, up to its cap. It is rounded up a point, so
/// pixel snapping never cuts a name that fits.
fn name_room(tab: &Tab, look: TabLook, window: &Window, cx: &App) -> f32 {
	(f32::from(bar_width_of(&tab.name(), Role::Ui, true, window, cx)).ceil() + 1.).min(name_cap(tab.open, look))
}

/// The least room the fold keeps for the open tab's crumb, before other tabs fold; any room left
/// over is the crumb's too.
fn crumb_room(look: TabLook) -> f32 {
	if look.compact { 220. } else { 280. }
}

/// A tab's width as the fold counts it: its name's room, its tags, the open space's `⋮`, and the
/// room kept for a crumb.
pub(super) fn width(tab: &Tab, look: TabLook, window: &Window, cx: &App) -> f32 {
	let tags: f32 = tab.tags.iter().map(|(_, words)| INSIDE_GAP + f32::from(bar_width_of(words, Role::Ui, false, window, cx))).sum();
	let more = if tab.has_more() { BAR_MORE_W } else { 0. };
	let crumb = if tab.crumb { crumb_room(look) - (PAD_X - INSIDE_GAP) } else { 0. };
	2. * PAD_X + name_room(tab, look, window, cx) + tags + more + crumb
}

/// A tab's tile, moved `offset` from its place while it travels, holding `crumb` when it is open.
/// The open tab at rest carries the lit glass; `along` is how far the lit glass's glide to it has
/// come, which its `⋮` fades in by.
pub(super) fn tab_tile(frame: &Entity<Frame>, tab: &Tab, crumb: Option<AnyElement>, (look, along, lit_here): (TabLook, f32, bool), offset: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (ink, quiet, tile_h) = (tokens.bar.ink, tokens.bar.muted, tokens.size.bar_tile_h());
	let thing = tab.thing();
	let name_w = px(name_room(tab, look, window, cx));
	let name = Words::new(tab.name(), Role::Ui, ink).fixed().named("nav", &thing);
	let name = if tab.space.is_some() { name.cut().publish_cut() } else { name };
	let name = if tab.open { name.medium() } else { name };
	let tags = tab.tags.iter().map(|(tag, words)| Words::new(words.clone(), Role::Ui, quiet).fixed().named("nav", tag));
	let mut key = bar_tile::tile("nav", &thing, cx)
		.pr(px(if tab.crumb { INSIDE_GAP } else { PAD_X }))
		.child(div().w(name_w).min_w_0().flex_shrink(1.).flex().child(name))
		.children(tags)
		.on_click(on_tab_click(frame, tab, window));
	if let Some(space) = &tab.space {
		key = key.min_w_0().flex_shrink(1.).cut_tip(space.name.clone(), format!("nav:{thing}"), TipPlace::BelowBarAuto);
	}
	if tab.open {
		// The lit glass under it is its fill.
		key = key.slid(lit_here);
	}
	let more = tab.space.as_ref().map(|space| {
		let menu_id = format!("space-more:{}", space.id);
		// A right-click on another tab opens the menu from an anchor of no width, so no tab moves.
		space_more_control(frame, space, &menu_id, (tab.has_more(), ink, more_opacity(along)), window, cx)
	});
	let right_menu = tab.space.as_ref().map(|space| format!("space-more:{}", space.id));
	h_flex()
		.id(ElementId::Name(format!("tab-tile:{}", tab.key).into()))
		.relative()
		.left(offset)
		.h(tile_h)
		.items_center()
		.when(tab.open, |el| el.min_w_0().flex_shrink(1.))
		.when(!tab.open, |el| el.flex_none())
		.when(tab.open && lit_here, |el| el.child(div().absolute().inset_0().child(lit_glass(cx))))
		.when_some(right_menu, |el, menu_id| {
			el.on_mouse_down(MouseButton::Right, move |_, window, cx| {
				cx.stop_propagation();
				let _ = popup::open(&menu_id, window, cx);
			})
		})
		.child(key)
		.children(crumb)
		.children(more)
		.test_support()
		.into_any_element()
}

/// A space's tab opens its page, or closes the space's chat when its page is already open; Home's
/// opens Home.
fn on_tab_click(frame: &Entity<Frame>, tab: &Tab, window: &mut Window) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
	let target = tab.space.as_ref().map(|space| Place::Space { id: space.id.clone(), page: SpacePage::Progress });
	let home = target.is_none().then(|| go_to(frame, Place::Home, window));
	let frame = frame.clone();
	move |event, window, cx| match (&target, &home) {
		(Some(target), _) => frame.update(cx, |f, cx| {
			if f.place() == *target {
				f.close_space_inline(cx);
			} else {
				f.go(target.clone(), cx);
			}
		}),
		(None, Some(home)) => home(event, window, cx),
		(None, None) => {}
	}
}

/// How visible the open space's `⋮` is `along` the lit glass's glide (`0.0..=1.0`): it fades in
/// last, once the glass nears its slot.
fn more_opacity(along: f32) -> f32 {
	((along.clamp(0., 1.) - 0.75) / 0.25).clamp(0., 1.)
}

/// The room between the parts of a crumb.
const CRUMB_GAP: f32 = 6.;

pub(super) fn active_crumb(parts: &FrameParts, ink: Hsla, opacity: f32, (narrow, show_lesson_crumb): (bool, bool), window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let has_more = show_lesson_crumb && matches!(parts.head, Head::Lesson { .. });
	// The crumb's name gives way first, but never past the parts that cannot shrink, or they would
	// spill out over the tile after the tab.
	let sep_w = f32::from(bar_width_of("›", Role::Ui, false, window, cx)) + CRUMB_GAP;
	let fixed = sep_w
		+ match &parts.head {
			Head::Lesson { .. } if has_more => BAR_MORE_W,
			Head::CheatSheet { .. } => CRUMB_GAP + sep_w + 8. + f32::from(bar_width_of("Cheat sheet", Role::Ui, true, window, cx)),
			_ => 0.,
		};
	let inner = match &parts.head {
		Head::Lesson { lesson, .. } if show_lesson_crumb => Some(lesson_bar_crumb(lesson, ink, narrow, window, cx)),
		Head::Deadline(info) => Some(deadline_crumb(info, ink, narrow)),
		Head::CheatSheet { deadline_id, deadline_name, .. } => Some(cheat_sheet_bar_crumb(&parts.frame, deadline_id, deadline_name, ink, narrow, window, cx)),
		Head::Mock { mock, .. } => Some(mock_bar_crumb(&parts.frame, mock, ink, narrow, window, cx)),
		_ => None,
	}?;
	Some(
		h_flex()
			.min_w(px(fixed.ceil()))
			// The crumb gives way before the space's own name does.
			.flex_shrink(9999.)
			.items_center()
			.gap(px(CRUMB_GAP))
			.when(!has_more, |el| el.pr(px(if narrow { 8. } else { PAD_X })))
			.opacity(opacity)
			.child(div().flex_none().child(Words::new("›", Role::Ui, ink).fixed().named("top-bar", "crumb-sep")))
			.child(inner)
			.into_any_element(),
	)
}

fn deadline_crumb(info: &DeadlineHead, ink: Hsla, narrow: bool) -> AnyElement {
	div()
		.max_w(px(if narrow { 130. } else { 480. }))
		.min_w_0()
		.pl(px(8.))
		.child(Words::new(info.title.clone(), Role::Ui, ink).fixed().named("head", "where").medium().cut().in_bar())
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use super::more_opacity;

	#[test]
	fn the_open_spaces_more_key_fades_in_over_the_last_quarter_of_the_glide() {
		assert_eq!(more_opacity(0.), 0.);
		assert_eq!(more_opacity(0.75), 0.);
		assert!((more_opacity(0.875) - 0.5).abs() < 1e-6);
		assert_eq!(more_opacity(1.), 1.);
	}
}
