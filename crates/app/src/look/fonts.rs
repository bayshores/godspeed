//! The look's faces, bundled in the binary and registered once at start. A face missing here
//! would fall back to the system's without a word, so the test below asks the text system for
//! each family by name.
//!
//! The browser sets Literata's optical size to the text's size; a static file has one. Text is cut
//! at 12, and Light at each display size as a family of its own ("Literata 28"), cut from
//! Literata's variable file with fontTools' instancer. The
//! text has no letter spacing here, so each cut carries in its advances the spacing of the title it
//! serves: -0.02 em at 44 and 64 (page title), -0.015 em at 34 (what is asked), -0.012 em at 28 (a
//! card title). No weight above medium is bundled: the browser draws bold as medium.

use std::borrow::Cow;

use gpui_kit::{App, Pixels};

/// Monaspace Neon Regular, also drawn from its outlines where text is turned sideways.
pub(crate) const MONO_REGULAR: &[u8] = include_bytes!("../../fonts/monaspace-neon/MonaspaceNeon-Regular.otf");

/// Signs Literata lacks (≥, →, ∈), cut from STIX Two Math with no letters or digits, for figures
/// only. usvg swaps a whole label to a fallback face that has all its characters, so a face with
/// only signs keeps the label's letters in Literata.
pub(crate) const FIGURE_SIGNS: &[u8] = include_bytes!("../../fonts/figure-signs/FigureSigns-Regular.ttf");

/// Every bundled face, also loaded into the figure renderer's font list so figures share the page's faces.
pub(crate) const FILES: [&[u8]; 15] = [
	include_bytes!("../../fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"),
	include_bytes!("../../fonts/ibm-plex-sans/IBMPlexSans-Medium.ttf"),
	include_bytes!("../../fonts/ibm-plex-sans/IBMPlexSans-SemiBold.ttf"),
	include_bytes!("../../fonts/ibm-plex-sans/IBMPlexSans-Italic.ttf"),
	include_bytes!("../../fonts/literata/Literata-Light.ttf"),
	include_bytes!("../../fonts/literata/Literata-Regular.ttf"),
	include_bytes!("../../fonts/literata/Literata-Medium.ttf"),
	include_bytes!("../../fonts/literata/Literata-Italic.ttf"),
	include_bytes!("../../fonts/literata/Literata22-Light.ttf"),
	include_bytes!("../../fonts/literata/Literata28-Light.ttf"),
	include_bytes!("../../fonts/literata/Literata34-Light.ttf"),
	include_bytes!("../../fonts/literata/Literata44-Light.ttf"),
	include_bytes!("../../fonts/literata/Literata64-Light.ttf"),
	MONO_REGULAR,
	include_bytes!("../../fonts/monaspace-neon/MonaspaceNeon-Medium.otf"),
];

/// Display sizes with a Light cut of their own, and its family.
const DISPLAY: [(f32, &str); 5] = [(22., "Literata 22"), (28., "Literata 28"), (34., "Literata 34"), (44., "Literata 44"), (64., "Literata 64")];

/// The Light cut nearest `size`, as the browser would set its optical size.
pub(crate) fn display_face(size: Pixels) -> &'static str {
	let size = f32::from(size);
	DISPLAY.iter().min_by(|a, b| (a.0 - size).abs().total_cmp(&(b.0 - size).abs())).map_or("Literata", |(_, family)| family)
}

pub(super) fn register(cx: &App) -> Result<(), String> {
	cx.text_system().add_fonts(FILES.iter().map(|file| Cow::Borrowed(*file)).collect()).map_err(|err| format!("the text system refused the look's faces: {err}"))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use crate::headless;

	#[test]
	fn every_family_the_look_names_is_bundled() {
		let mut cx = headless::context();
		let names = cx.update(|cx| cx.text_system().all_font_names());
		for family in ["IBM Plex Sans", "Literata", "Literata 22", "Literata 28", "Literata 34", "Literata 44", "Literata 64", "Monaspace Neon"] {
			assert!(names.iter().any(|name| name == family), "{family} is not registered: {names:?}");
		}
	}
}
