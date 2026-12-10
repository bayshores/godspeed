//! The window's minimize, maximize and close keys at the right end of the top bar, where a window
//! without the system's title bar keeps them: always on Windows, and on Linux when the system
//! draws no title bar. On Windows each key is also the system's own button area, so a mouse press
//! there is the system's own button press, snap layouts on maximize included; the key itself
//! answers only the keyboard there.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{Action, AnyElement, App, ClickEvent, Window, WindowControlArea, div, px};

use crate::frame::window::has_server_titlebar;
use crate::kit::ctl;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::look::ActiveLook as _;
use crate::os::menus::{CloseWindow, MinimizeWindow, ZoomWindow};

/// A window key's width, the system's own.
const KEY_W: f32 = 46.;

/// A key's name, its tip, its glyph, the system's area for it and what a press does.
type WindowKey = (&'static str, &'static str, PixelGlyph, WindowControlArea, Box<dyn Action>);

/// The window keys, when the system draws none.
pub(super) fn window_keys(window: &Window, cx: &App) -> Option<AnyElement> {
	let system_draws_them = cfg!(target_os = "macos") || has_server_titlebar(window);
	if system_draws_them {
		return None;
	}
	let (maximize, glyph) = if window.is_maximized() { ("Restore", PixelGlyph::Restore) } else { ("Maximize", PixelGlyph::Maximize) };
	let keys: [WindowKey; 3] = [
		("minimize", "Minimize", PixelGlyph::Minus, WindowControlArea::Min, Box::new(MinimizeWindow)),
		("maximize", maximize, glyph, WindowControlArea::Max, Box::new(ZoomWindow)),
		("close", "Close", PixelGlyph::Close, WindowControlArea::Close, Box::new(CloseWindow)),
	];
	let tokens = &cx.look().tokens;
	let ink = tokens.bar.ink;
	// The system's own buttons are as tall as the bar's line, flush with its edges.
	let line_h = tokens.size.bar_h;
	let keys = keys.map(|(thing, tip, glyph, area, action)| {
		let mut key = Key::new(ctl("top-bar", thing), KeyKind::Bar)
			.h(line_h)
			.w(px(KEY_W))
			.corner(px(0.))
			.justify_center()
			.tip(tip)
			.child(PixelIcon::new(glyph).color(ink))
			.on_click(move |event, window, cx| {
				// On Windows a mouse press on the key is the system's own button press.
				if !(cfg!(target_os = "windows") && matches!(event, ClickEvent::Mouse(_))) {
					window.dispatch_action(action.boxed_clone(), cx);
				}
			});
		if cfg!(target_os = "windows") {
			key = key.system_mouse();
		}
		div().flex_none().window_control_area(area).child(key)
	});
	Some(h_flex().flex_none().h_full().items_center().children(keys).into_any_element())
}
