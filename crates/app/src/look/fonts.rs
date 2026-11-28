//! The looks' faces, bundled in the binary and registered once at start. A face missing here
//! would fall back to the system's without a word, so the test below asks the text system for
//! each family by name.

use std::borrow::Cow;

use gpui_kit::App;

const FILES: [&[u8]; 29] = [
	include_bytes!("../../fonts/mona-sans/MonaSans-Regular.ttf"),
	include_bytes!("../../fonts/mona-sans/MonaSans-Italic.ttf"),
	include_bytes!("../../fonts/mona-sans/MonaSans-Medium.ttf"),
	include_bytes!("../../fonts/mona-sans/MonaSans-MediumItalic.ttf"),
	include_bytes!("../../fonts/mona-sans/MonaSans-SemiBold.ttf"),
	include_bytes!("../../fonts/mona-sans/MonaSansDisplay-Medium.ttf"),
	include_bytes!("../../fonts/mona-sans/MonaSansDisplay-SemiBold.ttf"),
	include_bytes!("../../fonts/monaspace-neon/MonaspaceNeon-Regular.otf"),
	include_bytes!("../../fonts/monaspace-neon/MonaspaceNeon-Medium.otf"),
	include_bytes!("../../fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"),
	include_bytes!("../../fonts/ibm-plex-sans/IBMPlexSans-Italic.ttf"),
	include_bytes!("../../fonts/ibm-plex-sans/IBMPlexSans-SemiBold.ttf"),
	include_bytes!("../../fonts/ibm-plex-sans/IBMPlexSans-SemiBoldItalic.ttf"),
	include_bytes!("../../fonts/lilex/Lilex-Regular.ttf"),
	include_bytes!("../../fonts/lilex/Lilex-Italic.ttf"),
	include_bytes!("../../fonts/lilex/Lilex-Bold.ttf"),
	include_bytes!("../../fonts/literata/Literata-Regular.ttf"),
	include_bytes!("../../fonts/literata/Literata-Italic.ttf"),
	include_bytes!("../../fonts/literata/Literata-Medium.ttf"),
	include_bytes!("../../fonts/literata/Literata-SemiBold.ttf"),
	include_bytes!("../../fonts/literata/Literata-SemiBoldItalic.ttf"),
	include_bytes!("../../fonts/instrument-sans/InstrumentSans-Regular.ttf"),
	include_bytes!("../../fonts/instrument-sans/InstrumentSans-Medium.ttf"),
	include_bytes!("../../fonts/instrument-sans/InstrumentSans-SemiBold.ttf"),
	include_bytes!("../../fonts/source-serif-4/SourceSerif4-Regular.ttf"),
	include_bytes!("../../fonts/source-serif-4/SourceSerif4-It.ttf"),
	include_bytes!("../../fonts/source-serif-4/SourceSerif4-Semibold.ttf"),
	include_bytes!("../../fonts/ibm-plex-mono/IBMPlexMono-Regular.ttf"),
	include_bytes!("../../fonts/ibm-plex-mono/IBMPlexMono-Medium.ttf"),
];

pub(super) fn register(cx: &App) -> Result<(), String> {
	cx.text_system().add_fonts(FILES.iter().map(|file| Cow::Borrowed(*file)).collect()).map_err(|err| format!("the text system refused the looks' faces: {err}"))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use crate::headless;

	#[test]
	fn every_family_the_looks_name_is_bundled() {
		let mut cx = headless::context();
		let names = cx.update(|cx| cx.text_system().all_font_names());
		for family in ["Mona Sans", "Mona Sans Display", "Monaspace Neon", "IBM Plex Sans", "Lilex", "Literata", "Instrument Sans", "Source Serif 4", "IBM Plex Mono"] {
			assert!(names.iter().any(|name| name == family), "{family} is not registered: {names:?}");
		}
	}
}
