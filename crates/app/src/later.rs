//! Updating a view after the update that holds it has returned. gpui panics when a view is updated
//! from inside its own update, which a callback of that view (a read landing, an event) easily does.

use gpui_kit::{AnyWindowHandle, App, Context, Entity, Window};

/// Runs `change` on `entity` in `window` once the current update has returned.
pub(crate) fn update_later<T: 'static>(window: AnyWindowHandle, entity: Entity<T>, cx: &mut App, change: impl FnOnce(&mut T, &mut Window, &mut Context<T>) + 'static) {
	cx.defer(move |cx| {
		// Err only when the window has closed, and then nothing is left to change.
		let _ = window.update(cx, |_, window, cx| entity.update(cx, |view, cx| change(view, window, cx)));
	});
}
