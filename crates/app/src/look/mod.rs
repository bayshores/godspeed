//! The look, in code: Quiet's tokens and moves, kept in a global that every view reads while it
//! renders, and Quiet's composition of the frame and its pages.

pub(crate) mod compose;
pub(crate) mod controls;
pub(crate) mod derive_theme;
pub(crate) mod fonts;
pub(crate) mod glass;
pub(crate) mod ground;
pub(crate) mod moves;
pub(crate) mod quiet;
mod theme;
pub(crate) mod tint;
pub(crate) mod tokens;

use std::time::Duration;

use gpui_kit::{App, Global, Hsla, Rgba, Window};

use crate::motion::moment::Moment;
use crate::motion::{self, Travel};

use self::derive_theme::{AppearanceSpec, DEFAULT_READING_FONT, derive_quiet_tokens};
use self::ground::{Backdrop, Ground};
use self::moves::{Move, Moves};
use self::tokens::Tokens;

/// The look's values.
pub(crate) struct Look {
	pub(crate) tokens: Tokens,
	pub(crate) moves: Moves,
	/// The background the window draws behind its glass (`kit::backdrop`).
	pub(crate) backdrop: Backdrop,
	/// The background the window is fading out of, while it does.
	pub(crate) leaving: Option<Leaving>,
}

/// A background on its way out: the window draws it fading over the next one, or under it.
#[derive(Clone)]
pub(crate) struct Leaving {
	pub(crate) backdrop: Backdrop,
	pub(crate) ground: Ground,
	since: Moment,
	/// How far the fade to the next background is on this frame, 0 to 1 (`follow_leaving`).
	pub(crate) share: f32,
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
	finish_start(cx);
	Ok(())
}

/// Puts on the look's values when the bundled fonts are already loaded on the text system.
#[cfg(all(test, target_os = "macos"))]
pub(crate) fn start_with_fonts_ready(cx: &mut App) {
	finish_start(cx);
}

fn finish_start(cx: &mut App) {
	crate::reading::install_cpp_highlights();
	let tokens = quiet::tokens();
	theme::apply(&tokens, cx);
	cx.set_global(Look { tokens, moves: quiet::moves(), backdrop: Backdrop::fog_start(), leaving: None });
}

/// Whether `start` has run, so a window can be built.
pub(crate) fn started(cx: &App) -> bool {
	cx.has_global::<Look>()
}

/// Re-derives Quiet's tokens and GPUI Kit's theme for `spec` and refreshes active views.
pub(crate) fn apply_appearance(spec: &AppearanceSpec, cx: &mut App) {
	let mut tokens = derive_quiet_tokens(spec);
	if !fonts::loads(&tokens.fonts.reading, cx) {
		tokens.fonts.reading = DEFAULT_READING_FONT.into();
	}
	// The tint and the second ink belong to the open space, and the background is shown apart
	// (`show_backdrop`), so a change of text size or face keeps them.
	let (tint, spot, ground, frost, backdrop, leaving) = (cx.look().tokens.tint, cx.look().tokens.active_spot, cx.look().tokens.ground, cx.look().tokens.frost, cx.look().backdrop.clone(), cx.look().leaving.clone());
	tokens.ground = ground;
	tokens.frost = frost;
	tokens.follow_tint(tint);
	tokens.active_spot = spot;
	theme::apply(&tokens, cx);
	cx.set_global(Look { tokens, moves: quiet::moves(), backdrop, leaving });
}

/// Draws `backdrop` under a darkness of `darkness` from the next frame, and judges the words
/// and the Kit's pop-ups against it. With `fade`, a change to another kind of background, or to
/// another picture, fades from the one shown; a new value of the same kind (a color or a darkness
/// being dragged) is there at once.
pub(crate) fn show_backdrop(backdrop: Backdrop, darkness: f32, fade: bool, cx: &mut App) {
	let ground = Ground::of(&backdrop, darkness);
	let look = cx.look();
	if look.tokens.ground == ground && look.backdrop.same(&backdrop) {
		return;
	}
	// A second change before a fade is half done keeps fading from the background the window
	// still mostly shows, so neither one jumps to full strength.
	let early = look.leaving.as_ref().is_some_and(|leaving| leaving.share < 0.5);
	let leaving = (fade && !early && !look.backdrop.same_kind(&backdrop)).then(|| Leaving { backdrop: look.backdrop.clone(), ground: look.tokens.ground, since: Moment::now(cx), share: 0. });
	let look = cx.global_mut::<Look>();
	if leaving.is_some() {
		look.leaving = leaving;
	}
	look.tokens.ground = ground;
	look.tokens.frost = frost_shown(look);
	look.tokens.follow_tint(look.tokens.tint);
	look.backdrop = backdrop;
	let tokens = &cx.look().tokens;
	let (words, lit, tint, panel) = (tokens.text, tokens.glass.lit.fill, tokens.tint, tokens.panel());
	theme::follow_tint(words, lit, tint, panel, cx);
	cx.refresh_windows();
}

