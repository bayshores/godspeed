//! Every human approval waiting on a chat's desk: permission questions from a running turn,
//! interactive Plan Cards from `propose_plan`, and permission questions from background jobs.
//! One registry, one RAII ticket for cancellation cleanup, one list query, and one answer path.

use std::sync::{Arc, Weak};

use gs_base::ids;
use gs_core::messages::native_messages::new_user_steer;
use gs_core::session::approval_card::approval_card;
use gs_core::session::tool_activity::TOOL_REFUSED;
use gs_engine::turn::job_session::Approve;
use gs_engine::turn::session_turn::ask_json;
use gs_json::Json;
use gs_runtime::{Ask, Verdict};
use parking_lot::Mutex;
use tokio::sync::oneshot;

use super::active_turns::{accepts_turn_approvals, running_turn};
use super::learner_sent::SentFrom;
use super::turn_work::lesson_work_changed;
use crate::App;
use crate::app::settings_record::teacher_name;
use crate::jobs::{park_steers, steer_live_chat};

const DENY: Verdict = Verdict { allow: false, message: None };

/// The learner's answer to an interactive Plan Card proposed by `propose_plan`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PlanAnswer {
	Approved { selected_ids: Option<Vec<String>> },
	Alternative { message: String },
	Cancelled,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
	Turn,
	Job,
}

enum Reply {
	Permission(oneshot::Sender<Verdict>),
	Plan(oneshot::Sender<PlanAnswer>),
}

struct Waiting {
	id: String,
	chat_id: String,
	owner: Owner,
	card: Json,
	reply: Reply,
}

/// Every pending approval across all chats, oldest first.
#[derive(Default)]
pub(crate) struct Approvals {
	waiting: Mutex<Vec<Waiting>>,
}

/// Removes a pending approval when its waiting future is cancelled or dropped before an answer.
struct ApprovalTicket {
	app: Weak<App>,
	chat_id: String,
	id: String,
}

impl Drop for ApprovalTicket {
	fn drop(&mut self) {
		let Some(app) = self.app.upgrade() else { return };
		if remove_entry(&app, &self.chat_id, &self.id).is_some() {
			lesson_work_changed(&app, &self.chat_id);
		}
	}
}

/// A permission question or plan card as the desk shows it: its id plus every field from
/// `approval_card`, and `job` on one a background job asks, which the reply does not wait for.
fn approval_view(app: &App, id: &str, owner: Owner, ask: &Json) -> Json {
	let card = approval_card(ask, &teacher_name(app));
	let mut out = card.as_obj().cloned().unwrap_or_default();
	out.insert("id", id);
	if owner == Owner::Job {
		out.insert("job", true);
	}
	Json::Obj(out)
}

fn remove_entry(app: &App, chat_id: &str, id: &str) -> Option<Waiting> {
	let mut waiting = app.turns.approvals.waiting.lock();
	let at = waiting.iter().position(|w| w.id == id && w.chat_id == chat_id)?;
	Some(waiting.remove(at))
}

fn register(app: &Arc<App>, chat_id: &str, owner: Owner, id: String, ask: &Json, reply: Reply) -> ApprovalTicket {
	let card = approval_view(app, &id, owner, ask);
	app.turns.approvals.waiting.lock().push(Waiting { id: id.clone(), chat_id: chat_id.to_owned(), owner, card, reply });
	lesson_work_changed(app, chat_id);
	ApprovalTicket { app: Arc::downgrade(app), chat_id: chat_id.to_owned(), id }
}

fn approve_with_owner(app: &Arc<App>, chat_id: String, owner: Owner) -> Approve {
	let weak = Arc::downgrade(app);
	Arc::new(move |ask: Ask| {
		let Some(app) = weak.upgrade() else {
			return Box::pin(async { DENY });
		};
		if owner == Owner::Turn && !accepts_turn_approvals(&app, &chat_id) {
			return Box::pin(async { DENY });
		}
		let id = ids::uuid_hex("approval", 12);
		let (tx, rx) = oneshot::channel();
		let ticket = register(&app, &chat_id, owner, id, &ask_json(&ask), Reply::Permission(tx));
		// Re-check after publishing so a concurrent Stop or finish either took our entry or marked aborted first.
		if owner == Owner::Turn && !accepts_turn_approvals(&app, &chat_id) {
			drop(ticket);
			return Box::pin(async { DENY });
		}
		Box::pin(async move {
			let _ticket = ticket;
			rx.await.unwrap_or(DENY)
		})
	})
}

