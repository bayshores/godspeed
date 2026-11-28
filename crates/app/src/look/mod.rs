//! What a look is, in code: its tokens and its `Compose`. One look is on at a time, kept in a
//! global that every view reads while it renders, so switching it redraws the window in place.

mod command;
pub(crate) mod compose;
mod fonts;
pub(crate) mod moves;
mod quiet;
mod theme;
pub(crate) mod tokens;
mod tool;

use gpui_kit::{App, Global, Window};

use self::compose::Compose;
use self::moves::Moves;
use self::tokens::Tokens;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LookKind {
	Quiet,
	Tool,
	Command,
}

impl LookKind {
	pub(crate) const ALL: [LookKind; 3] = [LookKind::Quiet, LookKind::Tool, LookKind::Command];

	pub(crate) fn name(self) -> &'static str {
		match self {
			LookKind::Quiet => "Quiet",
			LookKind::Tool => "Tool",
			LookKind::Command => "Command",
		}
	}

	fn compose(self) -> &'static dyn Compose {
		match self {
			LookKind::Quiet => &quiet::Quiet,
			LookKind::Tool => &tool::Tool,
			LookKind::Command => &command::Command,
		}
	}

	fn tokens(self) -> Tokens {
		match self {
			LookKind::Quiet => quiet::tokens(),
			LookKind::Tool => tool::tokens(),
			LookKind::Command => command::tokens(),
		}
	}

	pub(crate) fn moves(self) -> Moves {
		match self {
			LookKind::Quiet => quiet::moves(),
			LookKind::Tool => tool::moves(),
			LookKind::Command => command::moves(),
		}
	}
}

/// The look that is on.
pub(crate) struct Look {
	pub(crate) kind: LookKind,
	pub(crate) tokens: Tokens,
	pub(crate) moves: Moves,
}

impl Global for Look {}

impl Look {
	pub(crate) fn compose(&self) -> &'static dyn Compose {
		self.kind.compose()
	}
}

/// `cx.look()` in a view, a widget or a look's composition.
pub(crate) trait ActiveLook {
	fn look(&self) -> &Look;
}

impl ActiveLook for App {
	fn look(&self) -> &Look {
		self.global::<Look>()
	}
}

/// Registers the looks' faces and puts on the first look. Runs once, before a window opens.
pub(crate) fn start(cx: &mut App) -> Result<(), String> {
	fonts::register(cx)?;
	put_on(LookKind::Quiet, cx);
	Ok(())
}

/// The first look's window buttons, for the window's options. Only the Mac's windows have them.
#[cfg(target_os = "macos")]
pub(crate) fn first_traffic_lights() -> gpui_kit::Point<gpui_kit::Pixels> {
	LookKind::Quiet.compose().traffic_lights()
}

/// Puts on `kind`. Every window redraws in it on its next frame; the pages, their text and the
/// route are not touched.
#[cfg_attr(not(target_os = "macos"), expect(unused_variables, reason = "the window is moved only on the Mac, where it has window buttons"))]
pub(crate) fn switch(kind: LookKind, window: &mut Window, cx: &mut App) {
	put_on(kind, cx);
	#[cfg(target_os = "macos")]
	window.set_traffic_light_position(kind.compose().traffic_lights());
}

fn put_on(kind: LookKind, cx: &mut App) {
	let tokens = kind.tokens();
	theme::apply(&tokens, cx);
	cx.set_global(Look { kind, tokens, moves: kind.moves() });
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Rgba, Styled as _, Window, div, px, size};

	use super::*;
	use crate::frame::Frame;
	use crate::headless::{self, Picture};
	use crate::kit::{ctl, reg};
	use crate::pages::Place;
	use crate::reading::TeacherText;
	use crate::records::feed::Snapshot;

	#[test]
	fn a_switch_keeps_the_place_and_the_page_and_draws_the_next_frame_in_the_new_look() {
		let mut cx = headless::context();
		let (window, frame) = headless::open(&mut cx, size(px(1100.), px(700.)), |window, cx| cx.new(|cx| Frame::fixed(Snapshot::waiting(std::time::Instant::now()), window, cx)));
		cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Lesson, cx)));
		let lesson = cx.update(|cx| frame.read(cx).lesson().entity_id());
		let head = cx
			.update_window(window, |_, window, cx| {
				window.render_frame(cx);
				window.click(ctl("trial", "look:Tool"), cx);
				window.render_frame(cx);
				window.find(reg("head")).bounds()
			})
			.unwrap();
		let (kind, place, after, page) = cx.update(|cx| {
			let frame = frame.read(cx);
			(cx.look().kind, frame.place(), frame.lesson().entity_id(), cx.look().tokens.surface.page)
		});
		assert_eq!((kind, place, after), (LookKind::Tool, Place::Lesson, lesson));
		// The head's right end is bare page.
		let picture = headless::picture(&mut cx, window, "switched-to-tool");
		let scale = picture.image.width() as f32 / 1100.;
		let at = |pixels: gpui_kit::Pixels| (f32::from(pixels) * scale) as u32;
		let drawn = picture.image.get_pixel(at(head.right() - px(8.)), at(head.center().y)).0;
		let wanted = Rgba::from(page);
		let near = |drawn: u8, wanted: f32| (f32::from(drawn) / 255. - wanted).abs() < 0.02;
		assert!(near(drawn[0], wanted.r) && near(drawn[1], wanted.g) && near(drawn[2], wanted.b), "the page is drawn {drawn:?}, not Tool's {wanted:?}");
	}

	/// A paragraph of the teacher's text in a box that sets `face`.
	struct Probe {
		face: &'static str,
		text: Entity<TeacherText>,
	}

	impl Render for Probe {
		fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
			div().size_full().font_family(self.face).child(self.text.clone())
		}
	}

	fn probe(face: &'static str) -> Picture {
		const PARAGRAPH: &str = "A test for a disease is right most of the time, and few people have the disease. Bayes' rule turns what we know into what we want, and the answer is often far smaller than it feels.";
		let mut cx = headless::context();
		let (window, _) = headless::open(&mut cx, size(px(640.), px(200.)), |_, cx| cx.new(|cx| Probe { face, text: cx.new(|cx| TeacherText::new(PARAGRAPH, cx)) }));
		for _ in 0..2 {
			cx.run_until_parked();
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		}
		headless::picture(&mut cx, window, &format!("probe-{}", face.to_lowercase().replace(' ', "-")))
	}

	#[test]
	fn the_kit_text_view_reads_in_the_face_of_the_box_around_it() {
		let (literata, plex) = (probe("Literata"), probe("IBM Plex Sans"));
		let differ = literata.image.pixels().zip(plex.image.pixels()).filter(|(a, b)| a != b).count();
		assert!(differ > 1000, "the paragraph looks the same in Literata and in IBM Plex Sans ({differ} pixels differ)");
	}
}
