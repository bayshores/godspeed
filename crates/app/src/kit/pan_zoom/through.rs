//! A picture drawn through a camera, as React draws it inside a CSS `transform`: the picture keeps
//! its own size and layout, and only what it draws is scaled and moved, clipped to the view. The
//! view hands its presses, drags, wheels and pinches on in its own points, and keeps its bounds
//! for the next frame, so a fit can be worked out from them.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::{
	AnyElement, App, Bounds, ContentMask, DispatchPhase, Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, IntoElement, LayoutId,
	MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent, Pixels, Point, ScrollEvent, Style, Window, px, relative, size,
};

use crate::magnifier::{Camera, transform};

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

/// What the view does with the pointer, each told where in the view it happened.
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

/// The picture through `cam`, filling its parent. Hidden until `shown`, so a picture whose fit
/// needs the view's size never shows unfitted.
pub(crate) struct Through {
	picture: AnyElement,
	cam: Camera,
	shown: bool,
	bounds: Rc<Cell<Bounds<Pixels>>>,
	events: Rc<ThroughEvents>,
}

impl Through {
	pub(crate) fn new(picture: impl IntoElement, cam: Camera, shown: bool, bounds: Rc<Cell<Bounds<Pixels>>>, events: ThroughEvents) -> Self {
		Self { picture: picture.into_any_element(), cam, shown, bounds, events: Rc::new(events) }
	}

	fn through_camera(&mut self, bounds: Bounds<Pixels>, window: &mut Window, draw: impl FnOnce(&mut AnyElement, &mut Window)) {
		let picture = &mut self.picture;
		window.with_content_mask(Some(ContentMask { bounds }), |window| window.with_paint_transform(transform(self.cam, bounds.origin), |window| draw(picture, window)));
	}
}

fn at(position: Point<Pixels>, bounds: Bounds<Pixels>) -> At {
	(f32::from(position.x - bounds.origin.x), f32::from(position.y - bounds.origin.y))
}

impl Element for Through {
	type RequestLayoutState = ();
	type PrepaintState = Hitbox;

	fn id(&self) -> Option<ElementId> {
		None
	}

	fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
		None
	}

	fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
		let picture = self.picture.request_layout(window, cx);
		let style = Style { size: size(relative(1.).into(), relative(1.).into()), ..Default::default() };
		(window.request_layout(style, [picture], cx), ())
	}

	fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Hitbox {
		// A view that changed size draws again with the fit worked out from its new size.
		if self.bounds.replace(bounds).size != bounds.size {
			window.refresh();
		}
		let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
		self.through_camera(bounds, window, |picture, window| {
			picture.prepaint(window, cx);
		});
		hitbox
	}

	fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), hitbox: &mut Hitbox, window: &mut Window, cx: &mut App) {
		let (events, over) = (self.events.clone(), hitbox.clone());
		window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
			if phase == DispatchPhase::Bubble && event.button == MouseButton::Left && over.is_hovered(window) {
				(events.press)(at(event.position, bounds), window, cx);
			}
		});
		let events = self.events.clone();
		window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
			if phase == DispatchPhase::Bubble {
				(events.drag)(at(event.position, bounds), event.pressed_button == Some(MouseButton::Left), window, cx);
			}
		});
		let events = self.events.clone();
		window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
			if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
				(events.release)(at(event.position, bounds), window, cx);
			}
		});
		let (events, over) = (self.events.clone(), hitbox.clone());
		window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
			if phase == DispatchPhase::Bubble && over.should_handle_scroll(window) {
				(events.wheel)(event, at(event.position, bounds), window, cx);
				cx.stop_propagation();
			}
		});
		let (events, over) = (self.events.clone(), hitbox.clone());
		window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
			if phase == DispatchPhase::Bubble && over.is_hovered(window) {
				(events.pinch)((1. + event.delta).max(0.01), at(event.position, bounds), window, cx);
				cx.stop_propagation();
			}
		});
		if self.shown {
			self.through_camera(bounds, window, |picture, window| picture.paint(window, cx));
		}
	}
}

/// The view's size, for the fit: nothing until the view has been drawn once.
pub(crate) fn room_of(bounds: &Cell<Bounds<Pixels>>) -> Option<crate::magnifier::Room> {
	let size = bounds.get().size;
	(size.width > px(0.) && size.height > px(0.)).then(|| crate::magnifier::Room { w: f32::from(size.width), h: f32::from(size.height) })
}
