//! An installed plugin's page open in a browser window, and the app's talk with it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, Subscription, Task};
use gs_json::{Json, json};
use gs_services::plugins::{ask_agent, storage_get, storage_set};
use tokio::sync::oneshot;

use super::page_window::{PageEvent, PageWindow};
use super::plugin_look;
use super::plugin_talk::{Handshake, HostCall, PluginTalk, rpc_ok_empty, tool_err_reply, tool_ok_reply};
use super::scheme::Page;
use crate::bridge;
use crate::look::ActiveLook as _;
use crate::records::files_ops::stop_text;
use crate::records::plugins_runtime::read_space_snapshot;

/// A page that has not finished the handshake by then didn't load, as in the lesson's frame.
pub(crate) const READY_WITHIN: Duration = Duration::from_secs(10);
/// Keepalive cadence for long `ask_agent` calls.
const PROGRESS_EVERY: Duration = Duration::from_secs(20);

/// Lifecycle events emitted by an open `PluginSession`.
pub(crate) enum PluginSessionEvent {
	Ready,
	Failed(String),
	Closed,
}

pub(crate) struct PluginSession {
	app: Arc<gs_services::App>,
	plugin_id: String,
	/// The plugin's name, for the log.
	name: String,
	uses: Vec<String>,
	page: Entity<PageWindow>,
	talk: PluginTalk,
	_page: Subscription,
	_limit: Task<()>,
	next_call: u64,
	/// The calls being answered, each with what an `ask_agent` holds besides.
	host_calls: HashMap<u64, (Task<()>, Option<Asked>)>,
	/// The newest call that saved each storage key. Saves run on separate threads, so an older
	/// one that lands late must not overwrite a newer one.
	saved: Arc<Mutex<HashMap<String, u64>>>,
}

/// What a waiting `ask_agent` holds. Dropped, the page is told of no progress and the agent's work
/// stops.
struct Asked {
	_progress: Option<Task<()>>,
	_waiting: oneshot::Sender<()>,
}

impl EventEmitter<PluginSessionEvent> for PluginSession {}

impl PluginSession {
	/// Opens the installed plugin `view` (`{ id, manifest, values }`, as the services list it) in a
	/// browser window, shown or hidden, with `context` for `get_context`.
	pub(crate) fn open(app: Arc<gs_services::App>, view: &Json, context: Json, show: bool, cx: &mut App) -> Result<Entity<Self>, String> {
		let manifest = &view["manifest"];
		let plugin_id = view["id"].str_or_empty().to_owned();
		let name = manifest["name"].str_or_empty().to_owned();
		let uses: Vec<String> = manifest["uses"].items().iter().filter_map(|u| u.as_str().map(str::to_owned)).collect();
		let page = Page::Plugin {
			app: app.clone(),
			id: plugin_id.clone(),
			entry: manifest["entry"].str_or_empty().to_owned(),
			title: name.clone(),
		};
		let theme = if cx.theme().mode.is_dark() { "dark" } else { "light" };
		let shown = PageWindow::open(page, show, cx)?;
		let talk = PluginTalk::new(view["values"].clone(), context, theme, plugin_look::styles(&cx.look().tokens));
		Ok(cx.new(|cx| {
			let _limit = cx.spawn(async move |this, cx| {
				cx.background_executor().timer(READY_WITHIN).await;
				// Err only when the session is gone.
				let _ = this.update(cx, |this: &mut Self, cx| {
					if this.talk.handshake == Handshake::Waiting {
						this.fail(format!("no handshake within {} s", READY_WITHIN.as_secs()), cx);
					}
				});
			});
			Self { app, plugin_id, name, uses, talk, _page: cx.subscribe(&shown, Self::heard), page: shown, _limit, next_call: 0, host_calls: HashMap::new(), saved: Arc::default() }
		}))
	}

	pub(crate) fn handshake(&self) -> &Handshake {
		&self.talk.handshake
	}

	/// What the page logged, in order.
	pub(crate) fn logged(&self) -> &[Json] {
		&self.talk.logged
	}

	/// The page's window.
	pub(crate) fn page(&self) -> &Entity<PageWindow> {
		&self.page
	}

