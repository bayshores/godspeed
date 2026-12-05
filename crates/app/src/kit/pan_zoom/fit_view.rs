//! The fitted view, shared by the enlarged diagram, the figure and the
//! plan: the picture fitted and centered until the learner moves it, a drag that pans above the
//! fit, a wheel or pinch that zooms about the pointer, and a bar along its foot with "Drag to pan,
//! scroll to zoom" and Zoom out, Fit and Zoom in. Fit, the keys and a wheel glide; a drag follows
//! the pointer at once.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::Interpolate;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, ElementId, Entity, Hsla, KeyDownEvent, Pixels, TestSupportExt as _, Window, div, px};

use super::through::{At, Through, ThroughEvents, room_of};
use super::{PAN_STEP, STEP, at_floor, fit_zoom, fitted, wheel_factor, zoomed};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::moves::Move;
use crate::magnifier::{Camera, Room};
use crate::motion::{self, Travel};

impl Interpolate for Camera {
	fn interpolate(&self, target: &Self, progress: f32) -> Self {
		let mix = |from: f32, to: f32| from + (to - from) * progress;
		Camera { x: mix(self.x, target.x), y: mix(self.y, target.y), zoom: mix(self.zoom, target.zoom) }
	}
}

/// One fitted view's camera, kept while the view is drawn.
pub(crate) struct FitView {
	picture: Room,
	cam: Camera,
	/// The learner moved the view, so a resize keeps it where it is.
	moved: bool,
	/// Where a drag began and the camera then.
	drag: Option<(At, Camera)>,
	bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl FitView {
	/// A view not drawn yet, fitted to its picture once it is.
	pub(crate) fn new() -> Self {
		Self { picture: Room { w: 0., h: 0. }, cam: Camera { x: 0., y: 0., zoom: 1. }, moved: false, drag: None, bounds: Rc::default() }
	}

	/// The view's size and the fit's zoom in it, once the view has been drawn.
	fn floor(&self) -> Option<(Room, f32)> {
		room_of(&self.bounds).map(|view| (view, fit_zoom(self.picture, view)))
	}

	/// The camera to draw: the fit until the learner moves the view, and again once it is back at
	/// the fit. None before the view's size is known.
	pub(crate) fn camera(&mut self) -> Option<Camera> {
		let (view, floor) = self.floor()?;
		if !self.moved || at_floor(self.cam.zoom, floor) {
			self.moved = false;
			self.cam = fitted(self.picture, view, floor);
		}
		Some(self.cam)
	}

	fn press(&mut self, at: At) {
		if self.floor().is_some_and(|(_, floor)| !at_floor(self.cam.zoom, floor)) {
			self.drag = Some((at, self.cam));
		}
	}

	/// Follows a drag; false when there is none.
	fn drag_to(&mut self, at: At, held: bool) -> bool {
		let Some((from, start)) = self.drag.filter(|_| held) else {
			return self.drag.take().is_some();
		};
		self.cam = Camera { x: start.x + at.0 - from.0, y: start.y + at.1 - from.1, ..start };
		self.moved = true;
		true
	}

	fn zoom_by(&mut self, by: f32, at: Option<At>) {
		let Some((view, floor)) = self.floor() else { return };
		let at = at.unwrap_or((view.w / 2., view.h / 2.));
		self.cam = zoomed(self.cam, by, floor, at, self.picture, view);
		self.moved = true;
	}

	fn fit(&mut self) {
		self.moved = false;
	}

	fn pan_by(&mut self, dx: f32, dy: f32) -> bool {
		let Some((_, floor)) = self.floor() else { return false };
		if at_floor(self.cam.zoom, floor) {
			return false;
		}
		self.cam = Camera { x: self.cam.x + dx, y: self.cam.y + dy, ..self.cam };
		self.moved = true;
		true
	}

	pub(crate) fn key_down(&mut self, event: &KeyDownEvent) -> bool {
		let m = event.keystroke.modifiers;
		if m.platform || m.control || m.alt {
			return false;
		}
		match event.keystroke.key.as_str() {
			"+" | "=" => {
				self.zoom_by(STEP, None);
				true
			}
			"-" => {
				self.zoom_by(1. / STEP, None);
				true
			}
			"0" => {
				self.fit();
				true
			}
			"left" => self.pan_by(PAN_STEP, 0.),
			"right" => self.pan_by(-PAN_STEP, 0.),
			"up" => self.pan_by(0., PAN_STEP),
			"down" => self.pan_by(0., -PAN_STEP),
			_ => false,
		}
	}

	/// The camera the view is at or gliding to.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn aim(&self) -> Camera {
		self.cam
	}
}

/// What a fitted view shows: its name for ids, the picture's own size, what Fit says, its total
/// height (viewport plus foot bar), its canvas fill, and whether it sits inside a bar-dark dialog.
pub(crate) struct FitPicture {
	pub(crate) name: &'static str,
	pub(crate) size: Room,
	pub(crate) fit_tip: &'static str,
	pub(crate) height: Pixels,
	pub(crate) fill: Hsla,
	pub(crate) on_popup: bool,
}

/// The id of the fitted view named `name`.
pub(crate) fn view_id(name: &str) -> ElementId {
	reg_fills(&format!("{name}:view"), "a pan and zoom view fills its height")
}

/// `picture`, drawn at `spec.size`, in the fitted view `state` with its bar below the canvas.
pub(crate) fn fit_view(spec: FitPicture, state: &Entity<FitView>, picture: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	fit_view_with_overlay(spec, state, picture, |_, _| None, window, cx)
}

