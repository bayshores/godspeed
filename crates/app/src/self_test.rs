//! `godspeed-app --self-test`: the app as it starts, with its window opened hidden (no Dock icon
//! and no menu bar on the Mac). The spaces screen reads the spaces through the services, one line
//! on stderr says what came back, and the exit code is 0 when the spaces were listed, else 1.

use std::time::Duration;

use gpui_kit::{App, Entity};

use crate::spaces_screen::{Listing, SpacesScreen};

/// How long the first read may take, from the window's opening.
const LIMIT: Duration = Duration::from_secs(15);

const CHECK: &str = "the hidden window lists the spaces";

/// Ends the run with the screen's first answer, or with a failure after LIMIT.
pub fn watch(screen: &Entity<SpacesScreen>, cx: &mut App) {
	cx.observe(screen, |screen, cx| match screen.read(cx).listing() {
		Listing::Reading => {}
		Listing::Listed(spaces) => finish(Ok(spaces.len())),
		Listing::Failed(why) => finish(Err(why.clone())),
	})
	.detach();
	cx.spawn(async |cx| {
		cx.background_executor().timer(LIMIT).await;
		finish(Err(format!("no answer within {} s", LIMIT.as_secs())));
	})
	.detach();
}

/// Writes the result line and exits: AppKit's quit always exits with 0, so the code is set here.
pub fn finish(outcome: Result<usize, String>) -> ! {
	match &outcome {
		Ok(count) => eprintln!("self-test: pass: {CHECK} ({count} listed)"),
		Err(why) => eprintln!("self-test: FAIL: {CHECK}: {why}"),
	}
	std::process::exit(i32::from(outcome.is_err()))
}
