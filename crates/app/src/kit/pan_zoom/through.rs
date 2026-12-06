//! A child drawn through a camera, as React draws it inside a CSS `transform`: the child keeps its
//! own size, layout, hitboxes and the positions its listeners see, and only what it draws is scaled
//! and moved, clipped to the view. The page magnifier draws the page this way, and the pan and zoom
//! views draw their pictures this way.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::{
	AnyElement, App, Bounds, ContentMask, DispatchPhase, Element, ElementId, Entity, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, IntoElement,
	LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent, Pixels, Point, ScrollEvent, Style, Window, px, relative, size,
};

use crate::frame::Frame;
use crate::magnifier::{Camera, Room, keep_in_room, transform};

/// A point of the view, from its top left corner.
pub(crate) type At = (f32, f32);

/// A pointer event at a point of the view.
type OnAt = Box<dyn Fn(At, &mut Window, &mut App)>;
/// A pointer move at a point of the view, the left button held or not.
type OnMove = Box<dyn Fn(At, bool, &mut Window, &mut App)>;
/// A wheel or trackpad scroll at a point of the view.
type OnWheel = Box<dyn Fn(&ScrollEvent, At, &mut Window, &mut App)>;
/// A trackpad pinch by a factor at a point of the view.
type OnPinch = Box<dyn Fn(f32, At, &mut Window, &mut App)>;

/// What a picture view does with the pointer, each told where in the view it happened.
pub(crate) struct ThroughEvents {
	/// The left button went down over the view.
	pub(crate) press: OnAt,
	/// The pointer moved anywhere.
	pub(crate) drag: OnMove,
	/// The left button came up anywhere.
	pub(crate) release: OnAt,
	/// A scroll over the view, which it keeps from the page around it.
	pub(crate) wheel: OnWheel,
	/// A pinch over the view, which it keeps from the page magnifier.
	pub(crate) pinch: OnPinch,
}

/// What the view does besides drawing its child through the camera.
enum Lens {
	/// The page magnifier's view of the page. The camera is kept inside the room, which a resize can
	/// shrink. At 100% nothing is clipped or moved, and the view takes no scrolls.
	Page(Entity<Frame>),
	/// A picture view, always clipped, that hands its pointer events on in its own points. It is
	/// hidden until `shown`, so a picture whose fit needs the view's size never shows unfitted, and it
	/// keeps its bounds for the next frame, so a fit can be worked out from them.
	Picture { shown: bool, bounds: Rc<Cell<Bounds<Pixels>>>, events: Rc<ThroughEvents> },
}

/// A child through a camera, filling its parent.
pub(crate) struct Through {
	child: AnyElement,
	cam: Camera,
	lens: Lens,
}

impl Through {
	/// The page as the magnifier shows it. It sits inside the page area that takes pinches, so those
	/// keep window coordinates.
	pub(crate) fn page(page: AnyElement, cam: Camera, frame: Entity<Frame>) -> Self {
		Self { child: page, cam, lens: Lens::Page(frame) }
	}

	/// `picture` through `cam`, hidden until `shown`.
	pub(crate) fn picture(picture: impl IntoElement, cam: Camera, shown: bool, bounds: Rc<Cell<Bounds<Pixels>>>, events: ThroughEvents) -> Self {
		Self { child: picture.into_any_element(), cam, lens: Lens::Picture { shown, bounds, events: Rc::new(events) } }
	}

	/// The camera at this frame's bounds.
	fn camera(&self, bounds: Bounds<Pixels>) -> Camera {
		match self.lens {
			Lens::Page(_) => keep_in_room(self.cam, Room::of(bounds.size)),
			Lens::Picture { .. } => self.cam,
		}
	}

	/// Whether the view clips its child and takes the pointer through `cam`: the page only while
	/// magnified.
	fn is_view(&self, cam: Camera) -> bool {
		matches!(self.lens, Lens::Picture { .. }) || cam.zoom > 1.
	}

	/// Prepaints or paints the child through the camera.
	fn through_camera(&mut self, bounds: Bounds<Pixels>, window: &mut Window, draw: impl FnOnce(&mut AnyElement, &mut Window)) {
		let cam = self.camera(bounds);
		let clip = self.is_view(cam).then_some(ContentMask { bounds });
		let child = &mut self.child;
		window.with_content_mask(clip, |window| window.with_paint_transform(transform(cam, bounds.origin), |window| draw(child, window)));
	}
}