	/// Refreshes the plugin's `get_context` data and notifies the page once initialized.
	pub(crate) fn set_context(&mut self, context: Json, cx: &mut Context<Self>) {
		if let Some(notice) = self.talk.set_context(context) {
			self.page.read(cx).post(&notice);
		}
	}

	fn fail(&mut self, why: String, cx: &mut Context<Self>) {
		eprintln!("[plugin] {}: {why}", self.name);
		self.host_calls.clear();
		self.talk.handshake = Handshake::Failed(why.clone());
		cx.emit(PluginSessionEvent::Failed(why));
		cx.notify();
	}

	fn heard(&mut self, page: Entity<PageWindow>, event: &PageEvent, cx: &mut Context<Self>) {
		match event {
			PageEvent::Left(url) => self.fail(format!("the page went to {url}"), cx),
			PageEvent::Closed => {
				self.host_calls.clear();
				cx.emit(PluginSessionEvent::Closed);
				cx.notify();
			}
			PageEvent::Message(message) => {
				if matches!(self.talk.handshake, Handshake::Failed(_)) {
					return;
				}
				// A late reply to the last load could answer a new call of the same id, and a page that
				// loads itself again would never stop.
				if self.talk.greets_again(message) {
					self.fail("the page loaded again".to_owned(), cx);
					return;
				}
				let was_ready = self.talk.handshake == Handshake::Ready;
				match self.talk.take_host_call(message, &self.uses) {
					Ok(Some(call)) => self.run_host_call(page, call, cx),
					Err(reply) => page.read(cx).post(&reply),
					Ok(None) => {
						if let Some(reply) = self.talk.answer(message) {
							page.read(cx).post(&reply);
						}
						if !was_ready && self.talk.handshake == Handshake::Ready {
							cx.emit(PluginSessionEvent::Ready);
						}
					}
				}
				cx.notify();
			}
		}
	}

	fn run_host_call(&mut self, page: Entity<PageWindow>, call: HostCall, cx: &mut Context<Self>) {
		let app = self.app.clone();
		let id = self.plugin_id.clone();
		self.next_call = self.next_call.wrapping_add(1);
		let slot = self.next_call;
		let (task, asked) = match call {
			HostCall::OpenLink { id: rpc_id, url } => {
				if !page.read(cx).is_active(cx) {
					page.read(cx).post(&PluginTalk::host_refused(&rpc_id, "godspeed opens a link only after a click in the plugin."));
					return;
				}
				// Through the app's one opener, which takes only http and https links.
				match crate::os::open::open_external_url(&url) {
					Ok(()) => page.read(cx).post(&rpc_ok_empty(&rpc_id)),
					Err(why) => page.read(cx).post(&PluginTalk::host_refused(&rpc_id, &why)),
				}
				return;
			}
			HostCall::StorageGet { id: rpc_id, key } => (
				bridge::read(
					cx,
					"plugin-storage-get",
					move || storage_get(&app, &id, &key).map_err(stop_text),
					move |this, result, cx| {
						this.host_calls.remove(&slot);
						let reply = match result {
							Ok(Ok(value)) => tool_ok_reply(&rpc_id, json!({ "value": value })),
							Ok(Err(why)) | Err(why) => tool_err_reply(&rpc_id, &why),
						};
						page.read(cx).post(&reply);
					},
				),
				None,
			),
			HostCall::StorageSet { id: rpc_id, key, value } => (
				bridge::read(
					cx,
					"plugin-storage-set",
					{
						let saved = self.saved.clone();
						move || {
							// Held through the write, so saves of one session go one at a time.
							let mut saved = saved.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
							if saved.get(&key).is_some_and(|&newest| newest > slot) {
								return Ok(());
							}
							storage_set(&app, &id, &key, &value).map_err(stop_text).inspect(|_| {
								saved.insert(key, slot);
							})
						}
					},
					move |this, result, cx| {
						this.host_calls.remove(&slot);
						let reply = match result {
							Ok(Ok(())) => tool_ok_reply(&rpc_id, json!({})),
							Ok(Err(why)) | Err(why) => tool_err_reply(&rpc_id, &why),
						};
						page.read(cx).post(&reply);
					},
				),
				None,
			),
			HostCall::ReadSpace { id: rpc_id, space_id } => (
				bridge::read(
					cx,
					"plugin-read-space",
					move || read_space_snapshot(&app, &space_id),
					move |this, result, cx| {
						this.host_calls.remove(&slot);
						let reply = match result {
							Ok(Ok(snapshot)) => tool_ok_reply(&rpc_id, snapshot),
							Ok(Err(why)) | Err(why) => tool_err_reply(&rpc_id, &why),
						};
						page.read(cx).post(&reply);
					},
				),
				None,
			),
			HostCall::AskAgent { id: rpc_id, prompt, schema, progress_token } => {
				let _progress = progress_token.map(|token| spawn_progress(page.clone(), token, cx));
				let (_waiting, work) = ask_while_waited(app, id, prompt, schema);
				let run = bridge::run(
					cx,
					"plugin-ask-agent",
					work,
					move |this, result, cx| {
						this.host_calls.remove(&slot);
						let reply = match result {
							Ok(Ok(answer)) => tool_ok_reply(&rpc_id, json!({ "answer": answer })),
							Ok(Err(why)) => tool_err_reply(&rpc_id, &why),
							Err(why) => PluginTalk::host_refused(&rpc_id, &why),
						};
						page.read(cx).post(&reply);
					},
				);
				(run, Some(Asked { _progress, _waiting }))
			}
		};
		self.host_calls.insert(slot, (task, asked));
	}
}

