//! The lesson's plugins and its demo, from the open sample's services: the installed plugins that
//! show in lessons, whose words the lesson's head draws, and the lesson's demo, which the
//! self-test opens. Each opens its page in a browser window of its own; a second open closes it.

use std::sync::Arc;

use gpui_kit::{Context, Entity, Subscription, Task};
use gs_json::{Json, json};

use crate::browser::{DemoSession, PageEvent, PageWindow, PluginSession};
use crate::bridge;

/// A demo as the teacher's demo builder makes one: one HTML file with its script.
const DEMO: &str = include_str!("demo_fixture.html");
const DEMO_TITLE: &str = "Waves";

pub(crate) struct LessonBar {
	app: Arc<gs_services::App>,
	/// The lesson's title, which a plugin reads as `topic`.
	topic: String,
	/// The installed plugins that show in lessons, once read.
	plugins: Option<Result<Vec<Json>, String>>,
	/// The open plugin, by its place in the list, and what hears its window closed by its own button.
	plugin: Option<(usize, Entity<PluginSession>, Subscription)>,
	demo: Option<(Entity<DemoSession>, Subscription)>,
	/// The last window that could not be opened.
	failed: Option<Failed>,
	_reading: Task<()>,
}

/// A plugin's or the demo's window that could not be opened: its name, and why.
pub(crate) struct Failed {
	pub(crate) name: String,
	pub(crate) why: String,
}

impl LessonBar {
	pub(crate) fn new(app: Arc<gs_services::App>, topic: &str, cx: &mut Context<Self>) -> Self {
		let listed = app.clone();
		let _reading = bridge::read(cx, "plugins", move || gs_services::plugins::list_plugins(&listed), |bar, read, cx| {
			let read = read.and_then(|listed| listed).map(|listed| in_lessons(&listed));
			if let Err(why) = &read {
				eprintln!("[lesson bar] couldn't list the plugins: {why}");
			}
			bar.plugins = Some(read);
			cx.notify();
		});
		Self { app, topic: topic.to_owned(), plugins: None, plugin: None, demo: None, failed: None, _reading }
	}

	/// The installed lesson plugins, once read.
	pub(crate) fn plugins(&self) -> Option<&Result<Vec<Json>, String>> {
		self.plugins.as_ref()
	}

	/// The plugin whose window is open, by its place in the list.
	pub(crate) fn open_plugin(&self) -> Option<usize> {
		self.plugin.as_ref().map(|(at, ..)| *at)
	}

	/// The last window that could not be opened.
	pub(crate) fn failed(&self) -> Option<&Failed> {
		self.failed.as_ref()
	}

	/// Opens plugin `at` of the list, shown or hidden, closing the one that is open; closes it if
	/// it is the one open.
	pub(crate) fn toggle_plugin(&mut self, at: usize, show: bool, cx: &mut Context<Self>) -> Option<Entity<PluginSession>> {
		let was = self.plugin.take();
		if let Some((_, session, _)) = &was {
			let page = session.read(cx).page().clone();
			PageWindow::close(&page, cx);
		}
		let view = self.plugins.as_ref().and_then(|plugins| plugins.as_ref().ok()).and_then(|plugins| plugins.get(at)).cloned();
		if was.is_some_and(|(open, ..)| open == at) {
			cx.notify();
			return None;
		}
		let Some(view) = view else {
			eprintln!("[lesson bar] there is no plugin {at} to open");
			cx.notify();
			return None;
		};
		let context = json!({ "space": null, "topic": self.topic, "question": null, "lastAnswered": null, "teacherMessage": null });
		let opened = PluginSession::open(self.app.clone(), &view, context, show, cx);
		let session = self.keep(view["manifest"]["name"].str_or_empty(), opened, cx)?;
		let page = session.read(cx).page().clone();
		self.plugin = Some((at, session.clone(), Self::when_closed(&page, |bar| bar.plugin = None, cx)));
		Some(session)
	}

	/// Opens the lesson's demo, shown or hidden; closes it if it is open.
	pub(crate) fn toggle_demo(&mut self, show: bool, cx: &mut Context<Self>) -> Option<Entity<DemoSession>> {
		if let Some((demo, _)) = self.demo.take() {
			let page = demo.read(cx).page().clone();
			PageWindow::close(&page, cx);
			cx.notify();
			return None;
		}
		let session = self.keep(DEMO_TITLE, DemoSession::open(DEMO_TITLE, DEMO, show, cx), cx)?;
		let page = session.read(cx).page().clone();
		self.demo = Some((session.clone(), Self::when_closed(&page, |bar| bar.demo = None, cx)));
		Some(session)
	}

	/// Closes the plugin's and the demo's windows, before another sample's bar takes this one's place.
	pub(crate) fn close_windows(&mut self, cx: &mut Context<Self>) {
		if let Some(at) = self.open_plugin() {
			self.toggle_plugin(at, false, cx);
		}
		if self.demo.is_some() {
			self.toggle_demo(false, cx);
		}
	}

	/// Hears the window showing `page` closed by its own close button, and then `forget`s it.
	fn when_closed(page: &Entity<PageWindow>, forget: fn(&mut Self), cx: &mut Context<Self>) -> Subscription {
		cx.subscribe(page, move |bar, _, event, cx| {
			if matches!(event, PageEvent::Closed) {
				forget(bar);
				cx.notify();
			}
		})
	}

	/// The window `name` opened, or why it did not, logged and kept for the head to say.
	fn keep<T>(&mut self, name: &str, opened: Result<T, String>, cx: &mut Context<Self>) -> Option<T> {
		cx.notify();
		match opened {
			Ok(opened) => {
				self.failed = None;
				Some(opened)
			}
			Err(why) => {
				eprintln!("[lesson bar] couldn't open {name}: {why}");
				self.failed = Some(Failed { name: name.to_owned(), why });
				None
			}
		}
	}
}

/// The plugins that are on and show in lessons, as the services list them.
fn in_lessons(listed: &Json) -> Vec<Json> {
	listed.items().iter().filter(|view| view["enabled"].as_bool() == Some(true) && view["manifest"]["lesson"].as_obj().is_some()).cloned().collect()
}
