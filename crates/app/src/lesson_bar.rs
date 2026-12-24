//! Single owner of installed plugin lists (a lesson's and a space's) and active browser
//! windows for lesson plugins, space plugins, and interactive HTML demos. Each opens in its
//! own Wry `PageWindow` on demand so the browser costs zero memory until opened.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{App, Context, Entity, EventEmitter, SharedString, Subscription, Task};
use gs_base::events::EventKind;
use gs_json::{Json, json};

use crate::browser::{DemoEvent, DemoSession, Handshake, PageWindow, PluginSession, PluginSessionEvent};
use crate::bridge;
use crate::records::feed::Feed;
use crate::records::plugins_runtime::{PluginSlot, ShownPlugin, build_space_context, plugins_at};

/// A demo as the teacher's demo builder makes one: one HTML file with its script.
const DEMO: &str = include_str!("demo_fixture.html");
const DEMO_TITLE: &str = "Waves";

/// A plugin's or the demo's window that could not be opened: its name, and why.
pub(crate) struct Failed {
	pub(crate) name: String,
	pub(crate) why: String,
}

/// Live status of a space plugin's dedicated browser window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum PluginWindowStatus {
	#[default]
	Closed,
	Opening,
	Open,
	Failed(SharedString),
}

/// Notice emitted by `LessonBar` when a plugin or demo window fails or times out.
pub(crate) struct LessonBarNotice {
	pub(crate) words: SharedString,
	pub(crate) error: bool,
}

struct LessonSession {
	plugin_id: SharedString,
	session: Entity<PluginSession>,
	_sub: Subscription,
}

struct SpaceSession {
	plugin_id: SharedString,
	space_id: SharedString,
	session: Entity<PluginSession>,
	status: PluginWindowStatus,
	_sub: Subscription,
}

struct OpenDemo {
	id: SharedString,
	session: Entity<DemoSession>,
	_sub: Subscription,
}

/// Windowless test-only open/close state so `cargo test` never spawns a native OS window.
#[cfg(test)]
#[derive(Default)]
struct WindowStubs {
	open_plugin: Option<SharedString>,
	open_demo: Option<SharedString>,
	space_open: Option<(SharedString, SharedString, PluginWindowStatus)>,
}

#[cfg(test)]
impl WindowStubs {
	fn new() -> Self {
		Self::default()
	}

	fn open_plugin(&self) -> Option<&SharedString> {
		self.open_plugin.as_ref()
	}

	fn open_demo(&self) -> Option<&SharedString> {
		self.open_demo.as_ref()
	}

	fn space_status(&self, plugin_id: &str, space_id: &str) -> Option<PluginWindowStatus> {
		let (pid, sid, status) = self.space_open.as_ref()?;
		let pid_ok = pid.is_empty() || pid.as_ref() == plugin_id;
		let sid_ok = sid.is_empty() || sid.as_ref() == space_id;
		(pid_ok && sid_ok).then(|| status.clone())
	}

	fn toggle_plugin(&mut self, plugin_id: &str) {
		if self.open_plugin.as_deref() == Some(plugin_id) {
			self.open_plugin = None;
		} else {
			self.open_plugin = Some(SharedString::from(plugin_id.to_owned()));
		}
	}

	fn prune_plugins(&mut self, lesson_views: &[Json], space_plugins: &[ShownPlugin]) {
		if let Some(pid) = &self.open_plugin
			&& !lesson_views.iter().any(|v| v["id"].as_str() == Some(pid.as_ref()))
		{
			self.open_plugin = None;
		}
		if let Some((pid, ..)) = &self.space_open
			&& !pid.is_empty()
			&& !space_plugins.iter().any(|p| p.id == *pid)
		{
			self.space_open = None;
		}
	}

	fn open_space(&mut self, plugin_id: &str, space_id: &str) {
		self.space_open = Some((SharedString::from(plugin_id.to_owned()), SharedString::from(space_id.to_owned()), PluginWindowStatus::Open));
	}

	fn close_space(&mut self) -> bool {
		self.space_open.take().is_some()
	}