/// The agent's work on a request, which goes on only while the sender is held: a task that `bridge`
/// started runs on when its view drops it.
fn ask_while_waited(app: Arc<gs_services::App>, id: String, prompt: String, schema: Json) -> (oneshot::Sender<()>, impl Future<Output = Result<Json, String>> + Send + 'static) {
	let (waiting, left) = oneshot::channel();
	let work = async move {
		tokio::select! {
			answer = ask_agent(&app, &id, &prompt, &schema) => answer.map_err(stop_text),
			_ = left => Err("The plugin was closed.".to_owned()),
		}
	};
	(waiting, work)
}

fn spawn_progress(page: Entity<PageWindow>, token: Json, cx: &mut Context<PluginSession>) -> Task<()> {
	cx.spawn(async move |_, cx| {
		let mut count: u64 = 0;
		loop {
			cx.background_executor().timer(PROGRESS_EVERY).await;
			count += 1;
			let notice = json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": { "progressToken": token, "progress": count } });
			cx.update(|cx| page.read(cx).post(&notice));
		}
	})
}

#[cfg(test)]
mod tests {
	use gs_base::fsx;
	use gs_runtime::fake::{FakeAgent, FakeStep};
	use gs_services::app::agents::use_runtime;
	use gs_services::jobs::observability::activity_feed;
	use gs_services::plugins::install_from_folder;

	use super::*;
	use crate::records::feed::tests::{RUNTIME, scratch_app};

	#[test]
	fn a_closed_plugins_request_stops_and_the_plugin_may_ask_again() {
		let (_root, app) = scratch_app();
		let folder = app.paths.tmp.join("asker");
		let manifest = json!({ "id": "asker", "name": "Asker", "version": "0.1.0", "description": "Asks.", "author": "me", "entry": "index.html", "lesson": { "label": "Asker" }, "uses": ["agent"] });
		fsx::write_text_atomic(&folder.join("manifest.json"), &gs_json::stringify(&manifest)).unwrap();
		fsx::write_text_atomic(&folder.join("index.html"), "<!doctype html>").unwrap();
		install_from_folder(&app, folder.to_str().unwrap()).unwrap();
		use_runtime(&app, FakeAgent::new(vec![vec![FakeStep::Silence], vec![FakeStep::Silence]]).runtime());
		let asked = |app: &Arc<gs_services::App>| activity_feed(app)["requests"].items().len();
		for _ in 0..2 {
			let (waiting, work) = ask_while_waited(app.clone(), "asker".to_owned(), "hi".to_owned(), json!({ "type": "object" }));
			// The request begins on its first poll, so it runs once the second branch is polled.
			let (answer, during) = RUNTIME.block_on(async {
				tokio::join!(biased; work, async {
					let during = asked(&app);
					drop(waiting);
					during
				})
			});
			assert_eq!(during, 1, "the agent works on the request while the plugin waits");
			assert_eq!(answer, Err("The plugin was closed.".to_owned()), "the request is not refused as a second one");
			assert_eq!(asked(&app), 0, "nothing is left of it once the plugin closed");
		}
	}
}
