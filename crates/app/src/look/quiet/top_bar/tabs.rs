//! The top bar's tabs: each open space, a glass tile as wide as its name with room kept for the
//! name in Medium, so opening a tab never moves the others. A space's tile also says, in its
//! own size at the quiet tone, how many files are new and how many days are left to its nearest
//! deadline. The open tab holds the crumb or its `⋮` on the lit glass.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, Entity, Hsla, MouseButton, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use super::between_looks;
use super::lit::lit_glass;
use super::menus::space_more_control;
use super::super::lesson_head::lesson_bar_crumb;
use super::super::mock::mock_bar_crumb;
use crate::frame::Frame;
use crate::kit::bar_tile::{self, INSIDE_GAP, PAD_X};
use crate::kit::popup;
use crate::kit::words::{Role, TipPlace, Words, bar_width_of};
use crate::look::ActiveLook as _;
use crate::look::compose::{DeadlineHead, FrameParts, Head};
use crate::look::tokens::BAR_MORE_W;
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;

/// One tab of the bar.
pub(super) struct Tab {
	/// Its key among the row's tiles: "space:<id>".
	pub(super) key: SharedString,
	/// The space it opens.
	pub(super) space: Space,
	pub(super) open: bool,
	/// The open tab holds the crumb of where the learner is inside it.
	pub(super) crumb: bool,
	/// The words after the name: "2 New", "3 days".
	pub(super) tags: Vec<Tag>,
	/// How much of the open space's `⋮` room shows, 0 to 1, on its way with the tags.
	pub(super) more: f32,
}

/// Words after a tab's name.
pub(super) struct Tag {
	/// Its name among the bar's words: `work-<space>` or `days-<space>`.
	pub(super) thing: String,
	pub(super) words: SharedString,
	/// The open space's page says these words in large words now, so the tab leaves them out.
	pub(super) said: bool,
	/// How much of it shows, 0 to 1, on its way to leaving or coming back.
	pub(super) shown: f32,
}

impl Tab {
	pub(super) fn name(&self) -> SharedString {
		self.space.name.clone()
	}

	fn thing(&self) -> String {
		format!("space-{}", self.space.id)
	}

	/// The open space's tab shows its `⋮` while it holds no crumb.
	pub(super) fn has_more(&self) -> bool {
		self.open && !self.crumb
	}
}

/// How the tabs are drawn this frame.
#[derive(Clone, Copy)]
pub(super) struct TabLook {
	pub(super) compact: bool,
	/// A chat's crumb sits in the bar (a narrow window), so the other tabs' tags give way.
	pub(super) session_crumb: bool,
}

/// The most a tab's name takes before it is cut, as today's bar capped a tab. It changes at once
/// with the look, so the row folds once for the new look and its tiles travel there.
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

