//! Top-bar navigation tabs (`Home`, space tabs, and active sub-page crumbs).

use gpui_kit::base::Selectable;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Hsla, MouseButton, Pixels, Window, div, px};

use super::menus::space_more_control;
use super::super::lesson_head::{lesson_bar_crumb, talk_bar_crumb};
use super::super::mock::mock_bar_crumb;
use crate::kit::cheat_sheet::head::cheat_sheet_bar_crumb;
use crate::kit::ctl;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::pixel;
use crate::kit::popup;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::look::compose::{DeadlineHead, FrameParts, Head};
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;

pub(super) fn top_tab(
	(thing, label): (&str, &'static str),
	(lit, has_marker): (bool, bool),
	(lit_ink, pad_x): (Hsla, Pixels),
	on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let fg = if lit { lit_ink } else { tokens.bar.ink };
	let words = Words::new(label, Role::Ui, fg).fixed().named("nav", thing);
	let mut key = Key::new(ctl("nav", thing), KeyKind::Bar)
		.flex_none()
		.h(tokens.size.bar_word_h())
		.px(pad_x)
		.corner(px(0.))
		.child(if lit { words.medium() } else { words })
		.on_click(on_click);
	if lit && has_marker {
		key = key.slid(true);
	} else if lit {
		key = key.selected(true).fill(tokens.surface.page);
	}
	key.into_any_element()
}

pub(super) struct SpaceTabCfg {
	pub(super) lit: bool,
	pub(super) has_marker: bool,
	pub(super) ink: Hsla,
	pub(super) crumb_op: f32,
	pub(super) max_w: Pixels,
	/// The room the strip has, which the lit tab and its crumb never pass.
	pub(super) lit_max: Option<Pixels>,
	pub(super) compact: bool,
	/// Collapses unlit space tabs to their colored square on narrow two-line windows (`< 860 px`).
	pub(super) square_only: bool,
	/// Hides `"N New"` badges on unlit space tabs while a Study session crumb occupies the bar.
	pub(super) quiet_tags: bool,
}

pub(super) fn space_tab_render(parts: &FrameParts, space: &Space, cfg: SpaceTabCfg, window: &mut Window, cx: &mut App) -> AnyElement {
	let thing = format!("space-{}", space.id);
	let menu_id = format!("space-more:{}", space.id);
	let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
	let fill = {
		let spaces = &cx.look().tokens.spaces;
		spaces[space.color_index % spaces.len()].fill
	};
	let crumb = cfg.lit.then(|| active_crumb(parts, (cfg.ink, fill), cfg.crumb_op, cfg.compact, window, cx)).flatten();
	let tokens = &cx.look().tokens;
	let sq = if cfg.lit { square(space.color_index, cx).bg(cfg.ink) } else { square(space.color_index, cx) };
	let name = Words::new(space.name.clone(), Role::Ui, cfg.ink).fixed().named("nav", &thing).cut();
	let name = if cfg.lit { name.medium() } else { name };
	let fresh = parts.new_files.get(&space.id).copied().unwrap_or_default();
	let work_tag = (fresh > 0 && !cfg.compact && crumb.is_none() && (!cfg.quiet_tags || cfg.lit)).then(|| {
		let count = format!("{fresh} New");
		let (tag_bg, tag_fg) = if cfg.lit { (cfg.ink, fill) } else { (tokens.bar.highlight, tokens.bar.ink) };
		let tag_h = (tokens.bar_type.small.line + px(2.)).max(px(22.));
		div()
			.relative()
			.flex_none()
			.h(tag_h)
			.px(px(6.))
			.flex()
			.items_center()
			.child(pixel::notched_backdrop(tag_bg, None))
			.child(Words::new(count, Role::Small, tag_fg).fixed().named("nav", &format!("work-{}", space.id)))
	});
	let pad_x = if cfg.compact && cfg.quiet_tags && !cfg.lit {
		px(6.)
	} else if cfg.compact {
		px(8.)
	} else if cfg.quiet_tags && !cfg.lit {
		px(10.)
	} else {
		px(16.)
	};
	let word_h = tokens.size.bar_word_h();
	let on_space_click = {
		let frame = parts.frame.clone();
		let target = progress;
		move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
			frame.update(cx, |f, cx| {
				if f.place() == target {
					f.close_space_inline(cx);
				} else {
					f.go(target.clone(), cx);
				}
			});
		}
	};
	let mut tab = if cfg.square_only {
		Key::new(ctl("nav", &thing), KeyKind::Bar)
			.flex_none()
			.h(word_h)
			.px(px(10.))
			.corner(px(0.))
			.tip(space.name.clone())
			.child(sq)
			.on_click(on_space_click)
	} else {
		Key::new(ctl("nav", &thing), KeyKind::Bar)
			.h(word_h)
			.px(pad_x)
			.gap(px(8.))
			.corner(px(0.))
			.min_w_0()
			.flex_shrink(1.)
			.max_w(cfg.max_w)
			.child(sq)
			.child(div().min_w_0().flex_shrink(1.).flex().child(name))
			.children(work_tag)
			.on_click(on_space_click)
	};
	if cfg.lit && cfg.has_marker {
		tab = tab.slid(true);
	} else if cfg.lit {
		tab = tab.selected(true).fill(fill);
	}
	let show_more = (cfg.lit && crumb.is_none()) || popup::is_shown(&menu_id, cx);
	let more = space_more_control(&parts.frame, space, &menu_id, (show_more, cfg.lit, cfg.has_marker, cfg.ink, fill), window, cx);
	let right_id = menu_id.clone();
	h_flex()
		.id(ElementId::Name(format!("space-tab:{}", space.id).into()))
		.h_full()
		.items_center()
		.when(cfg.lit && !cfg.has_marker, |el| el.bg(fill))
		// Never wider than the strip, so one lit tab and its crumb never make the strip scroll.
		.when(cfg.lit, |el| el.flex_none().when_some(cfg.lit_max, |el, max| el.max_w(max)))
		.when(!cfg.lit, |el| el.min_w_0().flex_shrink(1.).max_w(cfg.max_w))
		.on_mouse_down(MouseButton::Right, move |_, window, cx| {
			cx.stop_propagation();
			let _ = popup::open(&right_id, window, cx);
		})
		.child(tab)
		.children(crumb)
		.child(more)
		.into_any_element()
}

pub(super) fn active_crumb(parts: &FrameParts, (ink, block_bg): (Hsla, Hsla), opacity: f32, narrow: bool, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let inner = match &parts.head {
		Head::Lesson { lesson, .. } => Some(lesson_bar_crumb(lesson, ink, narrow, window, cx)),
		Head::Talk { ask, .. } => Some(talk_bar_crumb(ask, !parts.spaces.is_empty(), ink, narrow, window, cx)),
		Head::Deadline(info) => Some(deadline_crumb(info, ink, narrow)),
		Head::CheatSheet { deadline_id, deadline_name, .. } => Some(cheat_sheet_bar_crumb(&parts.frame, deadline_id, deadline_name, (ink, block_bg), narrow, window, cx)),
		Head::Mock { mock, .. } => Some(mock_bar_crumb(&parts.frame, mock, (ink, block_bg), narrow, window, cx)),
		_ => None,
	}?;
	Some(
		h_flex()
			.min_w_0()
			// The crumb gives way before the space's own name does.
			.flex_shrink(9999.)
			.items_center()
			.gap(px(if narrow { 8. } else { 10. }))
			.pr(px(if narrow { 8. } else { 14. }))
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
		.child(Words::new(info.title.clone(), Role::Ui, ink).fixed().named("head", "where").medium().cut())
		.into_any_element()
}
