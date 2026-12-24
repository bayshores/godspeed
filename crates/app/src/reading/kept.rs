//! What was worked out for a text, kept across frames, so that drawing an unchanged text again
//! parses nothing.

use std::collections::HashMap;

/// The most texts one `Kept` holds.
const MOST: usize = 512;

/// The result for each of the texts asked for last, at most `MOST` of them.
#[derive(Default)]
pub(super) struct Kept<V> {
	tick: u64,
	entries: HashMap<String, (u64, V)>,
}

impl<V: Clone> Kept<V> {
	/// The result for `text`, which `work_out` gives the first time.
	pub(super) fn get_or(&mut self, text: &str, work_out: impl FnOnce(&str) -> V) -> V {
		self.tick = self.tick.wrapping_add(1);
		let tick = self.tick;
		if let Some((last_used, result)) = self.entries.get_mut(text) {
			*last_used = tick;
			return result.clone();
		}
		let result = work_out(text);
		if self.entries.len() >= MOST
			&& let Some(oldest) = self.entries.iter().min_by_key(|(_, (used, _))| *used).map(|(text, _)| text.clone())
		{
			self.entries.remove(&oldest);
		}
		self.entries.insert(text.to_owned(), (tick, result.clone()));
		result
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_text_is_worked_out_once_and_the_one_unused_longest_goes_first() {
		let mut kept = Kept::default();
		let mut times = 0;
		for _ in 0..2 {
			let length = kept.get_or("first", |text| {
				times += 1;
				text.len()
			});
			assert_eq!(length, 5);
		}
		assert_eq!(times, 1);
		for at in 0..MOST {
			kept.get_or(&format!("text {at}"), str::len);
		}
		assert_eq!(kept.entries.len(), MOST);
		assert!(!kept.entries.contains_key("first") && kept.entries.contains_key("text 0"));
	}
}
