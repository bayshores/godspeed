//! The trial's scripted teacher: no agent runs, and what it does is a fixed timeline played by the
//! frame. A key that asks the teacher something while the learner stays and watches plays `watch`
//! in Activity.

use std::time::Duration;

use gpui_kit::SharedString;

use crate::pages::activity::ActivityRow;

/// What the teacher seems to do after a stay-and-watch key, and when: what was asked, two steps
/// over two seconds, then its reply.
pub(crate) fn watch(asked: SharedString) -> [(Duration, ActivityRow); 4] {
	let ms = Duration::from_millis;
	[(ms(0), ActivityRow::Asked(asked)), (ms(400), ActivityRow::Step("Read the files in your spaces")), (ms(1400), ActivityRow::Step("Looked for dates in them")), (ms(2400), ActivityRow::Replied)]
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_ask_comes_first_and_the_reply_last_within_three_seconds() {
		let timeline = watch("Find my deadlines".into());
		assert_eq!(timeline[0].1, ActivityRow::Asked("Find my deadlines".into()));
		assert!(timeline.windows(2).all(|pair| pair[0].0 < pair[1].0), "in order");
		assert_eq!(timeline.last().map(|(at, row)| (*at < Duration::from_secs(3), row.clone())), Some((true, ActivityRow::Replied)));
	}
}