/// A running turn's `Approve`: permission questions show on `chat_id`'s desk until answered,
/// stopped, or the turn ends.
pub(crate) fn approve_turn(app: &Arc<App>, chat_id: String) -> Approve {
	approve_with_owner(app, chat_id, Owner::Turn)
}

/// A background job's `Approve`: permission questions show on `chat_id`'s desk until answered or
/// the job ends, independent of whether a main turn is running.
pub(crate) fn approve_job(app: &Arc<App>, chat_id: String) -> Approve {
	approve_with_owner(app, chat_id, Owner::Job)
}

/// Shows an interactive Plan Card on `chat_id`'s desk and waits until the learner approves,
/// suggests an alternative, cancels, or stops the turn.
pub(crate) async fn await_plan(app: &Arc<App>, chat_id: &str, args: &Json) -> PlanAnswer {
	if !accepts_turn_approvals(app, chat_id) {
		return PlanAnswer::Cancelled;
	}
	let mut ask = args.as_obj().cloned().unwrap_or_default();
	ask.insert("kind", "plan");
	let id = ids::uuid_hex("plan", 12);
	let (tx, rx) = oneshot::channel();
	let ticket = register(app, chat_id, Owner::Turn, id, &Json::Obj(ask), Reply::Plan(tx));
	// Re-check after publishing so a concurrent Stop either cancelled our entry or marked aborted first.
	if !accepts_turn_approvals(app, chat_id) {
		drop(ticket);
		return PlanAnswer::Cancelled;
	}
	let _ticket = ticket;
	rx.await.unwrap_or(PlanAnswer::Cancelled)
}

/// Every waiting approval card (turn permissions, Plan Cards, and background-job asks) on `chat_id`,
/// oldest first.
pub(crate) fn cards_for(app: &App, chat_id: &str) -> Vec<Json> {
	app.turns.approvals.waiting.lock().iter().filter(|w| w.chat_id == chat_id).map(|w| w.card.clone()).collect()
}

/// True when any permission question or Plan Card waits for the learner on `chat_id`.
pub fn has_pending(app: &App, chat_id: &str) -> bool {
	app.turns.approvals.waiting.lock().iter().any(|w| w.chat_id == chat_id)
}

/// Extracted turn-owned approvals ready to be denied/cancelled once locks are released.
pub(crate) struct CancelledTurnApprovals(Vec<Waiting>);

/// Removes every turn-owned approval (permission questions and Plan Cards) on `chat_id`, leaving
/// independent background-job asks waiting. Call `deliver_cancelled` after releasing outer locks.
pub(crate) fn take_turn(app: &App, chat_id: &str) -> CancelledTurnApprovals {
	let mut waiting = app.turns.approvals.waiting.lock();
	let mut taken = Vec::new();
	let mut i = 0;
	while i < waiting.len() {
		if waiting[i].chat_id == chat_id && waiting[i].owner == Owner::Turn {
			taken.push(waiting.remove(i));
		} else {
			i += 1;
		}
	}
	CancelledTurnApprovals(taken)
}

/// Sends denial/cancellation replies for approvals extracted by `take_turn` and notifies views.
pub(crate) fn deliver_cancelled(app: &App, chat_id: &str, cancelled: CancelledTurnApprovals) {
	if cancelled.0.is_empty() {
		return;
	}
	for item in cancelled.0 {
		match item.reply {
			Reply::Permission(tx) => {
				let _ = tx.send(DENY);
			}
			Reply::Plan(tx) => {
				let _ = tx.send(PlanAnswer::Cancelled);
			}
		}
	}
	lesson_work_changed(app, chat_id);
}

