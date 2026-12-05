//! The strip at the window's top that moves the window where the top bar is covered (a dialog,
//! the full picture) or absent (first-run onboarding). Every strip goes through
//! `frame::window::drags` so a press starts the move on mouse-down on every platform.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Pixels, TestSupportExt as _, Window, div, px};

use crate::frame::window::{MAC_TITLE_STRIP, drags, has_server_titlebar};

/// The id a strip at the window's top that moves it carries, for the checks that look for it.
pub(crate) const STRIP_ID: &str = "drag:title-strip";

/// The height of the strip over a covered layer (`bar`, zero with no bar): at least the Mac's
/// title bar strip unless the OS draws its own title bar.
pub(crate) fn covered_height(bar: Pixels, window: &Window) -> Pixels {
	if has_server_titlebar(window) { bar } else { bar.max(px(MAC_TITLE_STRIP)) }
}

/// A drag strip across the top of the window, `height` tall. With `occlude`, clicks and hovers
/// stop at the strip so controls behind a modal layer cannot be reached through it.
pub(crate) fn strip(height: Pixels, occlude: bool) -> AnyElement {
	let mut el = drags(div()).id(STRIP_ID).absolute().top_0().left_0().right_0().h(height);
	if occlude {
		el = el.occlude();
	}
	el.test_support().into_any_element()
}
