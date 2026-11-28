//! An installed plugin's page open in a browser window, and the app's talk with it.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{App, AppContext as _, Context, Entity, Subscription, Task};
use gs_json::Json;

use super::page_window::{PageEvent, PageWindow};
use super::plugin_talk::{Handshake, PluginTalk};
use super::scheme::Page;

/// A page that has not finished the handshake by then didn't load, as in the lesson's frame.
const READY_WITHIN: Duration = Duration::from_secs(10);

pub(crate) struct PluginSession {
	/// The plugin's name, for the log.
	name: String,
	page: Entity<PageWindow>,
	talk: PluginTalk,
	_page: Subscription,
	_limit: Task<()>,
}

impl PluginSession {
	/// Opens the installed plugin `view` (`{ id, manifest, values }`, as the services list it) in a
	/// browser window, shown or hidden, with `context` for `get_context`.
	pub(crate) fn open(app: Arc<gs_services::App>, view: &Json, context: Json, show: bool, cx: &mut App) -> Result<Entity<Self>, String> {
		let manifest = &view["manifest"];
		let name = manifest["name"].str_or_empty().to_owned();
		let page = Page::Plugin {
			app,
			id: view["id"].str_or_empty().to_owned(),
			entry: manifest["entry"].str_or_empty().to_owned(),
			title: name.clone(),
		};
		let shown = PageWindow::open(page, show, cx)?;
		let talk = PluginTalk::new(view["values"].clone(), context);
		Ok(cx.new(|cx| {
			let _limit = cx.spawn(async move |this, cx| {
				cx.background_executor().timer(READY_WITHIN).await;
				// Err only when the session is gone.
				let _ = this.update(cx, |this: &mut Self, cx| {
					if this.talk.handshake == Handshake::Waiting {
						this.fail(format!("no handshake within {} s", READY_WITHIN.as_secs()));
						cx.notify();
					}
				});
			});
			Self { name, talk, _page: cx.subscribe(&shown, Self::heard), page: shown, _limit }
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

	fn fail(&mut self, why: String) {
		eprintln!("[plugin] {}: {why}", self.name);
		self.talk.handshake = Handshake::Failed(why);
	}

	fn heard(&mut self, page: Entity<PageWindow>, event: &PageEvent, cx: &mut Context<Self>) {
		match event {
			PageEvent::Left(url) => self.fail(format!("the page went to {url}")),
			PageEvent::Closed => {}
			PageEvent::Message(message) => {
				if let Some(reply) = self.talk.answer(message) {
					page.read(cx).post(&reply);
				}
			}
		}
		cx.notify();
	}
}
