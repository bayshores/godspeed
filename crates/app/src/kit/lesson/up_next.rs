//! The next topic's title above its opener (`Block::UpNext`): a quiet glass card that names what
//! the lesson goes on to. It has no key: answering the opener goes on.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, div, px};

use crate::kit::glass;
use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;

/// Draws "Up next: {title}".
pub(crate) fn up_next_card(title: &SharedString, at: usize, cx: &mut App) -> AnyElement {
	let ink = cx.look().tokens.text.one;
	let words = Words::new(format!("Up next: {title}"), Role::Section, ink).named("lesson", &format!("up-next-{at}")).wraps();
	div()
		.id(reg(&format!("lesson:up-next-{at}")))
		.w_full()
		.px(px(20.))
		.py(px(16.))
		.relative()
		.child(glass::backdrop(cx.look().tokens.glass.card))
		.child(words)
		.test_support()
		.into_any_element()
}
