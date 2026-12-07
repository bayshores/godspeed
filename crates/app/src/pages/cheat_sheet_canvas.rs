//! The cheat sheet canvas's camera and pointing: the view starts
//! on the newest version and moves to each new one and to a version the chat asks for, stays fitted
//! to it through a resize until the learner moves it, and while pointing a drag on a page draws the
//! box whose part goes with the next message.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{Bounds, Context, Pixels, ScrollEvent, SharedString, Window, px};

use super::cheat_sheet::CheatSheetPage;
use crate::bridge;
use crate::derive::cheat_sheet::{PointedRegion, SheetRegion, page_caption};
use crate::derive::P;
use crate::derive::sheet_canvas::{Artboard, ArtboardGroup, Rect, artboards, bounds, fit_camera, fit_width_camera, page_at, page_region, pinch_camera, stacks_pages, to_world, wheel_camera, zoom_step};
use crate::kit::pan_zoom::room_of;
use crate::magnifier::{Camera, zoom_at};
use crate::records::cheat_sheet::{SheetStudioView, render_sheet_png};

/// Room the toolbar takes at the foot of a wide canvas, kept clear when fitting.
const TOOLS_ROOM: f32 = 58.;
/// Room above the first page where pages stack, under a version's label.
const LABELED_TOP: f32 = 24.;

/// What the view is fitted to until the learner moves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fitted {
	Version(usize),
	All,
}

/// A box being drawn on a page while pointing, between two world points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Drawn {
	pub(crate) board: Artboard,
	pub(crate) a: P,
	pub(crate) b: P,
}

/// The canvas's camera and the pointer's work on it.
pub(crate) struct SheetCamera {
	cam: Camera,
	fitted: Option<Fitted>,
	/// The newest version the view has moved to, so each new one is shown once.
	newest_shown: Option<usize>,
	/// Where a pan began and the camera then.
	pan: Option<(P, Camera)>,
	pub(crate) drawn: Option<Drawn>,
	/// The canvas's bounds in the last frame.
	pub(crate) bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl SheetCamera {
	pub(crate) fn new() -> Self {
		Self { cam: Camera { x: 0., y: 0., zoom: 1. }, fitted: None, newest_shown: None, pan: None, drawn: None, bounds: Rc::default() }
	}
}

/// The canvas as one frame draws it.
pub(crate) struct CanvasPlace {
	pub(crate) cam: Camera,
	pub(crate) stacked: bool,
	pub(crate) groups: Vec<ArtboardGroup>,
	pub(crate) panning: bool,
}

/// The versions' pages on the plane, newest first.
fn groups_of(view: &SheetStudioView, stacked: bool) -> Vec<ArtboardGroup> {
	let versions: Vec<(usize, &[_])> = view.versions.iter().map(|v| (v.n, v.pages.as_slice())).collect();
	artboards(&versions, stacked)
}

impl CheatSheetPage {
	/// The canvas's size, whether its pages stack, and the part fitting leaves free.
	fn canvas_room(&self) -> Option<(bool, Rect)> {
		let room = room_of(&self.canvas.bounds)?;
		let stacked = stacks_pages(room.w);
		let top = if stacked { LABELED_TOP } else { 0. };
		let free = Rect { x: 0., y: top, w: room.w.max(1.), h: (room.h - top - if stacked { 0. } else { TOOLS_ROOM }).max(1.) };
		Some((stacked, free))
	}

	fn camera_for(&self, what: Fitted, stacked: bool, free: Rect) -> Option<Camera> {
		let view = self.view.ready()?;
		let groups = groups_of(view, stacked);
		let frame = match what {
			Fitted::All => bounds(groups.iter().map(|g| g.frame))?,
			Fitted::Version(n) => groups.iter().find(|g| g.n == n)?.frame,
		};
		Some(if stacked { fit_width_camera(frame, free) } else { fit_camera(frame, free) })
	}