/// Cancels every turn-owned approval (permission questions and Plan Cards) on `chat_id`, leaving
/// independent background-job asks waiting.
pub(crate) fn cancel_turn(app: &App, chat_id: &str) {
	deliver_cancelled(app, chat_id, take_turn(app, chat_id));
}

/// Sends the learner's `note` on a refused permission question as a line of theirs, to an agent
/// whose refusal holds no words. Only the window's card takes a note. A turn that takes no lines
/// saves it as it ends, and the next turn reads it.
fn send_note(app: &App, chat_id: &str, note: &str) {
	let line = new_user_steer(note, &format!("steer_{}", ids::uuid()));
	if !steer_live_chat(app, chat_id, line.clone(), SentFrom::Window) {
		park_steers(app, chat_id, vec![line]);
	}
}

/// The learner's answer to a Plan Card or permission question on `chat_id` (whether from the
/// running turn or one of its background jobs); false when none waits there by `approval_id`.
pub fn answer_approval(app: &App, chat_id: &str, approval_id: &str, allow: bool, message: Option<String>, selected_ids: Option<Vec<String>>) -> bool {
	let Some(waiting) = remove_entry(app, chat_id, approval_id) else { return false };
	match waiting.reply {
		Reply::Permission(tx) => {
			let note = message.as_deref().map(str::trim).filter(|note| !note.is_empty());
			let message = match note {
				Some(note) if !allow && waiting.owner == Owner::Turn => {
					// Sent before the refusal, so the turn cannot end between the two.
					if running_turn(app, chat_id).is_some_and(|handle| !handle.turn().hears_refusals()) {
						send_note(app, chat_id, note);
					}
					// The call's saved output is this message, and its row looks for the first sentence.
					Some(format!("{TOOL_REFUSED} They wrote: {note}"))
				}
				_ => message,
			};
			let _ = tx.send(Verdict { allow, message });
		}
		Reply::Plan(tx) => {
			let answer = if allow {
				PlanAnswer::Approved { selected_ids }
			} else if let Some(msg) = message.map(|m| m.trim().to_owned()).filter(|m| !m.is_empty()) {
				PlanAnswer::Alternative { message: msg }
			} else {
				PlanAnswer::Cancelled
			};
			let _ = tx.send(answer);
		}
	}
	lesson_work_changed(app, chat_id);
	true
}

#[cfg(test)]
mod tests {
	use gs_base::events::EventKind;
	use gs_core::session::turn_cause::TurnCause;
	use gs_json::json;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::turns::active_turns::begin_turn;

	fn bash(command: &str) -> Ask {
		Ask::Tool { name: "Bash".to_owned(), input: json!({ "command": command }) }
	}

	fn plan_args() -> Json {
		json!({
			"title": "Update CSE 21",
			"summary": "Review syllabus and deadlines.",
			"weight": "medium",
			"scope": "2 files",
			"items": [{ "id": "hw7", "label": "Add HW 7" }]
		})
	}

