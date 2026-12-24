//! The look's faces, bundled in the binary and registered once at start. A face missing here
//! would fall back to the system's without a word, so the test below asks the text system for
//! each family by name.
//!
//! Geist (Light, Regular, Medium) sets the interface, its large words and its dates and counts;
//! Literata sets what is read; Monaspace Neon sets code. No weight above medium is bundled: bold
//! draws as medium.

use std::borrow::Cow;

use gpui_kit::{App, font};

/// Geist Regular, which sets the interface, and a plugin's page too (`browser::plugin_look`).
pub(crate) const UI_REGULAR: &[u8] = include_bytes!("../../fonts/geist/Geist-Regular.ttf");

/// Monaspace Neon Regular, which sets code.
const MONO_REGULAR: &[u8] = include_bytes!("../../fonts/monaspace-neon/MonaspaceNeon-Regular.otf");

/// Signs Literata lacks (≥, →, ∈), cut from STIX Two Math with no letters or digits, for figures
/// only. usvg swaps a whole label to a fallback face that has all its characters, so a face with
/// only signs keeps the label's letters in Literata.
pub(crate) const FIGURE_SIGNS: &[u8] = include_bytes!("../../fonts/figure-signs/FigureSigns-Regular.ttf");

/// Every bundled face, also loaded into the figure renderer's font list so figures share the page's faces.
pub(crate) const FILES: [&[u8]; 9] = [
	include_bytes!("../../fonts/geist/Geist-Light.ttf"),
	UI_REGULAR,
	include_bytes!("../../fonts/geist/Geist-Medium.ttf"),
	include_bytes!("../../fonts/literata/Literata-Light.ttf"),
	include_bytes!("../../fonts/literata/Literata-Regular.ttf"),
	include_bytes!("../../fonts/literata/Literata-Medium.ttf"),
	include_bytes!("../../fonts/literata/Literata-Italic.ttf"),
	MONO_REGULAR,
	include_bytes!("../../fonts/monaspace-neon/MonaspaceNeon-Medium.otf"),
];

/// Returns the bundled look font files.
pub(crate) fn files() -> Vec<Cow<'static, [u8]>> {
	FILES.iter().map(|file| Cow::Borrowed(*file)).collect()
}

pub(super) fn register(cx: &App) -> Result<(), String> {
	cx.text_system().add_fonts(files()).map_err(|err| format!("the text system refused the look's faces: {err}"))
}

/// Whether this computer has the font `family`. Text in a font it lacks is drawn in some other
/// font, with no word about it.
pub(crate) fn loads(family: &str, cx: &App) -> bool {
	cx.text_system().has_font(&font(family.to_owned()))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use crate::headless;

	#[test]
	fn every_family_the_look_names_is_bundled() {
		let mut cx = headless::context();
		let names = cx.update(|cx| cx.text_system().all_font_names());
		for family in ["Geist", "Literata", "Monaspace Neon"] {
			assert!(names.iter().any(|name| name == family), "{family} is not registered: {names:?}");
		}
	}
}
