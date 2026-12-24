//! What the learner sent and the services have not answered yet, for the whole app. A page keeps
//! nothing of a send, since its window may close before the answer comes: on a Mac the app runs on,
//! and what is refused then goes to the window opened next. As the app quits, the words that have
//! not reached their chat become that chat's draft.

use std::cmp::Reverse;
use std::time::Instant;

use gpui_kit::{App, Context, Entity, Global, SharedString};
use gs_services::turns::active_turns::QUIT_WAIT;
use gs_services::turns::learner_sent::OnTheirWay;
use tokio::task::JoinHandle;

use super::lesson::LessonPage;
use crate::frame::window::main_window;
use crate::records::send::{NOT_SENT, NotSent};
use crate::view_state::{QuestionDraft, ViewStateStore};
use crate::writing::attachments::DraftAttachment;

/// What a send took out of its chat's box and off its question, to put back when it is refused.
#[derive(Default)]
pub(super) struct Held {
	pub(super) words: Option<String>,
	pub(super) answer: Option<(SharedString, QuestionDraft)>,
	pub(super) picks: Option<SentPicks>,
	/// Kept in memory only: a quit drops them, as it does the files in a box.
	pub(super) files: Vec<DraftAttachment>,
}

/// The picks on an open problem that a send's words begin with ("I picked B."). They light again when
/// the send is refused with the problem still on screen. Anywhere else the words alone go back.
pub(super) struct SentPicks {
	/// The problem's tool call.
	pub(super) problem: SharedString,
	pub(super) picked: Vec<usize>,
	/// The learner's own part of the words.
	pub(super) typed: String,
}

struct Sent {
	/// Counts up, so a later send has a higher one.
	number: u64,
	chat_id: SharedString,
	held: Held,
	way: OnTheirWay,
	/// Why it was refused, when no window was open to say so.
	refused: Option<String>,
}

#[derive(Default)]
struct Unanswered {
	last: u64,
	sends: Vec<Sent>,
}

impl Global for Unanswered {}

/// Holds what was sent to a chat until its `answer` comes, then hands both to `show` on the page it
/// was sent from. With that page gone, what was refused goes to the window that is open now, or
/// waits for the next one.
pub(super) fn track(
	(chat_id, held, way): (SharedString, Held, OnTheirWay),
	answer: JoinHandle<Result<(), NotSent>>,
	show: impl FnOnce(&mut LessonPage, Result<Result<(), NotSent>, String>, Held, &mut Context<LessonPage>) + 'static,
	cx: &mut Context<LessonPage>,
) {
	let unanswered = cx.default_global::<Unanswered>();
	unanswered.last += 1;
	let number = unanswered.last;
	unanswered.sends.push(Sent { number, chat_id, held, way, refused: None });
	cx.spawn(async move |page, cx| {
		let result = answer.await.map_err(|err| err.to_string());
		cx.update(|cx| {
			let sends = &mut cx.default_global::<Unanswered>().sends;
			// Only the quit takes a send away before its answer, and its words are a draft by then.
			let Some(at) = sends.iter().position(|sent| sent.number == number) else { return };
			let sent = sends.remove(at);
			match page.upgrade() {
				Some(page) => page.update(cx, |page, cx| show(page, result, sent.held, cx)),
				None => answered_without_page(sent, result, cx),
			}
		});
	})
	.detach();
}

fn answered_without_page(sent: Sent, result: Result<Result<(), NotSent>, String>, cx: &mut App) {
	let why = match result {
		Ok(Ok(())) => return,
		// The chat holds what was sent, and shows there that no reply started.
		Ok(Err(not_sent)) if not_sent.saved() => return,
		Ok(Err(not_sent)) => not_sent.sentence,
		Err(err) => {
			eprintln!("[lesson] a send to {} failed: {err}", sent.chat_id);
			NOT_SENT.to_owned()
		}
	};
	match main_window(cx) {
		Some((_, frame)) => {
			let page = frame.read(cx).lesson().clone();
			page.update(cx, |page, cx| page.keep_unsent(&sent.chat_id, sent.held, why, cx));
		}
		None => cx.default_global::<Unanswered>().sends.push(Sent { refused: Some(why), ..sent }),
	}
}

/// Gives the `page` of a new window what was refused while none was open.
pub(crate) fn give_refused(page: &Entity<LessonPage>, cx: &mut App) {
	let sends = &mut cx.default_global::<Unanswered>().sends;
	let (mut refused, waiting): (Vec<Sent>, Vec<Sent>) = std::mem::take(sends).into_iter().partition(|sent| sent.refused.is_some());
	*sends = waiting;
	newest_first(&mut refused);
	for Sent { chat_id, held, refused, .. } in refused {
		page.update(cx, |page, cx| page.keep_unsent(&chat_id, held, refused.unwrap_or_default(), cx));
	}
}

/// How many refused sends wait for a window, for the layout checks.
#[cfg(all(test, target_os = "macos"))]
pub(crate) fn refused_waiting(cx: &mut App) -> usize {
	cx.default_global::<Unanswered>().sends.iter().filter(|sent| sent.refused.is_some()).count()
}

/// Each send's words go ahead of those in the box, so the oldest go back last and end up first.
fn newest_first(sends: &mut [Sent]) {
	sends.sort_by_key(|sent| Reverse(sent.number));
}

/// Saves the words and answers that have not reached their chats as those chats' drafts, as the app
/// quits. A send taken back here is not saved to its chat any more.
pub(crate) fn keep_unsaved(app: &gs_services::App, cx: &mut App) {
	let deadline = Instant::now() + QUIT_WAIT;
	let mut sends = std::mem::take(&mut cx.default_global::<Unanswered>().sends);
	sends.retain(|sent| sent.way.take_back(deadline));
	if sends.is_empty() {
		return;
	}
	newest_first(&mut sends);
	match main_window(cx) {
		// The open window holds the drafts, and would save its own over any written beside it.
		Some((_, frame)) => frame.update(cx, |frame, _| {
			for Sent { chat_id, held, .. } in sends {
				frame.put_back_draft(&chat_id, held.words, held.answer);
			}
		}),
		None => {
			let mut drafts = ViewStateStore::load(ViewStateStore::path_in(&app.paths.data));
			for Sent { chat_id, held, .. } in sends {
				drafts.put_back(&chat_id, held.words, held.answer);
			}
		}
	}
}
