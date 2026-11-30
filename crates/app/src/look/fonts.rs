//! The look's faces, bundled in the binary and registered once at start. A face missing here
//! would fall back to the system's without a word, so the test below asks the text system for
//! each family by name.

use std::borrow::Cow;

use gpui_kit::App;

const FILES: [&[u8]; 9] = [
	include_bytes!("../../fonts/literata/Literata-Light.ttf"),
	include_bytes!("../../fonts/literata/Literata-Regular.ttf"),
	include_bytes!("../../fonts/literata/Literata-Medium.ttf"),
	include_bytes!("../../fonts/literata/Literata-SemiBold.ttf"),
	include_bytes!("../../fonts/literata/Literata-Italic.ttf"),
	include_bytes!("../../fonts/literata/Literata-SemiBoldItalic.ttf"),
	include_bytes!("../../fonts/dotgothic16/DotGothic16-Regular.ttf"),
	include_bytes!("../../fonts/monaspace-neon/MonaspaceNeon-Regular.otf"),
	include_bytes!("../../fonts/monaspace-neon/MonaspaceNeon-Medium.otf"),
];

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
		for family in ["Literata", "DotGothic16", "Monaspace Neon"] {
			assert!(names.iter().any(|name| name == family), "{family} is not registered: {names:?}");
		}
	}
}
