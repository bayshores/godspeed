//! Quiet Copy key for fenced code blocks in the teacher's text. Clicking copies the block's exact
//! code to the clipboard and briefly flips to "Copied" with a check icon, then returns to rest
//! asking zero frames.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::text::CodeBlock;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClipboardItem, Task, Window, px};

use crate::kit::ctl;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;

/// How long the Copy key confirms "Copied" before returning to "Copy".
pub(super) const COPIED_FOR: Duration = Duration::from_millis(1500);

struct CopyState {
	copied: bool,
	_reset: Task<()>,
}

impl CopyState {
	fn new() -> Self {
		Self { copied: false, _reset: Task::ready(()) }
	}
}

/// Renders the top-right corner actions for one fenced code block: the quiet language tag (when
/// present) beside a Copy key. `owner` scopes state and element ids to the enclosing `TeacherText`
/// so two passages with code blocks at the same offset never collide.
pub(crate) fn actions(owner: u64, block: &CodeBlock, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (icon_size, text_two, text_three, right) = (px(13.), tokens.text.two, tokens.text.three, tokens.status.right);
	let place = block.span.map_or(0, |span| span.start);
	let key = format!("{owner}-{place}");
	let state = window.use_keyed_state(format!("code-copy-{key}"), cx, |_, _| CopyState::new());
	let copied = state.read(cx).copied;
	let code = block.code();
	let lang = block.lang().filter(|lang| !lang.is_empty());

	let (icon, label, tone, label_name) = if copied {
		(IconName::Check, "Copied", right, format!("copy-code-copied-{key}"))
	} else {
		(IconName::Copy, "Copy", text_two, format!("copy-code-copy-{key}"))
	};
	let control_name = format!("copy-code-{key}");
	let button = Key::new(ctl("reading", &control_name), KeyKind::OnRaised)
		.h(px(24.))
		.px(px(8.))
		.gap(px(5.))
		.child(Icon::new(icon).size(icon_size).text_color(tone))
		.child(Words::new(label, Role::Ui, tone).named("reading", &label_name))
		.on_click(move |_, _, cx| {
			cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()));
			state.update(cx, |this, cx| {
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

	h_flex()
		.items_center()
		.gap(px(6.))
		.when_some(lang, |row, lang| row.child(Words::new(lang, Role::Ui, text_three)))
		.child(button)
		.into_any_element()
}
