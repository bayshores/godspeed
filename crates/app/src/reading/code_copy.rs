//! Quiet hover-revealed Copy key for fenced code blocks in the teacher's text. At rest the corner
//! is empty; hovering it (or clicking to copy) fades the Copy key in over `110ms`, flips to "Copied" with a check icon, then returns to rest asking zero
//! frames.

use std::time::Duration;

use gpui_kit::base::text::CodeBlock;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClipboardItem, ElementId, Task, Window, div, px};

use crate::kit::ctl;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};

/// How long the Copy key confirms "Copied" before returning to "Copy".
pub(crate) const COPIED_FOR: Duration = Duration::from_millis(1500);

struct CopyState {
	copied: bool,
	hovered: bool,
	_reset: Task<()>,
}

impl CopyState {
	fn new() -> Self {
		Self { copied: false, hovered: false, _reset: Task::ready(()) }
	}
}

/// Renders the top-right corner of one fenced code block: its hover-revealed Copy key. `owner` scopes state and element ids to the
/// enclosing `TeacherText` so two passages with code blocks at the same offset never collide.
pub(crate) fn actions(owner: u64, block: &CodeBlock, window: &mut Window, cx: &mut App) -> AnyElement {
	let (page_well, text_two, right, hover_mv) = {
		let look = cx.look();
		(look.tokens.surface.well, look.tokens.text.two, look.tokens.status.right, look.moves.hover)
	};
	let place = block.span.map_or(0, |span| span.start);
	let key = format!("{owner}-{place}");
	let state = window.use_keyed_state(format!("code-copy-{key}"), cx, |_, _| CopyState::new());
	let (copied, hovered) = {
		let read = state.read(cx);
		(read.copied, read.hovered)
	};
	let code = block.code();

	let visible = hovered || copied;
	let mv = if visible { hover_mv.enter } else { hover_mv.leave };
	let ns = ElementId::Name(format!("code-copy-vis-{key}").into());
	let alpha = window.with_element_namespace(ns, |window| motion::to("alpha", if visible { 1. } else { 0. }, mv, Travel::Tone, window, cx)).clamp(0., 1.);

	let (glyph, label, tone, label_name) = if copied {
		(PixelGlyph::Check, "Copied", right, format!("copy-code-copied-{key}"))
	} else {
		(PixelGlyph::Copy, "Copy", text_two, format!("copy-code-copy-{key}"))
	};
	let control_name = format!("copy-code-{key}");
	let click_state = state.clone();
	let button = Key::new(ctl("reading", &control_name), KeyKind::Tile)
		.min_h(cx.look().tokens.size.key)
		.px(px(8.))
		.py(px(2.))
		.gap(px(5.))
		.child(PixelIcon::new(glyph).color(tone))
		.child(Words::new(label, Role::Key, tone).named("reading", &label_name))
		.on_click(move |_, _, cx| {
			cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()));
			click_state.update(cx, |this, cx| {
				this.copied = true;
				this._reset = cx.spawn(async move |this, cx| {
					cx.background_executor().timer(COPIED_FOR).await;
					this.update(cx, |this, cx| {
						this.copied = false;
						cx.notify();
					})
					.unwrap_or_default();
				});
				cx.notify();
			});
		});

	let hover_state = state.clone();
	h_flex()
		.id(ElementId::Name(format!("code-actions-{key}").into()))
		.bg(page_well.opacity(alpha))
		.items_center()
		.gap(px(6.))
		.on_hover(move |over, _, cx| {
			if hover_state.read(cx).hovered != *over {
				hover_state.update(cx, |this, cx| {
					this.hovered = *over;
					cx.notify();
				});
			}
		})
		.child(div().opacity(alpha).child(button))
		.into_any_element()
}
