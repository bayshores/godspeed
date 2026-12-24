//! A sheet under its key: a glass sheet the learner works in (Search, the teacher's panel) that
//! hangs from its own key in the top bar and floats over the page. It draws the window's own
//! background inside itself, grows down out of the bar and fades out (`moves.dialog.enter`,
//! `moves.pop.leave`), and the page under the bar recedes to 35% with it. Esc and a press outside
//! close it; its key opens and closes it on the release, and shows pressed, never lit, while it is
//! open.

use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Global, MouseButton, Pixels, SharedString, Window, anchored, deferred, div, point, px};

use super::backdrop::{RECEDE, veil};
use super::dialog;
use super::keys::Key;
use super::popup::{self, HostSpec, OnAction, PopupControl, PopupPhase, Size, Surface, sheet_surface};
use crate::look::ActiveLook as _;
use crate::look::compose::is_short;

/// Over the page and its notices (5), under a dialog (10) and the pop-ups themselves (100).
const LAYER: usize = 8;
/// From the sheet's edge to its rows, which keep their own room inside.
const PAD: f32 = 8.;
/// Room kept between the sheet's foot and the window's on tall windows, leaving space for bottom
/// controls like the graph zoom bar.
const FOOT: f32 = 84.;
/// Room kept on short windows where vertical space is tight.
const FOOT_SHORT: f32 = 16.;
/// Every sheet under its key, as each was first drawn, for the page that recedes behind whichever
/// is open and the frame's keys that wait while one is.
#[derive(Default)]
struct Sheets(Vec<&'static str>);

impl Global for Sheets {}

fn sheets(cx: &App) -> &[&'static str] {
	cx.try_global::<Sheets>().map_or(&[], |sheets| sheets.0.as_slice())
}

/// Whether a sheet under its key is open.
pub(crate) fn any_open(cx: &App) -> bool {
	sheets(cx).iter().any(|id| popup::is_open(id, cx))
}

/// Whether a sheet under its key is open or playing its leave.
pub(crate) fn any_shown(cx: &App) -> bool {
	sheets(cx).iter().any(|id| popup::is_shown(id, cx))
}

/// Closes every open menu and pop-up card but the sheets under their keys.
pub(crate) fn close_others(window: &mut Window, cx: &mut App) {
	let kept = sheets(cx).to_vec();
	popup::close_all_but(&kept, window, cx);
}

/// The sheet `id`, `width` wide at the usual text size and wider by as much as a larger one grows its
/// words, under `key`. `on_open` runs as it opens, before its first frame.
pub(crate) fn sheet(
	(id, width, on_open): (&'static str, Pixels, Option<OnAction>),
	key: Key,
	body: impl FnOnce(PopupControl, PopupPhase, &mut Window, &mut App) -> AnyElement + 'static,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let known = &mut cx.default_global::<Sheets>().0;
	if !known.contains(&id) {
		known.push(id);
	}
	popup::host(
		HostSpec { id: SharedString::from(id), anchor: Anchor::TopRight, hang: true, on_release: true, on_open, on_key: None, need: None },
		key,
		move |control, phase, window, cx| {
			let tokens = &cx.look().tokens;
			let look = Surface { fill: tokens.card.fill, size: Size::even(px(tokens.widen(f32::from(width))), px(PAD)), most: None, rows: None };
			let body = body(control, phase.clone(), window, cx);
			sheet_surface(&format!("sheet:{id}"), look, phase, body, window, cx)
		},
		window,
		cx,
	)
}

/// The tallest a sheet's body may be: leaves room above bottom bars on tall windows.
pub(crate) fn most_height(window: &Window, cx: &App) -> Pixels {
	let foot = if is_short(window) { FOOT_SHORT } else { FOOT };
	(window.viewport_size().height - dialog::bar_height(cx) - px(foot + 2. * PAD)).max(px(120.))
}

/// The page under the top bar at 35% while a sheet under its key is open, and coming back as it
/// leaves. A press on it only closes the sheet.
pub(crate) fn recede(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let share = sheets(cx).iter().map(|id| popup::recede_share(id, window, cx)).fold(0., f32::max);
	if share <= 0. {
		return None;
	}
	let room = window.viewport_size();
	let shade = div().absolute().top(dialog::bar_height(cx)).left_0().right_0().bottom_0().child(veil(RECEDE * share));
	let shade = match sheets(cx).iter().copied().find(|id| popup::is_open(id, cx)) {
		Some(open) => shade.occlude().on_mouse_down(MouseButton::Left, move |_, window, cx| {
			cx.stop_propagation();
			popup::close(open, window, cx);
		}),
		None => shade,
	};
	let host = div().w(room.width).h(room.height).child(shade);
	Some(deferred(anchored().position(point(px(0.), px(0.))).child(host)).with_priority(LAYER).into_any_element())
}