fn at(position: Point<Pixels>, bounds: Bounds<Pixels>) -> At {
	(f32::from(position.x - bounds.origin.x), f32::from(position.y - bounds.origin.y))
}

/// While magnified, a plain scroll over the room and not under a pop-up pans the page. It is taken
/// in the capture phase, before the page's own scroll areas, so a scroll the magnifier takes does
/// not scroll the page too. At the room's edge the scroll goes on to the page.
fn pan_on_scroll(frame: Entity<Frame>, room: Hitbox, window: &mut Window) {
	window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
		if phase != DispatchPhase::Capture || event.modifiers.control || event.modifiers.platform || !room.should_handle_scroll(window) {
			return;
		}
		let delta = event.delta.pixel_delta(px(20.));
		if frame.update(cx, |frame, cx| frame.pan_page(delta, cx)) {
			cx.stop_propagation();
		}
	});
}

/// Hands the pointer events over the picture view on to `events`, in the view's own points.
fn hand_on(events: &Rc<ThroughEvents>, view: Hitbox, bounds: Bounds<Pixels>, window: &mut Window) {
	let (on, over) = (events.clone(), view.clone());
	window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
		if phase == DispatchPhase::Bubble && event.button == MouseButton::Left && over.is_hovered(window) {
			(on.press)(at(event.position, bounds), window, cx);
		}
	});
	let on = events.clone();
	window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
		if phase == DispatchPhase::Bubble {
			(on.drag)(at(event.position, bounds), event.pressed_button == Some(MouseButton::Left), window, cx);
		}
	});
	let on = events.clone();
	window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
		if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
			(on.release)(at(event.position, bounds), window, cx);
		}
	});
	let (on, over) = (events.clone(), view.clone());
	window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
		if phase == DispatchPhase::Bubble && over.should_handle_scroll(window) {
			(on.wheel)(event, at(event.position, bounds), window, cx);
			cx.stop_propagation();
		}
	});
	let on = events.clone();
	window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
		if phase == DispatchPhase::Bubble && view.is_hovered(window) {
			(on.pinch)((1. + event.delta).max(0.01), at(event.position, bounds), window, cx);
			cx.stop_propagation();
		}
	});
}

impl Element for Through {
	type RequestLayoutState = ();
	/// The view's hitbox, while it takes the pointer.
	type PrepaintState = Option<Hitbox>;

	fn id(&self) -> Option<ElementId> {
		None
	}

	fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
		None
	}

	fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
		let child = self.child.request_layout(window, cx);
		let style = Style { size: size(relative(1.).into(), relative(1.).into()), ..Default::default() };
		(window.request_layout(style, [child], cx), ())
	}

	fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Option<Hitbox> {
		// A picture view that changed size draws again with the fit worked out from its new size.
		if let Lens::Picture { bounds: kept, .. } = &self.lens
			&& kept.replace(bounds).size != bounds.size
		{
			crate::motion::redraw_next_frame(window);
		}
		let hitbox = self.is_view(self.camera(bounds)).then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal));
		self.through_camera(bounds, window, |child, window| {
			child.prepaint(window, cx);
		});
		hitbox
	}

	fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), hitbox: &mut Option<Hitbox>, window: &mut Window, cx: &mut App) {
		if let Some(hitbox) = hitbox.clone() {
			match &self.lens {
				Lens::Page(frame) => pan_on_scroll(frame.clone(), hitbox, window),
				Lens::Picture { events, .. } => hand_on(events, hitbox, bounds, window),
			}
		}
		if !matches!(self.lens, Lens::Picture { shown: false, .. }) {
			self.through_camera(bounds, window, |child, window| child.paint(window, cx));
		}
	}
}

/// The view's size, for the fit: nothing until the view has been drawn once.
pub(crate) fn room_of(bounds: &Cell<Bounds<Pixels>>) -> Option<Room> {
	let size = bounds.get().size;
	(size.width > px(0.) && size.height > px(0.)).then(|| Room::of(size))
}