	#[tokio::test]
	async fn turn_plan_and_job_approvals_share_one_registry_and_single_answer_lookup() {
		let root = scratch_dir("approvals-unified");
		let app = test_app(&root);
		app.stores.settings.write_settings(&json!({ "version": 2, "general": { "teacherName": "Zed" } })).unwrap();
		let _turn = begin_turn(&app, "chat_1", TurnCause::Message).unwrap();
		let mut events = app.events.subscribe();

		let turn_wait = approve_turn(&app, "chat_1".to_owned())(bash("ls"));
		let job_wait = approve_job(&app, "chat_1".to_owned())(bash("latexmk notes.tex"));
		let plan_task = gs_base::tasks::spawn("test-plan", {
			let app = app.clone();
			async move { await_plan(&app, "chat_1", &plan_args()).await }
		});
		while cards_for(&app, "chat_1").len() < 3 {
			tokio::task::yield_now().await;
		}

		let cards = cards_for(&app, "chat_1");
		assert_eq!(cards.len(), 3);
		assert!(cards_for(&app, "chat_2").is_empty(), "another lesson shows nothing");
		assert_eq!(cards[0]["text"], json!("Zed wants to run this command."));
		assert_eq!(cards[1]["subject"]["text"], json!("latexmk notes.tex"));
		assert_eq!(cards[2]["kind"], json!("plan"));
		assert_eq!([0, 1, 2].map(|at: usize| cards[at]["job"].clone()), [Json::Null, Json::Bool(true), Json::Null], "only the job's card says so");
		assert!(has_pending(&app, "chat_1"));

		let (turn_id, job_id, plan_id) = (
			cards[0]["id"].str_or_empty().to_owned(),
			cards[1]["id"].str_or_empty().to_owned(),
			cards[2]["id"].str_or_empty().to_owned(),
		);
		assert!(!answer_approval(&app, "chat_2", &turn_id, true, None, None), "scoped to its own chat");
		assert!(answer_approval(&app, "chat_1", &job_id, true, None, None));
		assert!(!answer_approval(&app, "chat_1", &job_id, true, None, None), "answered once");
		assert!(answer_approval(&app, "chat_1", &turn_id, false, Some("Use read instead".to_owned()), None));
		assert!(answer_approval(&app, "chat_1", &plan_id, true, None, Some(vec!["hw7".to_owned()])));

		assert_eq!(job_wait.await, Verdict { allow: true, message: None });
		assert_eq!(turn_wait.await, Verdict { allow: false, message: Some("The learner did not allow this. They wrote: Use read instead".to_owned()) });
		assert_eq!(plan_task.await.unwrap(), PlanAnswer::Approved { selected_ids: Some(vec!["hw7".to_owned()]) });
		assert!(!has_pending(&app, "chat_1"));

		let asking_flags: Vec<bool> = std::iter::from_fn(|| events.try_recv().ok())
			.filter(|e| e.kind == EventKind::LessonWork && e.payload["chatId"] == json!("chat_1"))
			.filter_map(|e| e.payload["asking"].as_bool())
			.collect();
		assert_eq!(asking_flags.last(), Some(&false), "final LessonWork clears asking: {asking_flags:?}");
	}

	#[tokio::test]
	async fn dropping_a_waiting_approval_cleans_up_via_raii_ticket_and_notifies() {
		let root = scratch_dir("approvals-raii");
		let app = test_app(&root);
		let mut events = app.events.subscribe();

		let asked = gs_base::tasks::spawn("test-job-ask", approve_job(&app, "chat_1".to_owned())(bash("curl example.com")));
		while !has_pending(&app, "chat_1") {
			tokio::task::yield_now().await;
		}
		asked.abort();
		let _ = asked.await;
		assert!(!has_pending(&app, "chat_1"));
		assert!(cards_for(&app, "chat_1").is_empty());

		let flags: Vec<bool> = std::iter::from_fn(|| events.try_recv().ok())
			.filter(|e| e.kind == EventKind::LessonWork)
			.filter_map(|e| e.payload["asking"].as_bool())
			.collect();
		assert_eq!(flags, [true, false]);
	}

	#[tokio::test]
	async fn cancel_turn_cancels_turn_permissions_and_plans_but_preserves_background_job_asks() {
		let root = scratch_dir("approvals-cancel-turn");
		let app = test_app(&root);
		let _turn = begin_turn(&app, "chat_1", TurnCause::Message).unwrap();

		let turn_wait = approve_turn(&app, "chat_1".to_owned())(bash("rm -rf tmp"));
		let job_wait = approve_job(&app, "chat_1".to_owned())(bash("pdflatex a.tex"));
		let plan_task = gs_base::tasks::spawn("test-plan", {
			let app = app.clone();
			async move { await_plan(&app, "chat_1", &plan_args()).await }
		});
		while cards_for(&app, "chat_1").len() < 3 {
			tokio::task::yield_now().await;
		}

		cancel_turn(&app, "chat_1");
		assert_eq!(turn_wait.await, DENY);
		assert_eq!(plan_task.await.unwrap(), PlanAnswer::Cancelled);

		let remaining = cards_for(&app, "chat_1");
		assert_eq!(remaining.len(), 1, "background job ask survives turn cancel");
		let job_id = remaining[0]["id"].str_or_empty().to_owned();
		assert!(answer_approval(&app, "chat_1", &job_id, true, None, None));
		assert_eq!(job_wait.await, Verdict { allow: true, message: None });
		assert!(!has_pending(&app, "chat_1"));
	}