	fn set_demo(&mut self, demo_id: &str) {
		self.open_demo = Some(SharedString::from(demo_id.to_owned()));
	}

	fn close_demo(&mut self) -> bool {
		self.open_demo.take().is_some()
	}

	fn close_lesson(&mut self) -> bool {
		self.open_plugin.take().is_some() | self.open_demo.take().is_some()
	}
}

#[cfg(not(test))]
struct WindowStubs;

#[cfg(not(test))]
impl WindowStubs {
	fn new() -> Self {
		Self
	}

	fn open_plugin(&self) -> Option<&SharedString> {
		None
	}

	fn open_demo(&self) -> Option<&SharedString> {
		None
	}

	fn space_status(&self, _: &str, _: &str) -> Option<PluginWindowStatus> {
		None
	}

	fn toggle_plugin(&mut self, _: &str) {}

	fn prune_plugins(&mut self, _: &[Json], _: &[ShownPlugin]) {}

	fn open_space(&mut self, _: &str, _: &str) {}

	fn close_space(&mut self) -> bool {
		false
	}

	fn set_demo(&mut self, _: &str) {}

	fn close_demo(&mut self) -> bool {
		false
	}

	fn close_lesson(&mut self) -> bool {
		false
	}
}

pub(crate) struct LessonBar {
	app: Option<Arc<gs_services::App>>,
	/// True only in live `Mode::Shown`; false in `--self-test`, `--measure`, and tests so hidden
	/// runs never pop a visible native OS window.
	show_windows: bool,
	/// The lesson's live `get_context` payload, kept current as the lesson progresses.
	lesson_context: Json,
	/// The installed plugins that show in lessons, once read.
	plugins: Option<Result<Vec<Json>, String>>,
	/// The installed plugins with a word on a space's pages, once read.
	space_plugins: Vec<ShownPlugin>,
	/// The open lesson plugin, keyed by stable `plugin_id`.
	plugin: Option<LessonSession>,
	/// The open space plugin window, if any.
	space_session: Option<SpaceSession>,
	/// Last failed status remembered per `(plugin_id, space_id)` after its window closes.
	space_errors: HashMap<(SharedString, SharedString), SharedString>,
	/// The open interactive HTML demo window, if any.
	demo: Option<OpenDemo>,
	/// The error a demo's window told of its last load that had one, keyed by demo artifact id.
	demo_errors: HashMap<SharedString, SharedString>,
	/// The last window that could not be opened.
	failed: Option<Failed>,
	stubs: WindowStubs,
	_events: Task<()>,
	_reading: Task<()>,
}

impl EventEmitter<LessonBarNotice> for LessonBar {}

impl LessonBar {
	pub(crate) fn new(app: Arc<gs_services::App>, topic: &str, show_windows: bool, cx: &mut Context<Self>) -> Self {
		let events = bridge::on_event(&app.events, &[EventKind::RecordChanged], cx, |bar, event, cx| {
			if event.payload["chatId"].is_null() {
				bar.reload(cx);
			}
		});
		let mut bar = Self {
			app: Some(app),
			show_windows,
			lesson_context: json!({ "space": null, "topic": topic, "question": null, "lastAnswered": null, "teacherMessage": null }),
			plugins: None,
			space_plugins: Vec::new(),
			plugin: None,
			space_session: None,
			space_errors: HashMap::new(),
			demo: None,
			demo_errors: HashMap::new(),
			failed: None,
			stubs: WindowStubs::new(),
			_events: events,
			_reading: Task::ready(()),
		};
		bar.reload(cx);
		bar
	}

	/// True when interactive navigation may auto-open a visible browser window (`Mode::Shown`).
	pub(crate) fn can_show_windows(&self) -> bool {
		self.show_windows && !cfg!(test)
	}