/// The tabs in the bar's order: each open space.
pub(super) fn tabs(parts: &FrameParts, open_space: Option<&str>, crumb_in_space: bool, look: TabLook) -> Vec<Tab> {
	parts.spaces.iter().map(|space| {
		let open = open_space == Some(space.id.as_ref());
		let crumb = open && crumb_in_space;
		let shows_tags = !look.compact && !crumb && (!look.session_crumb || open);
		let fresh = parts.new_files.get(&space.id).copied().unwrap_or_default();
		let mut tags = Vec::new();
		if shows_tags && fresh > 0 {
			tags.push(Tag { thing: format!("work-{}", space.id), words: format!("{fresh} New").into(), said: false, shown: 1. });
		}
		if let Some(days) = parts.space_days.get(&space.id).filter(|_| shows_tags) {
			let said = parts.days_said.as_ref() == Some(&days.deadline);
			tags.push(Tag { thing: format!("days-{}", space.id), words: days.words.clone(), said, shown: 1. });
		}
		Tab { key: format!("space:{}", space.id).into(), space: space.clone(), open, crumb, tags, more: 0. }
	})
	.collect()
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

/// A tab's width as the fold counts it: its name's room, the part of its tags and `⋮` that shows,
/// or `at_rest` that will show, and the room kept for a crumb.
pub(super) fn width(tab: &Tab, look: TabLook, at_rest: bool, window: &Window, cx: &App) -> f32 {
	width_with(tab, look, crumb_room(look), at_rest, window, cx)
}

/// A tab's width once its tags and `⋮` are at rest, with `crumb` points for its crumb when it holds
/// one: what the bar counts when it picks one line or two, so it picks once for each change.
pub(super) fn rest_width(tab: &Tab, look: TabLook, crumb: f32, window: &Window, cx: &App) -> f32 {
	width_with(tab, look, crumb, true, window, cx)
}

fn width_with(tab: &Tab, look: TabLook, crumb: f32, at_rest: bool, window: &Window, cx: &App) -> f32 {
	// A tab with a crumb ends at the crumb's own padding, not its own.
	let crumb = if tab.crumb { crumb - (PAD_X - INSIDE_GAP) } else { 0. };
	2. * PAD_X + name_room(tab, look, window, cx) + tail_width(tab, at_rest, window, cx) + crumb
}

/// The room after a tab's name that comes and goes, its tags and the open space's `⋮`: as much of
/// each as shows, or at rest as much as will show.
pub(super) fn tail_width(tab: &Tab, at_rest: bool, window: &Window, cx: &App) -> f32 {
	let share = |tag: &Tag| if !at_rest { tag.shown } else if tag.said { 0. } else { 1. };
	let tags: f32 = tab.tags.iter().map(|tag| (INSIDE_GAP + f32::from(bar_width_of(&tag.words, Role::Ui, false, window, cx))) * share(tag)).sum();
	let more = if !at_rest { tab.more } else if tab.has_more() { 1. } else { 0. };
	tags + BAR_MORE_W * more
}

/// A tab's tile, moved `offset` from its place while it travels, holding `crumb` when it is open.
/// The open tab at rest carries the lit glass; `along` is how far the lit glass's glide to it has
/// come, which its `⋮` fades in by. When `frame` is `None` (a tab riding out of the row), the tile
/// is drawn without its click or menu.
pub(super) fn tab_tile(frame: Option<&Entity<Frame>>, tab: &Tab, crumb: Option<AnyElement>, (look, along, lit_here): (TabLook, f32, bool), offset: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (ink, quiet, tile_h) = (tokens.bar.ink, tokens.bar.muted, tokens.size.bar_tile_h());
	let thing = tab.thing();
	let name_w = px(name_room(tab, look, window, cx));
	let name = Words::new(tab.name(), Role::Ui, ink).fixed().named("nav", &thing);
	let name = name.cut().publish_cut();
	let name = if tab.open { name.medium() } else { name };
	let tags: Vec<AnyElement> = tab
		.tags
		.iter()
		.filter(|tag| tag.shown > 0.)
		.map(|tag| {
			let words = Words::new(tag.words.clone(), Role::Ui, quiet).fixed().named("nav", &tag.thing);
			if tag.shown >= 1. {
				return words.into_any_element();
			}
			bar_tile::sharing(words, &tag.thing, f32::from(bar_width_of(&tag.words, Role::Ui, false, window, cx)), tag.shown)
		})
		.collect();
	let name_box = div().w(name_w).min_w_0().flex_shrink(1.).flex().child(name);
	let Some(frame) = frame else {
		let tile = bar_tile::still(cx).child(name_box).children(tags);
		let more = (tab.more > 0.).then(|| div().flex_none().w(px(BAR_MORE_W * tab.more)));
		return h_flex()
			.id(ElementId::Name(format!("tab-tile:{}", tab.key).into()))
			.relative()
			.left(offset)
			.h(tile_h)
			.items_center()
			.flex_none()
			.child(tile)
			.children(more)
			.test_support()
			.into_any_element();
	};
	// Its name for screen readers says its tags, also one the page says for it.
	let label = std::iter::once(tab.name().to_string()).chain(tab.tags.iter().map(|tag| tag.words.to_string())).collect::<Vec<_>>().join(", ");
	let mut key = bar_tile::tile("nav", &thing, cx)
		.aria_label(label)
		.pr(px(if tab.crumb { INSIDE_GAP } else { PAD_X }))
		.child(name_box)
		.children(tags)
		.on_click(on_tab_click(frame, tab))
		.min_w_0()
		.flex_shrink(1.)
		.cut_tip(tab.space.name.clone(), format!("nav:{thing}"), TipPlace::BelowBarAuto);
	if tab.open {
		// The lit glass under it is its fill.
		key = key.slid(lit_here);
	}
	let menu_id = format!("space-more:{}", tab.space.id);
	// A right-click on another tab opens the menu from an anchor of no width, so no tab moves.
	let control = space_more_control(frame, &tab.space, &menu_id, (tab.has_more(), ink, more_opacity(along)), window, cx);
	// At rest it is the `⋮` whole, or on another tab the menu's anchor of no width; on its way its
	// room takes its share, so the tabs after it make the tags' one move.
	let more = if tab.more >= 1. || (tab.more <= 0. && !tab.has_more()) {
		control
	} else {
		div().flex_none().w(px(BAR_MORE_W * tab.more)).overflow_hidden().child(control).into_any_element()
	};
	h_flex()
		.id(ElementId::Name(format!("tab-tile:{}", tab.key).into()))
		.relative()
		.left(offset)
		.h(tile_h)
		.items_center()
		.when(tab.open, |el| el.min_w_0().flex_shrink(1.))
		.when(!tab.open, |el| el.flex_none())
		.when(tab.open && lit_here, |el| el.child(div().absolute().inset_0().child(lit_glass(cx))))
		.on_mouse_down(MouseButton::Right, move |_, window, cx| {
			cx.stop_propagation();
			let _ = popup::open(&menu_id, window, cx);
		})
		.child(key)
		.children(crumb)
		.child(more)
		.test_support()
		.into_any_element()
}

/// A space's tab opens its page, or closes its Chats and files sheet when its page is already open.
fn on_tab_click(frame: &Entity<Frame>, tab: &Tab) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
	let target = Place::Space { id: tab.space.id.clone(), page: SpacePage::Progress };
	let frame = frame.clone();
	move |_, window, cx| {
		frame.update(cx, |f, cx| {
			if f.place() == target {
				f.progress().update(cx, |p, cx| p.close_sheet(window, cx));
			} else {
				f.go(target.clone(), cx);
			}
		});
	}
}

