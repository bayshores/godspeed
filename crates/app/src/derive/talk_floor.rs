//! The floor a conversation keeps beside a piece that folds open over it: the lesson's problem
//! strip and the cheat sheet's rules. Both pages keep the same floor on purpose, so a talk never
//! shrinks further on one than on the other.

/// The least height a conversation keeps beside an open piece above it.
pub(crate) const TALK_MIN_H: f32 = 160.0;

/// What the conversation keeps in a short window while a question waits under it: nothing, so the
/// question and its first choice show in full. It comes back once the question is answered.
pub(crate) const TALK_MIN_SHORT_H: f32 = 0.0;

/// How tall an open piece may be: `share` of the height `whole_h`, and never so tall that the
/// conversation, which shares `shared_h` with it, keeps less than `TALK_MIN_H`.
pub(crate) fn piece_cap(whole_h: f32, share: f32, shared_h: f32) -> f32 {
	(whole_h * share).min(shared_h - TALK_MIN_H)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_piece_takes_its_share_until_the_talk_would_keep_less_than_its_floor() {
		assert_eq!(piece_cap(900., 0.5, 800.), 450.);
		assert_eq!(piece_cap(900., 0.5, 500.), 340.);
	}
}
