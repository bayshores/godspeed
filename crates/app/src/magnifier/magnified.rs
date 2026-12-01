//! The page drawn through the magnifier's camera, as React's `MagnifiedPage` draws it with a CSS
//! `transform`: the page keeps its layout, hitboxes and the positions its listeners see, and only
//! what it draws is scaled and moved. At 100% nothing is clipped or moved.

use gpui_kit::{
	AnyElement, App, Bounds, ContentMask, DispatchPhase, Element, ElementId, Entity, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, LayoutId,
	Pixels, ScrollEvent, Style, Window, px, relative, size,
};

use super::{Camera, Room, keep_in_room, transform};
use crate::frame::Frame;

/// The page as the magnifier shows it. Sits inside the page area that takes pinches, so those keep
/// window coordinates.
pub(crate) struct Magnified {
	page: AnyElement,
	cam: Camera,
	frame: Entity<Frame>,
}

impl Magnified {
	pub(crate) fn new(page: AnyElement, cam: Camera, frame: Entity<Frame>) -> Self {
		Self { page, cam, frame }
	}

	/// The camera kept inside the room the page has this frame, which a resize can shrink.
	fn cam_in(&self, bounds: Bounds<Pixels>) -> Camera {
		keep_in_room(self.cam, Room { w: f32::from(bounds.size.width), h: f32::from(bounds.size.height) })
	}

	/// Prepaints or paints the page through the camera, clipped to its room while magnified.
	fn through_camera(&mut self, bounds: Bounds<Pixels>, window: &mut Window, draw: impl FnOnce(&mut AnyElement, &mut Window)) {
		let cam = self.cam_in(bounds);
		let page = &mut self.page;
		let clip = (cam.zoom > 1.).then_some(ContentMask { bounds });
		window.with_content_mask(clip, |window| window.with_paint_transform(transform(cam, bounds.origin), |window| draw(page, window)));
	}
}

impl Element for Magnified {
	type RequestLayoutState = ();
	/// While magnified, the room's hitbox, so a scroll over the page and not under a pop-up pans.
	type PrepaintState = Option<Hitbox>;

	fn id(&self) -> Option<ElementId> {
		None
	}

	fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
		None
	}

	fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
		let page = self.page.request_layout(window, cx);
		let style = Style { size: size(relative(1.).into(), relative(1.).into()), ..Default::default() };
		(window.request_layout(style, [page], cx), ())
	}

	fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Option<Hitbox> {
		let room = (self.cam_in(bounds).zoom > 1.).then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal));
		self.through_camera(bounds, window, |page, window| {
			page.prepaint(window, cx);
		});
		room
	}

	fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), room: &mut Option<Hitbox>, window: &mut Window, cx: &mut App) {
		if let Some(room) = room.clone() {
			let frame = self.frame.clone();
			// In the capture phase, before the page's own scroll areas: a scroll the magnifier takes
			// does not scroll the page too. At the room's edge the scroll goes on to the page.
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
		self.through_camera(bounds, window, |page, window| page.paint(window, cx));
	}
}