/// How visible the open space's `⋮` is `along` the lit glass's glide (`0.0..=1.0`): it fades in
/// last, once the glass nears its slot.
fn more_opacity(along: f32) -> f32 {
	((along.clamp(0., 1.) - 0.75) / 0.25).clamp(0., 1.)
}

/// The room between the parts of a crumb.
const CRUMB_GAP: f32 = 6.;

/// The least width of a crumb's link, as of every control.
const LINK_FLOOR: f32 = 24.;

/// The open tab's crumb, after a "›" when `in_tab` (or on its own lit glass tile when not, for a
/// chat in no space), and the least room it keeps: the parts that cannot shrink, its link at its
/// floor and its padding. `wide` is how far its room has traveled from the compact look's to the
/// wide look's, so what stands after it moves there and never jumps.
pub(super) fn active_crumb(parts: &FrameParts, ink: Hsla, opacity: f32, (wide, show_lesson_crumb, in_tab): (f32, bool, bool), window: &mut Window, cx: &mut App) -> Option<(Div, f32)> {
	let has_more = show_lesson_crumb && matches!(parts.head, Head::Lesson { .. });
	// The crumb's name gives way first, but never past the parts that cannot shrink, or they would
	// spill out over the tile after the tab.
	let sep_w = if in_tab { f32::from(bar_width_of("›", Role::Ui, false, window, cx)) + CRUMB_GAP } else { 0. };
	let fixed = sep_w
		+ match &parts.head {
			Head::Lesson { .. } if has_more => BAR_MORE_W,
			_ => 0.,
		};
	let (inner, inner_fixed) = match &parts.head {
		Head::Lesson { lesson, .. } if show_lesson_crumb => (lesson_bar_crumb(lesson, ink, wide, in_tab, window, cx), if in_tab { 0. } else { PAD_X - 8. }),
		Head::Deadline(info) => (deadline_crumb(info, ink, wide), 0.),
		Head::Mock { mock, .. } => mock_bar_crumb(&parts.frame, mock, ink, wide, window, cx),
		_ => return None,
	};
	let fixed = fixed + inner_fixed;
	let pad = if has_more { 0. } else { between_looks(8., PAD_X, wide) };
	let tile_h = cx.look().tokens.size.bar_tile_h();
	let crumb = h_flex()
		.min_w(px(fixed.ceil()))
		// The crumb gives way before the space's own name does.
		.flex_shrink(9999.)
		.items_center()
		.gap(px(CRUMB_GAP))
		.pr(px(pad))
		.opacity(opacity)
		.when(!in_tab, |crumb| crumb.relative().h(tile_h).child(div().absolute().inset_0().child(lit_glass(cx))))
		.when(in_tab, |crumb| crumb.child(div().flex_none().child(Words::new("›", Role::Ui, ink).fixed().named("top-bar", "crumb-sep"))))
		.child(inner);
	Some((crumb, fixed + LINK_FLOOR + pad))
}

fn deadline_crumb(info: &DeadlineHead, ink: Hsla, wide: f32) -> AnyElement {
	div()
		.max_w(px(between_looks(130., 480., wide)))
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
