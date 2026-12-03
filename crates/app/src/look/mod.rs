//! The look, in code: Quiet's tokens and moves, kept in a global that every view reads while it
//! renders, and Quiet's composition of the frame and its pages.

pub(crate) mod compose;
pub(crate) mod controls;
pub(crate) mod derive_theme;
pub(crate) mod fonts;
pub(crate) mod moves;
pub(crate) mod quiet;
mod theme;
pub(crate) mod tokens;

use gpui_kit::{App, Global};

use self::derive_theme::{AppearanceSpec, derive_quiet_tokens};
use self::moves::Moves;
use self::tokens::Tokens;

/// The look's values.
pub(crate) struct Look {
	pub(crate) tokens: Tokens,
	pub(crate) moves: Moves,
}

impl Global for Look {}

/// `cx.look()` in a view, a widget or the look's composition.
pub(crate) trait ActiveLook {
	fn look(&self) -> &Look;
}

impl ActiveLook for App {
	fn look(&self) -> &Look {
		self.global::<Look>()
	}
}

/// Registers the look's faces and puts on its values. Runs once, before a window opens.
pub(crate) fn start(cx: &mut App) -> Result<(), String> {
	fonts::register(cx)?;
	crate::reading::install_cpp_highlights();
	let tokens = quiet::tokens();
	theme::apply(&tokens, false, cx);
	cx.set_global(Look { tokens, moves: quiet::moves() });
	Ok(())
}

/// Whether `start` has run, so a window can be built.
pub(crate) fn started(cx: &App) -> bool {
	cx.has_global::<Look>()
}

/// Re-derives Quiet's tokens and GPUI Kit's theme for `spec` and refreshes active views.
pub(crate) fn apply_appearance(spec: &AppearanceSpec, cx: &mut App) {
	let tokens = derive_quiet_tokens(spec);
	theme::apply(&tokens, spec.is_light(), cx);
	cx.set_global(Look { tokens, moves: quiet::moves() });
}

/// Updates the active second-ink spot color (`tokens.active_spot`) for the current page's space,
/// falling back to `tokens.text.one` outside a space.
pub(crate) fn set_active_spot(space_color: Option<usize>, cx: &mut App) {
	let next = cx.look().tokens.spot(space_color);
	if cx.look().tokens.active_spot != next {
		cx.global_mut::<Look>().tokens.active_spot = next;
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Window, div, px, size};

	use crate::headless::{self, Picture};
	use crate::reading::TeacherText;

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
		let (window, _) = headless::open(&mut cx, size(px(640.), px(200.)), |_, cx| cx.new(|cx| Probe { face, text: cx.new(|cx| TeacherText::new(PARAGRAPH, None, cx)) }));
		for _ in 0..2 {
			cx.run_until_parked();
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		}
		headless::picture(&mut cx, window, &format!("probe-{}", face.to_lowercase().replace(' ', "-")))
	}

	#[test]
	fn the_kit_text_view_reads_in_the_face_of_the_box_around_it() {
		let (serif, mono) = (probe("Literata"), probe("Monaspace Neon"));
		let differ = serif.image.pixels().zip(mono.image.pixels()).filter(|(a, b)| a != b).count();
		assert!(differ > 1000, "the paragraph looks the same in Literata and in Monaspace Neon ({differ} pixels differ)");
	}
}
