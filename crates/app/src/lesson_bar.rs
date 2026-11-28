//! The lesson's bar: a word for each installed plugin that shows in lessons, and a key for the
//! lesson's demo. Each opens its page in a browser window of its own; a second click closes it.

use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::label::Label;
use gpui_kit::component::{Selectable as _, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, Task, Window};
use gs_json::{Json, json};

use crate::browser::{DemoSession, PluginSession};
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
	plugin: Option<(usize, Entity<PluginSession>)>,
	demo: Option<Entity<DemoSession>>,
	/// Why the last window could not be opened.
	failed: Option<String>,
	_reading: Task<()>,
}

impl LessonBar {
	pub(crate) fn new(app: Arc<gs_services::App>, topic: &str, cx: &mut Context<Self>) -> Self {
		let listed = app.clone();
		let _reading = bridge::read(cx, "plugins", move || gs_services::plugins::list_plugins(&listed), |bar, read, cx| {
			bar.plugins = Some(read.and_then(|listed| listed).map(|listed| in_lessons(&listed)));
			cx.notify();
		});
		Self { app, topic: topic.to_owned(), plugins: None, plugin: None, demo: None, failed: None, _reading }
	}

	/// The installed lesson plugins, once read.
	pub(crate) fn plugins(&self) -> Option<&Result<Vec<Json>, String>> {
		self.plugins.as_ref()
	}

	/// Why the last window could not be opened.
	pub(crate) fn failed(&self) -> Option<&str> {
		self.failed.as_deref()
	}

	/// Opens plugin `at` of the list, shown or hidden, closing the one that is open; closes it if
	/// it is the one open.
	pub(crate) fn toggle_plugin(&mut self, at: usize, show: bool, cx: &mut Context<Self>) -> Option<Entity<PluginSession>> {
		let was = self.plugin.take();
		if let Some((_, session)) = &was {
			session.update(cx, |session, cx| session.close(cx));
		}
		let view = self.plugins.as_ref().and_then(|plugins| plugins.as_ref().ok()).and_then(|plugins| plugins.get(at)).cloned();
		if was.is_some_and(|(open, _)| open == at) {
			cx.notify();
			return None;
		}
		let context = json!({ "space": null, "topic": self.topic, "question": null, "lastAnswered": null, "teacherMessage": null });
		let opened = view.ok_or_else(|| "no such plugin".to_owned()).and_then(|view| PluginSession::open(self.app.clone(), &view, context, show, cx));
		let session = self.keep(opened, cx)?;
		self.plugin = Some((at, session.clone()));
		Some(session)
	}

	/// Opens the lesson's demo, shown or hidden; closes it if it is open.
	pub(crate) fn toggle_demo(&mut self, show: bool, cx: &mut Context<Self>) -> Option<Entity<DemoSession>> {
		if let Some(demo) = self.demo.take() {
			demo.update(cx, |demo, cx| demo.close(cx));
			cx.notify();
			return None;
		}
		let session = self.keep(DemoSession::open(DEMO_TITLE, DEMO, show, cx), cx)?;
		self.demo = Some(session.clone());
		Some(session)
	}

	/// Closes the plugin's and the demo's windows, before another sample's bar takes this one's place.
	pub(crate) fn close_windows(&mut self, cx: &mut Context<Self>) {
		if let Some((at, _)) = self.plugin {
			self.toggle_plugin(at, false, cx);
		}
		if self.demo.is_some() {
			self.toggle_demo(false, cx);
		}
	}

	fn keep<T>(&mut self, opened: Result<T, String>, cx: &mut Context<Self>) -> Option<T> {
		self.failed = opened.as_ref().err().cloned();
		cx.notify();
		opened.ok()
	}
}

/// The plugins that are on and show in lessons, as the services list them.
fn in_lessons(listed: &Json) -> Vec<Json> {
	listed.items().iter().filter(|view| view["enabled"].as_bool() == Some(true) && view["manifest"]["lesson"].as_obj().is_some()).cloned().collect()
}

impl Render for LessonBar {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let open = self.plugin.as_ref().map(|(at, _)| *at);
		let words = self.plugins.as_ref().and_then(|plugins| plugins.as_ref().ok()).into_iter().flatten().enumerate().map(|(at, view)| {
			let label = view["manifest"]["lesson"]["label"].str_or_empty().to_owned();
			Button::new(("plugin", at)).label(label).ghost().selected(open == Some(at)).on_click(cx.listener(move |bar, _, _, cx| {
				bar.toggle_plugin(at, true, cx);
			}))
		});
		let demo = Button::new("demo").label(DEMO_TITLE).ghost().selected(self.demo.is_some()).on_click(cx.listener(|bar, _, _, cx| {
			bar.toggle_demo(true, cx);
		}));
		let unread = self.plugins.as_ref().and_then(|plugins| plugins.as_ref().err()).map(|why| format!("The plugins could not be read: {why}"));
		h_flex().gap_1().children(words).child(demo).children(unread.or_else(|| self.failed.clone()).map(Label::new))
	}
}

