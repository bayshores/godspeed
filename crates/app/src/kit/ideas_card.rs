//! The "Ideas" key and the card it opens upward from a writing row, with its groups of lines to
//! send. Ask and the lesson share it; each page says what a picked line does.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};

use crate::derive::ideas::IdeaGroup;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::popup::{self, PopupControl};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;

/// What a picked line does on its page.
pub(crate) type OnIdea = Rc<dyn Fn(SharedString, &mut Window, &mut App)>;

/// The `"Ideas"` key on `page`'s writing row, opening an upward card of `groups`.
pub(crate) fn ideas_card(page: &'static str, groups: Vec<IdeaGroup>, on_pick: OnIdea, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let trigger = Key::new(ctl(page, "ideas"), KeyKind::Plain)
		.h(tokens.size.key)
		.px(px(12.))
		.gap(px(6.))
		.child(Icon::new(IconName::Target).size(px(14.)).text_color(tokens.text.two))
		.child(Words::new("Ideas", Role::Key, tokens.text.one).named(page, "ideas"));
	popup::card(
		format!("{page}-ideas"),
		trigger,
		Anchor::BottomLeft,
		move |control, _, cx| {
			let bar_ink = cx.look().tokens.bar.ink;
			let sections = groups.iter().enumerate().map(|(g_idx, group)| {
				let rows = idea_rows(page, (group, g_idx), (Some(control.clone()), "pop"), &on_pick, cx);
				v_flex()
					.w_full()
					.gap(px(6.))
					.child(Words::new(group.name.clone(), Role::Section, bar_ink).named(page, &format!("pop-group-{g_idx}")))
					.child(v_flex().w_full().gap(px(4.)).children(rows))
			});
			let body = v_flex().w_full().gap(px(14.)).children(sections);
			div().id(reg(&format!("{page}:ideas-scroll"))).w_full().max_h(px(360.)).overflow_y_scroll().child(body).test_support().into_any_element()
		},
		window,
		cx,
	)
}

/// The rows of `group`, named `<prefix>-idea-<group>-<line>`: borderless menu-style rows inside
/// the floating card when `control` is present, or flat rows on the page. Unavailable ideas sit in
/// a dimmed recessed tone so pressable prompts stand out cleanly without boxed row piles.
pub(crate) fn idea_rows(page: &str, (group, g_idx): (&IdeaGroup, usize), (control, prefix): (Option<PopupControl>, &str), on_pick: &OnIdea, cx: &App) -> Vec<AnyElement> {
	let tokens = &cx.look().tokens;
	let in_popup = control.is_some();
	let (fg, muted, unavailable_bg, kind, hover_bg) = if in_popup {
		(tokens.bar.ink, tokens.bar.muted, tokens.floating_popup_card(), KeyKind::Bar, Some(tokens.floating_popup_hover()))
	} else {
		(tokens.text.one, tokens.text.two, tokens.surface.hover, KeyKind::Flat, None)
	};
	group
		.ideas
		.iter()
		.enumerate()
		.map(|(i_idx, idea)| {
			let tag = format!("{prefix}-idea-{g_idx}-{i_idx}");
			if let Some(needs) = &idea.needs {
				return v_flex()
					.w_full()
					.px(px(12.))
					.py(px(7.))
					.gap(px(2.))
					.rounded(tokens.radius.row)
					.bg(unavailable_bg)
					.opacity(0.72)
					.child(Words::new(idea.line.clone(), Role::Ui, muted).named(page, &tag).wraps())
					.child(Words::new(needs.clone(), Role::Small, muted).named(page, &format!("{tag}-needs")).wraps())
					.into_any_element();
			}
			let (line, control, on_pick) = (idea.line.clone(), control.clone(), on_pick.clone());
			let row = Key::new(ctl(page, &tag), kind)
				.w_full()
				.min_h(px(36.))
				.px(px(12.))
				.py(px(6.))
				.corner(tokens.radius.row)
				.child(Words::new(idea.line.clone(), Role::Ui, fg).named(page, &tag).wraps())
				.on_click(move |_, window, cx| {
					if let Some(control) = &control {
						control.close(window, cx);
					}
					on_pick(line.clone(), window, cx);
				});
			if let Some(hover) = hover_bg {
				div().w_full().rounded(tokens.radius.row).hover(move |s| s.bg(hover)).child(row).into_any_element()
			} else {
				row.into_any_element()
			}
		})
		.collect()
}