	/// Places the camera for this frame from the canvas's size in the last one: on a new newest
	/// version, and fitted while the view is. None before the canvas has been drawn.
	pub(crate) fn place_canvas(&mut self) -> Option<CanvasPlace> {
		let (stacked, free) = self.canvas_room()?;
		let newest = self.view.ready()?.current().map(|v| v.n);
		if newest.is_some() && newest != self.canvas.newest_shown {
			self.canvas.newest_shown = newest;
			self.canvas.fitted = newest.map(Fitted::Version);
		}
		if let Some(cam) = self.canvas.fitted.and_then(|what| self.camera_for(what, stacked, free)) {
			self.canvas.cam = cam;
		}
		let groups = groups_of(self.view.ready()?, stacked);
		Some(CanvasPlace { cam: self.canvas.cam, stacked, groups, panning: self.canvas.pan.is_some() })
	}

	/// The learner's own move: the view is theirs from here.
	fn move_canvas(&mut self, cam: Camera, cx: &mut Context<Self>) {
		self.canvas.fitted = None;
		self.canvas.cam = cam;
		cx.notify();
	}

	/// Shows version `n`, fitted, as "Made version N · Show" asks.
	pub(crate) fn show_version(&mut self, n: usize, cx: &mut Context<Self>) {
		if self.view.ready().is_some_and(|v| v.version(n).is_some()) {
			self.canvas.fitted = Some(Fitted::Version(n));
			cx.notify();
		}
	}

	/// Fits every version, or the newest where pages stack.
	pub(crate) fn fit_canvas(&mut self, cx: &mut Context<Self>) {
		let stacked = self.canvas_room().is_some_and(|(stacked, _)| stacked);
		let newest = self.view.ready().and_then(|v| v.current()).map(|v| v.n);
		self.canvas.fitted = Some(match newest {
			Some(n) if stacked => Fitted::Version(n),
			_ => Fitted::All,
		});
		cx.notify();
	}

	/// Zooms to `zoom` about the middle of the free part.
	fn zoom_canvas_to(&mut self, zoom: f32, cx: &mut Context<Self>) {
		let Some((_, free)) = self.canvas_room() else { return };
		let cam = zoom_at(self.canvas.cam, zoom, (free.x + free.w / 2., free.y + free.h / 2.));
		self.move_canvas(cam, cx);
	}

	pub(crate) fn zoom_by(&mut self, dir: i8, cx: &mut Context<Self>) {
		self.zoom_canvas_to(zoom_step(self.canvas.cam.zoom, dir), cx);
	}

	pub(crate) fn zoom_reset(&mut self, cx: &mut Context<Self>) {
		self.zoom_canvas_to(1., cx);
	}

	pub(crate) fn canvas_panning(&self) -> bool {
		self.canvas.pan.is_some()
	}

	/// The zoom the canvas shows.
	pub(crate) fn canvas_zoom(&self) -> f32 {
		self.canvas.cam.zoom
	}

	/// A press on the canvas: while pointing it starts a box on the page under it, else a pan.
	pub(crate) fn canvas_press(&mut self, at: P, cx: &mut Context<Self>) {
		if self.pointing {
			let world = to_world(self.canvas.cam, at);
			let board = self.view.ready().and_then(|view| page_at(&groups_of(view, self.canvas_room().is_some_and(|(s, _)| s)), world));
			self.point_error = board.is_none().then(|| SharedString::from("Start the box on a page."));
			self.canvas.drawn = board.map(|board| Drawn { board, a: world, b: world });
		} else {
			self.canvas.pan = Some((at, self.canvas.cam));
		}
		cx.notify();
	}

	/// The pointer moved over the window: a box being drawn or a pan follows it.
	pub(crate) fn canvas_drag(&mut self, at: P, held: bool, window: &mut Window, cx: &mut Context<Self>) {
		if !held {
			if self.canvas.drawn.is_some() || self.canvas.pan.is_some() {
				self.canvas_release(window, cx);
			}
			return;
		}
		if let Some(drawn) = &mut self.canvas.drawn {
			drawn.b = to_world(self.canvas.cam, at);
			cx.notify();
		} else if let Some((from, start)) = self.canvas.pan {
			self.move_canvas(Camera { x: start.x + at.0 - from.0, y: start.y + at.1 - from.1, ..start }, cx);
		}
	}