	/// Reloads installed lesson and space plugins from `gs_services`.
	pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
		let Some(listed) = self.app.clone() else { return };
		self._reading = bridge::read(cx, "plugins", move || gs_services::plugins::list_plugins(&listed), |bar, read, cx| {
			match read.and_then(|listed| listed) {
				Ok(ref raw) => bar.apply_listed(raw, cx),
				Err(why) => {
					eprintln!("[lesson bar] couldn't list the plugins: {why}");
					bar.plugins = Some(Err(why));
					cx.notify();
				}
			}
		});
	}

	/// Applies a fresh `list_plugins` array, closing any open lesson or space plugin window whose
	/// plugin was disabled or uninstalled.
	pub(crate) fn apply_listed(&mut self, raw: &Json, cx: &mut Context<Self>) {
		let space_plugins = plugins_at(raw, PluginSlot::Space);
		let lesson_views = in_lessons(raw);
		if let Some(open) = &self.plugin
			&& !lesson_views.iter().any(|v| v["id"].as_str() == Some(open.plugin_id.as_ref()))
			&& let Some(closed) = self.plugin.take()
		{
			let page = closed.session.read(cx).page().clone();
			PageWindow::close(&page, cx);
		}
		if let Some(open) = &self.space_session
			&& !space_plugins.iter().any(|p| p.id == open.plugin_id)
		{
			self.close_space_plugin(cx);
		}
		self.stubs.prune_plugins(&lesson_views, &space_plugins);
		self.space_plugins = space_plugins;
		self.plugins = Some(Ok(lesson_views));
		cx.notify();
	}

	/// Updates the lesson topic exposed to lesson plugins and notifies any open lesson plugin.
	pub(crate) fn set_topic(&mut self, topic: &str, cx: &mut Context<Self>) {
		if let Some(obj) = self.lesson_context.as_obj_mut() {
			obj.insert("topic", topic);
		}
		let next = self.lesson_context.clone();
		if let Some(open) = &self.plugin {
			open.session.update(cx, |s, cx| s.set_context(next, cx));
		}
	}

	/// Updates the full lesson `get_context` payload and notifies any open lesson plugin window.
	pub(crate) fn set_lesson_context(&mut self, context: Json, cx: &mut Context<Self>) {
		self.lesson_context = context.clone();
		if let Some(open) = &self.plugin {
			open.session.update(cx, |s, cx| s.set_context(context, cx));
		}
	}

	/// Tells the plugins of the open windows the name `feed` now has for their space. A space it does
	/// not list keeps its last name.
	pub(crate) fn read_space_names(&mut self, feed: &Entity<Feed>, cx: &mut Context<Self>) {
		let name_of = |id: &str, cx: &App| feed.read(cx).data().spaces.ready()?.iter().find(|space| *space.id == *id).map(|space| space.name.clone());
		if let Some(open) = &self.space_session
			&& let Some(name) = name_of(&open.space_id, cx)
		{
			let context = build_space_context(&open.space_id, &name);
			open.session.update(cx, |s, cx| s.set_context(context, cx));
		}
		if let Some(name) = self.lesson_context["space"]["id"].as_str().and_then(|id| name_of(id, cx)) {
			let mut context = self.lesson_context.clone();
			if let Some(space) = context.get_mut("space").and_then(Json::as_obj_mut) {
				space.insert("name", &*name);
			}
			self.set_lesson_context(context, cx);
		}
	}

	/// The installed lesson plugins, once read.
	pub(crate) fn plugins(&self) -> Option<&Result<Vec<Json>, String>> {
		self.plugins.as_ref()
	}

	/// Enabled space plugins in install order.
	pub(crate) fn space_plugins(&self) -> &[ShownPlugin] {
		&self.space_plugins
	}

	/// Finds an enabled space plugin by id.
	pub(crate) fn space_plugin(&self, id: &str) -> Option<&ShownPlugin> {
		self.space_plugins.iter().find(|p| p.id.as_ref() == id)
	}

	/// The plugin whose lesson window is open, resolved to its current index in `plugins`.
	pub(crate) fn open_plugin(&self) -> Option<usize> {
		let open_id = self.stubs.open_plugin().or_else(|| self.plugin.as_ref().map(|p| &p.plugin_id))?;
		let listed = self.plugins.as_ref()?.as_ref().ok()?;
		listed.iter().position(|view| view["id"].as_str() == Some(open_id.as_ref()))
	}

	/// The demo artifact id currently open in a demo window, if any.
	pub(crate) fn open_demo_id(&self) -> Option<&SharedString> {
		self.stubs.open_demo().or_else(|| self.demo.as_ref().map(|d| &d.id))
	}

	/// The first error of the last load of `demo_id` that had one, if any.
	pub(crate) fn demo_error(&self, demo_id: &str) -> Option<&SharedString> {
		self.demo_errors.get(demo_id)
	}

	/// Current status of the browser window for space plugin `(plugin_id, space_id)`.
	pub(crate) fn space_plugin_status(&self, plugin_id: &str, space_id: &str) -> PluginWindowStatus {
		if let Some(status) = self.stubs.space_status(plugin_id, space_id) {
			return status;
		}
		if let Some(open) = &self.space_session
			&& open.plugin_id.as_ref() == plugin_id
			&& open.space_id.as_ref() == space_id
		{
			return open.status.clone();
		}
		if let Some(err) = self.space_errors.get(&(SharedString::from(plugin_id.to_owned()), SharedString::from(space_id.to_owned()))) {
			return PluginWindowStatus::Failed(err.clone());
		}
		PluginWindowStatus::Closed
	}

	/// The last window that could not be opened.
	pub(crate) fn failed(&self) -> Option<&Failed> {
		self.failed.as_ref()
	}

	/// Opens lesson plugin `at` of the list, shown or hidden, closing any previously open lesson
	/// plugin; closes it if it is already the one open.
	pub(crate) fn toggle_plugin(&mut self, at: usize, show: bool, cx: &mut Context<Self>) -> Option<Entity<PluginSession>> {
		let view = self.plugins.as_ref().and_then(|plugins| plugins.as_ref().ok()).and_then(|plugins| plugins.get(at)).cloned();
		let target_id: Option<SharedString> = view.as_ref().and_then(|v| v["id"].as_str()).filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
		if cfg!(test) {
			if let Some(pid) = target_id {
				self.stubs.toggle_plugin(&pid);
			}
			cx.notify();
			return None;
		}
		let was = self.close_lesson_plugin(cx);
		let (Some(view), Some(plugin_id)) = (view, target_id) else {
			eprintln!("[lesson bar] there is no plugin {at} to open");
			cx.notify();
			return None;
		};
		if was.is_some_and(|open| open == plugin_id) {
			cx.notify();
			return None;
		}
		let Some(app) = self.app.clone() else {
			cx.notify();
			return None;
		};
		let name = view["manifest"]["name"].str_or_empty().to_owned();
		let opened = PluginSession::open(app, &view, self.lesson_context.clone(), show && self.show_windows, cx);
		let session = self.keep(&name, opened, cx)?;
		let fail_name = name.clone();
		let sub = cx.subscribe(&session, move |bar, _, event, cx| {
			match event {
				PluginSessionEvent::Failed(why) => {
					bar.close_lesson_plugin(cx);
					bar.failed = Some(Failed { name: fail_name.clone(), why: why.clone() });
					cx.emit(LessonBarNotice { words: format!("{fail_name} didn't load: {why}").into(), error: true });
				}
				PluginSessionEvent::Closed => {
					bar.plugin = None;
				}
				PluginSessionEvent::Ready => {}
			}
			cx.notify();
		});
		self.plugin = Some(LessonSession { plugin_id, session: session.clone(), _sub: sub });
		Some(session)
	}

	/// Opens or focuses a space plugin's dedicated browser window.
	pub(crate) fn open_space_plugin(&mut self, plugin_id: &str, space_id: &str, space_name: &str, show: bool, cx: &mut Context<Self>) {
		if cfg!(test) {
			self.stubs.open_space(plugin_id, space_id);
			cx.notify();
			return;
		}
		if let Some(open) = &self.space_session
			&& open.plugin_id.as_ref() == plugin_id
			&& open.space_id.as_ref() == space_id
			&& !matches!(open.status, PluginWindowStatus::Failed(_))
		{
			let page = open.session.read(cx).page().clone();
			PageWindow::focus(&page, cx);
			return;
		}
		self.close_space_plugin(cx);
		let Some(app) = self.app.clone() else {
			cx.notify();
			return;
		};
		let Some(shown) = self.space_plugin(plugin_id).cloned() else {
			return;
		};
		let key = (shown.id.clone(), SharedString::from(space_id.to_owned()));
		self.space_errors.remove(&key);
		let context = build_space_context(space_id, space_name);
		let session = match PluginSession::open(app, &shown.view, context, show && self.show_windows, cx) {
			Ok(session) => session,
			Err(why) => {
				eprintln!("[lesson bar] couldn't open {}: {why}", shown.name);
				self.space_errors.insert(key, why.clone().into());
				cx.emit(LessonBarNotice { words: format!("{} didn't load: {why}", shown.name).into(), error: true });
				cx.notify();
				return;
			}
		};
		let initial = match session.read(cx).handshake() {
			Handshake::Ready => PluginWindowStatus::Open,
			Handshake::Waiting => PluginWindowStatus::Opening,
			Handshake::Failed(why) => PluginWindowStatus::Failed(why.clone().into()),
		};
		let fail_key = key.clone();
		let name = shown.name.clone();
		let sub = cx.subscribe(&session, move |bar, _, event, cx| {
			match event {
				PluginSessionEvent::Ready => {
					if let Some(open) = &mut bar.space_session {
						open.status = PluginWindowStatus::Open;
					}
				}
				PluginSessionEvent::Failed(why) => {
					bar.space_errors.insert(fail_key.clone(), why.clone().into());
					bar.close_space_plugin(cx);
					cx.emit(LessonBarNotice { words: format!("{name} didn't load: {why}").into(), error: true });
				}
				PluginSessionEvent::Closed => {
					bar.space_session = None;
				}
			}
			cx.notify();
		});
		self.space_session = Some(SpaceSession {
			plugin_id: shown.id,
			space_id: SharedString::from(space_id.to_owned()),
			session,
			status: initial,
			_sub: sub,
		});
		cx.notify();
	}

	/// Closes the active Space plugin browser window, if one is open.
	pub(crate) fn close_space_plugin(&mut self, cx: &mut Context<Self>) {
		let mut changed = self.stubs.close_space();
		if let Some(open) = self.space_session.take() {
			let page = open.session.read(cx).page().clone();
			PageWindow::close(&page, cx);
			changed = true;
		}
		if changed {
			cx.notify();
		}
	}

	/// Opens the lesson's fixture demo, shown or hidden; closes it if it is open (used by self-test).
	pub(crate) fn toggle_demo(&mut self, show: bool, cx: &mut Context<Self>) -> Option<Entity<DemoSession>> {
		if let Some(open) = self.demo.take() {
			let page = open.session.read(cx).page().clone();
			PageWindow::close(&page, cx);
			cx.notify();
			return None;
		}
		self.open_lesson_demo("self-test-demo", DEMO_TITLE, DEMO, show, cx)
	}

	/// Opens or focuses a lesson HTML demo artifact in its dedicated Wry `PageWindow`.
	pub(crate) fn open_lesson_demo(&mut self, demo_id: &str, title: &str, html: &str, show: bool, cx: &mut Context<Self>) -> Option<Entity<DemoSession>> {
		if cfg!(test) {
			self.demo_errors.remove(demo_id);
			self.stubs.set_demo(demo_id);
			cx.notify();
			return None;
		}
		if let Some(open) = &self.demo
			&& open.id.as_ref() == demo_id
		{
			let page = open.session.read(cx).page().clone();
			PageWindow::focus(&page, cx);
			return Some(open.session.clone());
		}
		if let Some(prev) = self.demo.take() {
			let page = prev.session.read(cx).page().clone();
			PageWindow::close(&page, cx);
		}
		if self.app.is_none() {
			cx.notify();
			return None;
		}
		let id = SharedString::from(demo_id.to_owned());
		self.demo_errors.remove(&id);
		let session = self.keep(title, DemoSession::open(title, html, show && self.show_windows, cx), cx)?;
		let err_id = id.clone();
		let sub = cx.subscribe(&session, move |bar, _, event, cx| {
			match event {
				DemoEvent::Error(msg) => {
					bar.demo_errors.insert(err_id.clone(), msg.clone().into());
				}
				DemoEvent::Closed => {
					bar.demo = None;
				}
			}
			cx.notify();
		});
		self.demo = Some(OpenDemo { id, session: session.clone(), _sub: sub });
		Some(session)
	}

	/// Closes the active lesson demo browser window, if open.
	pub(crate) fn close_lesson_demo(&mut self, cx: &mut Context<Self>) {
		let mut changed = self.stubs.close_demo();
		if let Some(open) = self.demo.take() {
			let page = open.session.read(cx).page().clone();
			PageWindow::close(&page, cx);
			changed = true;
		}
		if changed {
			cx.notify();
		}
	}

	/// Closes the open lesson plugin's window and says which plugin it was.
	fn close_lesson_plugin(&mut self, cx: &mut Context<Self>) -> Option<SharedString> {
		let open = self.plugin.take()?;
		let page = open.session.read(cx).page().clone();
		PageWindow::close(&page, cx);
		Some(open.plugin_id)
	}

	/// Closes any lesson-scoped plugin or demo browser windows and clears prior lesson failures.
	pub(crate) fn close_lesson_windows(&mut self, cx: &mut Context<Self>) {
		let mut changed = self.stubs.close_lesson() | self.failed.take().is_some() | self.close_lesson_plugin(cx).is_some();
		if let Some(open) = self.demo.take() {
			let page = open.session.read(cx).page().clone();
			PageWindow::close(&page, cx);
			changed = true;
		}
		if changed {
			cx.notify();
		}
	}

	/// Closes every open plugin and demo browser window (called when the main window closes so
	/// secondary `PageWindow`s cannot keep the process alive under `QuitMode::LastWindowClosed`).
	pub(crate) fn close_all_windows(&mut self, cx: &mut Context<Self>) {
		self.close_lesson_windows(cx);
		self.close_space_plugin(cx);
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
				self.failed = Some(Failed { name: name.to_owned(), why: why.clone() });
				cx.emit(LessonBarNotice { words: format!("{name} didn't load: {why}").into(), error: true });
				None
			}
		}
	}
}

