//! Live-turn stream attachment, streaming `TeacherText` delta application, turn abort, and
//! draft-attachment conversion for `LessonPage`.

use std::sync::Arc;

use gpui_kit::{Context, Entity, SharedString, Task};
use gs_core::messages::attachments::ChatAttachment;
use gs_services::turns::{TurnStreamEvent, abort_turn, attach_turn, running_turn};

use crate::bridge;
use crate::reading::TeacherText;
use crate::writing::attachments::DraftAttachment;

/// Converts draft attachments into the optional wire list expected by `ChatInput`.
pub(super) fn attachments_of(drafts: &[DraftAttachment]) -> Option<Vec<ChatAttachment>> {
	(!drafts.is_empty()).then(|| drafts.iter().map(|d| d.attachment.clone()).collect())
}

/// Aborts the live turn for `chat_id` off the UI thread, logging any failure under `tag`.
pub(super) fn abort_chat_turn<V: 'static>(app: Arc<gs_services::App>, chat_id: &str, label: &'static str, tag: &'static str, cx: &mut Context<V>) {
	let id = chat_id.to_owned();
	bridge::read(cx, label, move || abort_turn(&app, &id), move |_, result, _| {
		if let Err(why) = result {
			eprintln!("[{tag}] abort_turn failed: {why}");
		}
	})
	.detach();
}

/// What `push_passage_delta` did to the active streaming `TeacherText` slot.
pub(super) enum PassageStep {
	/// Text was identical to what was already pushed (no mutation).
	Unchanged,
	/// Appended a delta in place on the existing streaming `TeacherText`.
	Appended,
	/// Prefix diverged; replaced the active streaming `TeacherText` with a fresh entity.
	Replaced(Entity<TeacherText>),
	/// Started a brand-new streaming `TeacherText` entity.
	Created(Entity<TeacherText>),
}

/// Applies `full` onto `stream_passage`, pushing only the suffix delta when the prefix matches,
/// or calling `make_passage` when starting fresh or after prefix divergence.
pub(super) fn push_passage_delta<V: 'static>(
	stream_passage: &mut Option<(Entity<TeacherText>, String)>,
	full: &str,
	make_passage: impl FnOnce(&str, &mut Context<V>) -> Entity<TeacherText>,
	cx: &mut Context<V>,
) -> PassageStep {
	if let Some((passage, prev)) = stream_passage {
		if let Some(delta) = full.strip_prefix(prev.as_str()) {
			if delta.is_empty() {
				return PassageStep::Unchanged;
			}
			passage.update(cx, |text, cx| text.push(delta, cx));
			prev.push_str(delta);
			return PassageStep::Appended;
		}
		let fresh = make_passage(full, cx);
		*stream_passage = Some((fresh.clone(), full.to_owned()));
		return PassageStep::Replaced(fresh);
	}
	// A reply's first words come as a push, so its letters show one after another as the rest do.
	// A passage made in place of another shows its words at once: they were read already.
	let passage = make_passage("", cx);
	passage.update(cx, |text, cx| text.push(full, cx));
	*stream_passage = Some((passage.clone(), full.to_owned()));
	PassageStep::Created(passage)
}

/// Finishes and clears an active streaming `TeacherText` passage.
pub(super) fn finish_passage<V: 'static>(stream_passage: &mut Option<(Entity<TeacherText>, String)>, cx: &mut Context<V>) {
	if let Some((passage, _)) = stream_passage.take() {
		passage.update(cx, TeacherText::finish);
	}
}

/// Callbacks driving `LiveTurnStream::attach` for `LessonPage`.
pub(super) struct LiveTurnHooks<V> {
	pub(super) is_current: fn(&V, &SharedString) -> bool,
	pub(super) on_event: fn(&mut V, TurnStreamEvent, &mut Context<V>) -> bool,
	pub(super) on_missing: fn(&mut V, &SharedString),
	pub(super) on_done: fn(&mut V, &SharedString, &mut Context<V>),
}

/// Attaches to a chat's active `TurnHandle` (or waits briefly via `attach_turn`) and streams
/// typed `TurnStreamEvent`s into `hooks` until the turn finishes or the page navigates away.
pub(super) struct LiveTurnStream;

impl LiveTurnStream {
	pub(super) fn attach<V: 'static>(
		app: Arc<gs_services::App>,
		chat_id: SharedString,
		attach_label: &'static str,
		hooks: LiveTurnHooks<V>,
		cx: &mut Context<V>,
	) -> Task<()> {
		let id = chat_id.to_string();
		cx.spawn(async move |page, cx| {
			let handle = match running_turn(&app, &id) {
				Some(handle) => Some(handle),
				None => gs_base::tasks::spawn(attach_label, async move { attach_turn(&app, &id, None).await }).await.ok().flatten().map(|(_, handle)| handle),
			};
			let Some(handle) = handle else {
				let _ = page.update(cx, |page, _| (hooks.on_missing)(page, &chat_id));
				return;
			};
			let mut rx = handle.subscribe();
			while let Some(event) = rx.recv().await {
				let keep_going = page
					.update(cx, |page, cx| {
						if !(hooks.is_current)(page, &chat_id) {
							return false;
						}
						(hooks.on_event)(page, event, cx)
					})
					.unwrap_or(false);
				if !keep_going {
					break;
				}
			}
			let _ = page.update(cx, |page, cx| (hooks.on_done)(page, &chat_id, cx));
		})
	}
}