	#[tokio::test]
	async fn plan_approval_cancels_when_idle_and_routes_alternatives_and_blank_denials() {
		let root = scratch_dir("approvals-plan-modes");
		let app = test_app(&root);
		assert_eq!(await_plan(&app, "chat_idle", &plan_args()).await, PlanAnswer::Cancelled);
		assert!(!has_pending(&app, "chat_idle"));

		let _turn = begin_turn(&app, "chat_1", TurnCause::Message).unwrap();
		let alt_task = gs_base::tasks::spawn("test-plan-alt", {
			let app = app.clone();
			async move { await_plan(&app, "chat_1", &plan_args()).await }
		});
		while cards_for(&app, "chat_1").is_empty() {
			tokio::task::yield_now().await;
		}
		let id = cards_for(&app, "chat_1")[0]["id"].str_or_empty().to_owned();
		assert!(answer_approval(&app, "chat_1", &id, false, Some("  Only check syllabus  ".to_owned()), None));
		assert_eq!(alt_task.await.unwrap(), PlanAnswer::Alternative { message: "Only check syllabus".to_owned() });

		let cancel_task = gs_base::tasks::spawn("test-plan-cancel", {
			let app = app.clone();
			async move { await_plan(&app, "chat_1", &plan_args()).await }
		});
		while cards_for(&app, "chat_1").is_empty() {
			tokio::task::yield_now().await;
		}
		let id = cards_for(&app, "chat_1")[0]["id"].str_or_empty().to_owned();
		assert!(answer_approval(&app, "chat_1", &id, false, Some("   ".to_owned()), None));
		assert_eq!(cancel_task.await.unwrap(), PlanAnswer::Cancelled);
	}

	#[tokio::test]
	async fn turn_permission_ask_denies_without_registering_when_idle_or_stopped() {
		use gs_engine::turn::session_turn::{SessionTurn, SessionTurnSpec};
		use gs_engine::turn::tool_host::ToolHost;
		use gs_engine::turn::ui_stream::{TurnSpec, run_pi_turn};
		use crate::turns::active_turns::abort_turn;

		let root = scratch_dir("approvals-turn-gated");
		let app = test_app(&root);
		let mut events = app.events.subscribe();

		// Idle chat: immediately denied, nothing registered, no LessonWork flash.
		assert_eq!(approve_turn(&app, "chat_idle".to_owned())(bash("ls")).await, DENY);
		assert!(!has_pending(&app, "chat_idle"));
		assert!(events.try_recv().is_err(), "idle turn ask emits no LessonWork");

		// Stopped turn: immediately denied without flashing LessonWork.
		let guard = begin_turn(&app, "chat_stopped", TurnCause::Message).unwrap();
		let turn = SessionTurn::new(SessionTurnSpec {
			open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
			host: ToolHost::new(Vec::new(), Default::default()),
			check_text: Box::new(|text: &str, _| text.to_owned()),
			model: Json::Null,
			used_tool_call_ids: Vec::new(),
			refuse_asks: None,
			allow_asks: None,
			approve: None,
		});
		let handle = run_pi_turn(TurnSpec {
			turn,
			on_error: Box::new(str::to_owned),
			on_settle_error: Box::new(|e| e.to_string()),
			on_settle_failure: Box::new(|_, _| {}),
			on_finish: Box::new(|_| Ok(())),
			update_flush_ms: 100,
			format_tool: None,
		});
		guard.attach_handle(handle, true);
		assert!(abort_turn(&app, "chat_stopped"));
		while events.try_recv().is_ok() {}

		assert_eq!(approve_turn(&app, "chat_stopped".to_owned())(bash("ls")).await, DENY);
		assert!(!has_pending(&app, "chat_stopped"));
		assert!(events.try_recv().is_err(), "stopped turn ask emits no LessonWork");
		drop(guard);
	}
}