	/// The button came up: a pan ends, and a box drawn on a page is pointed at.
	pub(crate) fn canvas_release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.canvas.pan = None;
		match self.canvas.drawn.take() {
			Some(drawn) => self.point_at(drawn, window, cx),
			None => cx.notify(),
		}
	}

	/// A wheel pans, and with Ctrl or ⌘ zooms toward the pointer.
	pub(crate) fn canvas_wheel(&mut self, event: &ScrollEvent, at: P, cx: &mut Context<Self>) {
		let delta = event.delta.pixel_delta(px(20.));
		let zooms = event.modifiers.control || event.modifiers.platform;
		self.move_canvas(wheel_camera(self.canvas.cam, (f32::from(delta.x), f32::from(delta.y)), zooms, at), cx);
	}

	pub(crate) fn canvas_pinch(&mut self, by: f32, at: P, cx: &mut Context<Self>) {
		self.move_canvas(pinch_camera(self.canvas.cam, by, at), cx);
	}

	/// Draws the part of the page inside `drawn` sharp and keeps it to send with the next message.
	fn point_at(&mut self, drawn: Drawn, window: &mut Window, cx: &mut Context<Self>) {
		let Some(part) = page_region(drawn.a, drawn.b, drawn.board.at) else {
			self.point_error = Some(SharedString::from("Drag a larger box on the page."));
			cx.notify();
			return;
		};
		let (n, page) = (drawn.board.n, drawn.board.page + 1);
		self.point_normalized_region(SheetRegion { n, page, x: part.x, y: part.y, w: part.w, h: part.h }, window, cx);
	}

	/// Crops a normalized region `(0..1)` on `(region.n, region.page)` for both the full canvas
	/// and the inline middle-sheet cheat sheet preview.
	pub(crate) fn point_normalized_region(&mut self, region: SheetRegion, window: &mut Window, cx: &mut Context<Self>) {
		let (n, page) = (region.n, region.page);
		let Some(view) = self.view.ready() else { return };
		let caption = page_caption(page.saturating_sub(1), view.pages_of(n));
		let file_name = SharedString::from(format!("Version {n}, {caption}.png"));
		let Some(app) = self.app.clone() else {
			// The fixture's pages stand in for the part drawn.
			let png = self.pages_png.get(&(n, page)).cloned().unwrap_or_else(|| Arc::from(&[][..]));
			self.pointed = Some(PointedRegion { region, png, file_name });
			self.pointing = false;
			self.writing.update(cx, |box_, cx| box_.focus(window, cx));
			cx.notify();
			return;
		};
		let (sp, dl, expected_dl) = (view.space_id.to_string(), view.deadline_id.to_string(), view.deadline_id.clone());
		let crop = [f64::from(region.x), f64::from(region.y), f64::from((region.x + region.w).min(1.)), f64::from((region.y + region.h).min(1.))];
		let win = window.window_handle();
		self._point = bridge::run(
			cx,
			"cheat-sheet-point-crop",
			async move { render_sheet_png(&app, &sp, &dl, n, page, Some(crop), 1400).await },
			move |sheet, result, cx| {
				if sheet.deadline_id.as_ref() != Some(&expected_dl) {
					return;
				}
				match result {
					Ok(Ok(png)) => {
						sheet.pointed = Some(PointedRegion { region, png, file_name });
						sheet.pointing = false;
						sheet.point_error = None;
						let writing = sheet.writing.clone();
						let _ = win.update(cx, |_, window, cx| writing.update(cx, |box_, cx| box_.focus(window, cx)));
						cx.notify();
					}
					Ok(Err(why)) | Err(why) => {
						eprintln!("[cheat-sheet] could not crop pointed region: {why}");
						sheet.point_error = Some(SharedString::from("Couldn't draw that part. Try again."));
						cx.notify();
					}
				}
			},
		);
		cx.notify();
	}

	/// The camera the canvas is at, for the checks.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn canvas_camera(&self) -> Camera {
		self.canvas.cam
	}
}