/// Like `fit_view`, with an optional viewport-space overlay built from the frame's live `Camera`
/// so interactive GPUI nodes keep 1:1 hitboxes and crisp text at every zoom level.
pub(crate) fn fit_view_with_overlay(
	spec: FitPicture,
	state: &Entity<FitView>,
	picture: AnyElement,
	overlay: impl FnOnce(Camera, &mut App) -> Option<AnyElement>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	if state.read(cx).picture != spec.size {
		state.update(cx, |view, _| *view = FitView { picture: spec.size, bounds: view.bounds.clone(), ..FitView::new() });
	}
	let (target, dragging, bounds) = state.update(cx, |view, _| (view.camera(), view.drag.is_some(), view.bounds.clone()));
	let still = dragging || target.is_none();
	let glide = if still { Move::NONE } else { cx.look().moves.glide };
	let cam = target.map(|target| motion::to(ElementId::Name(format!("pan-zoom-cam:{}", spec.name).into()), target, glide, Travel::Place, window, cx));
	let at_rest = state.read(cx).floor().is_none_or(|(_, floor)| at_floor(state.read(cx).cam.zoom, floor));
	let overlay_el = cam.and_then(|live| overlay(live, cx));

	let sized = div().absolute().top_0().left_0().w(px(spec.size.w)).h(px(spec.size.h)).child(picture);
	let through = Through::picture(sized, cam.unwrap_or(Camera { x: 0., y: 0., zoom: 1. }), cam.is_some(), bounds, events(state));
	let radius = cx.look().tokens.radius.row;
	let view = div()
		.id(view_id(spec.name))
		.relative()
		.w_full()
		.flex_1()
		.min_h(px(80.))
		.overflow_hidden()
		.rounded(radius)
		.bg(spec.fill);
	let view = if dragging {
		view.cursor_grabbing()
	} else if at_rest {
		view.cursor_default()
	} else {
		view.cursor_grab()
	};
	let canvas_box = view.child(through).children(overlay_el).test_support();
	v_flex().w_full().h(spec.height).flex_none().gap(px(8.)).child(canvas_box).child(zoom_bar(&spec, state, cx)).into_any_element()
}

/// The pointer's part: a drag pans, a wheel or pinch zooms about the pointer.
fn events(state: &Entity<FitView>) -> ThroughEvents {
	let (press, drag, release, wheel, pinch) = (state.clone(), state.clone(), state.clone(), state.clone(), state.clone());
	ThroughEvents {
		press: Box::new(move |at, _, cx| press.update(cx, |view, cx| {
			view.press(at);
			cx.notify();
		})),
		drag: Box::new(move |at, held, _, cx| drag.update(cx, |view, cx| {
			if view.drag_to(at, held) {
				cx.notify();
			}
		})),
		release: Box::new(move |_, _, cx| release.update(cx, |view, cx| {
			if view.drag.take().is_some() {
				cx.notify();
			}
		})),
		wheel: Box::new(move |event, at, _, cx| {
			let dy = f32::from(event.delta.pixel_delta(px(20.)).y);
			wheel.update(cx, |view, cx| {
				view.zoom_by(wheel_factor(dy), Some(at));
				cx.notify();
			});
		}),
		pinch: Box::new(move |by, at, _, cx| pinch.update(cx, |view, cx| {
			view.zoom_by(by, Some(at));
			cx.notify();
		})),
	}
}

/// The bar under the view: the mouse hint on the left, and Zoom out, Fit and Zoom in on the right.
fn zoom_bar(spec: &FitPicture, state: &Entity<FitView>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (kind, ink, hint_ink) = if spec.on_popup {
		(KeyKind::OnPopup, tokens.bar.ink, tokens.bar.muted)
	} else {
		(KeyKind::Plain, tokens.text.one, tokens.text.three)
	};
	let key = |thing: &str, tip: &'static str| Key::new(ctl(spec.name, thing), kind).small().justify_center().tip(tip);
	let (out, fit, into) = (state.clone(), state.clone(), state.clone());
	let zoom_out = key("zoom-out", "Zoom out").w(tokens.size.small_key).px(px(0.)).child(PixelIcon::new(PixelGlyph::Minus).color(ink)).on_click(move |_, _, cx| {
		out.update(cx, |view, cx| {
			view.zoom_by(1. / STEP, None);
			cx.notify();
		});
	});
	let fit_key = key("fit", spec.fit_tip).child(Words::new("Fit", Role::Key, ink).named(spec.name, "fit")).on_click(move |_, _, cx| {
		fit.update(cx, |view, cx| {
			view.fit();
			cx.notify();
		});
	});
	let zoom_in = key("zoom-in", "Zoom in").w(tokens.size.small_key).px(px(0.)).child(PixelIcon::new(PixelGlyph::Plus).color(ink)).on_click(move |_, _, cx| {
		into.update(cx, |view, cx| {
			view.zoom_by(STEP, None);
			cx.notify();
		});
	});
	let keys = h_flex().flex_none().gap(px(6.)).child(zoom_out).child(fit_key).child(zoom_in);
	h_flex()
		.w_full()
		.flex_none()
		.items_center()
		.justify_between()
		.gap(px(8.))
		.child(Words::new("Drag to pan, scroll to zoom", Role::Ui, hint_ink).named(spec.name, "pan-hint").cut())
		.child(keys)
		.into_any_element()
}