#[cfg(all(test, target_os = "macos"))]
impl LessonBar {
	/// Windowless fixture bar for Mac headless layout tests (never spawns a native OS window).
	pub(crate) fn fixed(lesson_views: Vec<Json>, space_plugins: Vec<ShownPlugin>) -> Self {
		Self {
			app: None,
			show_windows: false,
			lesson_context: json!({}),
			plugins: Some(Ok(lesson_views)),
			space_plugins,
			plugin: None,
			space_session: None,
			space_errors: HashMap::new(),
			demo: None,
			demo_errors: HashMap::new(),
			failed: None,
			stubs: WindowStubs::new(),
			_events: Task::ready(()),
			_reading: Task::ready(()),
		}
	}

	/// What an open lesson plugin gets from `get_context`.
	pub(crate) fn lesson_context(&self) -> &Json {
		&self.lesson_context
	}

	pub(crate) fn set_fixture_demo_error(&mut self, demo_id: &str, message: &str, cx: &mut Context<Self>) {
		self.demo_errors.insert(SharedString::from(demo_id.to_owned()), SharedString::from(message.to_owned()));
		cx.notify();
	}

	pub(crate) fn set_fixture_space_status(&mut self, status: Option<PluginWindowStatus>, cx: &mut Context<Self>) {
		self.stubs.space_open = status.map(|st| (SharedString::default(), SharedString::default(), st));
		cx.notify();
	}
}

/// The plugins that are on and show in lessons, as the services list them.
fn in_lessons(listed: &Json) -> Vec<Json> {
	plugins_at(listed, PluginSlot::Lesson).into_iter().map(|plugin| plugin.view).collect()
}