/// Ends a background's fade once it has run, and says whether one still runs. A key's frost goes
/// with the fade. Call it once per frame, before the page is drawn.
pub(crate) fn follow_leaving(window: &mut Window, cx: &mut App) -> bool {
	let Some(since) = cx.look().leaving.as_ref().map(|leaving| leaving.since) else { return false };
	let share = since.at(cx.look().moves.backdrop, Duration::ZERO, Travel::Tone, window, cx);
	let look = cx.global_mut::<Look>();
	look.leaving = look.leaving.take().filter(|_| share < 1.).map(|leaving| Leaving { share, ..leaving });
	let frost = frost_shown(look);
	if look.tokens.frost != frost {
		look.tokens.frost = frost;
		look.tokens.follow_tint(look.tokens.tint);
	}
	share < 1.
}

/// How much frost a key lays as the window shows its background now: the ground's, or while a
/// background fades out, its own giving way to the next one's as the next one shows.
fn frost_shown(look: &Look) -> f32 {
	let next = look.tokens.ground.frost();
	look.leaving.as_ref().map_or(next, |leaving| leaving.ground.frost() + (next - leaving.ground.frost()) * leaving.share)
}

/// Follows the open page's space color `color`: its second ink at once, and the window's tint,
/// which glides to it in sRGB, straight (a short fade under Reduce Motion), or follows at once while
/// `at_once` (a color strip being dragged). The words and the traces of color on the glass take the
/// tint as it goes. A page with no space is tinted the first space's color. Call it once per
/// frame, before the page is drawn.
pub(crate) fn follow_space(color: Option<Hsla>, at_once: bool, window: &mut Window, cx: &mut App) {
	let spot = color.map_or(cx.look().tokens.text.one, |color| tint::mix(gpui_kit::white(), color, quiet::SPOT_SHARE));
	let target = color.unwrap_or_else(|| tint::space_color(None)).to_rgb();
	let mv = if at_once { Move::NONE } else { cx.look().moves.tint };
	let drawn: Hsla = window.with_element_namespace("window-tint", |window| {
		let [r, g, b] = [("r", target.r), ("g", target.g), ("b", target.b)].map(|(id, value)| motion::to(id, value, mv, Travel::Tone, window, cx));
		Rgba { r, g, b, a: 1. }.into()
	});
	let tokens = &cx.look().tokens;
	if tokens.active_spot != spot {
		cx.global_mut::<Look>().tokens.active_spot = spot;
	}
	if cx.look().tokens.tint != drawn {
		cx.global_mut::<Look>().tokens.follow_tint(drawn);
		let tokens = &cx.look().tokens;
		let (words, lit, panel) = (tokens.text, tokens.glass.lit.fill, tokens.panel());
		theme::follow_tint(words, lit, drawn, panel, cx);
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
	fn a_settings_change_keeps_the_open_spaces_tint_and_the_kits_words_follow_it() {
		let mut cx = headless::context();
		cx.update(|cx| {
			let red = crate::look::tint::space_color(Some(3));
			cx.global_mut::<super::Look>().tokens.follow_tint(red);
			super::apply_appearance(&super::derive_theme::AppearanceSpec { text_size: 1.25, ..Default::default() }, cx);
			let tokens = &super::ActiveLook::look(cx).tokens;
			assert_eq!(tokens.tint, red);
			let words = tokens.text.one;
			assert_eq!(gpui_kit::component::Theme::global(cx).foreground, words);
		});
	}

	#[test]
	fn the_kit_text_view_reads_in_the_face_of_the_box_around_it() {
		let (serif, mono) = (probe("Literata"), probe("Monaspace Neon"));
		let differ = serif.image.pixels().zip(mono.image.pixels()).filter(|(a, b)| a != b).count();
		assert!(differ > 1000, "the paragraph looks the same in Literata and in Monaspace Neon ({differ} pixels differ)");
	}
}
