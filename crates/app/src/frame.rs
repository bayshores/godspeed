//! The window's root: the look's frame around the page of the place you are at, and the trial bar
//! along the window's foot. The frame holds the route, the open sample's feed, the lesson page and
//! the time the pages count from.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::apply_system_reduce_motion;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, AnyWindowHandle, App, ClickEvent, Context, ElementId, Entity, SharedString, Subscription, Task, Window, container_query, div};
use gs_base::clock;
use gs_core::session::turn_cause::TurnCause;

use crate::derive::home::date_words;
use crate::derive::lesson::wait_sentence;
use crate::derive::time_left::next_wake;
use crate::kit::not_in_trial;
use crate::lesson_bar::LessonBar;
use crate::look::compose::{FrameParts, Head, Room};
use crate::look::{ActiveLook as _, quiet};
use crate::motion::moment::Moment;
use crate::motion::swap::Swap;
use crate::pages::{Place, SpacePage};
use crate::pages::activity::{ActivityRow, ActivityState};
use crate::pages::home::{HomeModel, HomePage, focus_field, studied_of};
use crate::pages::lesson::{LessonModel, LessonPage};
use crate::pages::progress::{ProgressModel, ProgressPage};
use crate::records::Read;
use crate::records::feed::Feed;
#[cfg(test)]
use crate::records::feed::Snapshot;
use crate::records::spaces::Space;
use crate::trial;
use crate::trial::recorded::TITLE;
use crate::trial::teacher::{play_timeline, watch};
use crate::trial::samples::{Sample, SampleKind};

pub(crate) struct Frame {
	/// Every sample of the trial; none in a test's fixed frame.
	samples: Vec<Sample>,
	open: SampleKind,
	feed: Entity<Feed>,
	/// Where the learner is, with the page change while the page left fades out and the new one
	/// comes in.
	place: Swap<Place>,
	/// The time the pages count from, moved on by the clock whenever some words on screen change.
	now: i64,
	activity: ActivityState,
	/// When Activity last opened or closed, for its move; none if it never has.
	activity_changed: Option<Moment>,
	/// The navigation is slid in over a narrow page.
	nav_out: bool,
	/// What the scripted teacher did since the last stay-and-watch key or lesson turn, as Activity
	/// lists it, each row with the number it was added as, which its fade is kept by.
	watched: Vec<(u64, ActivityRow)>,
	/// How many rows Activity has been given.
	rows_added: u64,
	/// The space whose page was open last.
	last_space: Option<SharedString>,
	/// The window the frame fills, which Home's field is focused in.
	window: AnyWindowHandle,
	/// The pages' models, kept between frames, and how many times the feed and each page have
	/// changed, which a kept model is checked against.
	models: Models,
	changes: Changes,
	home: Entity<HomePage>,
	progress: Entity<ProgressPage>,
	lesson: Entity<LessonPage>,
	/// The lesson's plugins and demo, from the open sample's services; none in a fixed frame.
	bar: Option<Entity<LessonBar>>,
	_feed: Subscription,
	_pages: [Subscription; 2],
	_clock: Task<()>,
	_watching: Task<()>,
	_activation: Subscription,
}

impl Frame {
	/// Opens on Home with the first sample.
	pub(crate) fn new(samples: [Sample; 3], window: &mut Window, cx: &mut Context<Self>) -> Self {
		let [first, ..] = &samples;
		let (open, app) = (first.kind, first.app.clone());
		let feed = cx.new(|cx| Feed::new(app.clone(), cx));
		let bar = cx.new(|cx| LessonBar::new(app, TITLE, cx));
		Frame::holding(samples.into(), open, feed, Some(bar), window, cx)
	}

	/// A frame that draws `data` and reads nothing.
	#[cfg(test)]
	pub(crate) fn fixed(data: Snapshot, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let feed = cx.new(|_| Feed::fixed(data));
		Frame::holding(Vec::new(), SampleKind::YourData, feed, None, window, cx)
	}

	fn holding(samples: Vec<Sample>, open: SampleKind, feed: Entity<Feed>, bar: Option<Entity<LessonBar>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let _feed = Frame::watch(&feed, cx);
		// The Mac's Reduce motion switch is read again each time the window comes to the front, so
		// turning it on in System Settings counts on return.
		let _activation = cx.observe_window_activation(window, |_, _, cx| {
			apply_system_reduce_motion(cx);
			cx.notify();
		});
		let (activity, activity_changed, nav_out) = (ActivityState::default(), None, false);
		let this = cx.weak_entity();
		let home = cx.new(|cx| HomePage::new(this.clone(), window, cx));
		let progress = cx.new(|_| ProgressPage::new(this.clone()));
		let lesson = cx.new(|cx| LessonPage::new(this, window, cx));
		let _pages = [cx.observe(&home, |frame, _, _| frame.changes.home += 1), cx.observe(&progress, |frame, _, _| frame.changes.progress += 1)];
		let mut frame = Frame {
			samples,
			open,
			feed,
			place: Swap::new(Place::Home),
			now: clock::now_ms(),
			activity,
			activity_changed,
			nav_out,
			watched: Vec::new(),
			rows_added: 0,
			last_space: None,
			window: window.window_handle(),
			models: Models::default(),
			changes: Changes::default(),
			home,
			progress,
			lesson,
			bar,
			_feed,
			_pages,
			_clock: Task::ready(()),
			_watching: Task::ready(()),
			_activation,
		};
		frame.tick(cx);
		focus_field(&frame.home, frame.window, cx);
		frame
	}

	/// Draws again when the feed changes. A space's page whose space is no longer open goes Home.
	fn watch(feed: &Entity<Feed>, cx: &mut Context<Self>) -> Subscription {
		cx.observe(feed, |frame, feed, cx| {
			frame.changes.feed += 1;
			let gone = match (frame.place.shown(), &feed.read(cx).data().spaces) {
				(Place::Space { id, .. }, Read::Ready(spaces)) => !spaces.iter().any(|space| &space.id == id && !space.closed),
				_ => false,
			};
			if gone {
				frame.go(Place::Home, cx);
			}
			frame.tick(cx);
			cx.notify();
		})
	}

	/// Moves the time on, and sets the clock for the next change of any words the pages count.
	fn tick(&mut self, cx: &mut Context<Self>) {
		self.now = clock::now_ms();
		let dues: Vec<i64> = self.feed.read(cx).data().deadlines.ready().map(|deadlines| deadlines.open.iter().filter_map(|deadline| deadline.due_ms).collect()).unwrap_or_default();
		// The next change is always after now, so the wait is at least 1 ms.
		let wait = Duration::from_millis(u64::try_from(next_wake(&dues, self.now) - self.now).unwrap_or(1));
		self._clock = cx.spawn(async move |frame, cx| {
			cx.background_executor().timer(wait).await;
			// The frame is gone only once its window has closed, and then nothing is left to draw.
			frame
				.update(cx, |frame, cx| {
					frame.tick(cx);
					cx.notify();
				})
				.unwrap_or_default();
		});
	}

	pub(crate) fn feed(&self) -> &Entity<Feed> {
		&self.feed
	}

	pub(crate) fn home(&self) -> &Entity<HomePage> {
		&self.home
	}

	pub(crate) fn lesson(&self) -> &Entity<LessonPage> {
		&self.lesson
	}

	pub(crate) fn bar(&self) -> Option<&Entity<LessonBar>> {
		self.bar.as_ref()
	}

	pub(crate) fn last_space(&self) -> Option<&SharedString> {
		self.last_space.as_ref()
	}

	#[cfg(test)]
	pub(crate) fn place(&self) -> Place {
		self.place.shown().clone()
	}

	#[cfg(test)]
	pub(crate) fn activity(&self) -> ActivityState {
		self.activity
	}

	/// Opens at `place` with no change of page drawn, for a window that gets no frames to draw one
	/// in: the self-test's and the tests'.
	pub(crate) fn open_at(&mut self, place: Place, cx: &mut Context<Self>) {
		self.arrive(&place, cx);
		self.place = Swap::new(place);
	}

	/// What a page needs as it is reached: a space's page its space, Home its field's keys, and
	/// the lesson its start, which Activity then lists.
	fn arrive(&mut self, place: &Place, cx: &mut Context<Self>) {
		match place {
			Place::Space { id, .. } => {
				self.last_space = Some(id.clone());
				self.progress.update(cx, |progress, _| progress.open(id));
			}
			Place::Home => focus_field(&self.home, self.window, cx),
			Place::Lesson(space) => {
				self.lesson.update(cx, |lesson, cx| lesson.open(space.clone(), cx));
				self.lesson_work(None, Vec::new(), cx);
			}
			Place::Ask | Place::Outside(_) => {}
		}
	}

	/// Goes to `place`: the page there comes in with the look's page change, and the navigation
	/// slid in over a narrow page slides away.
	pub(crate) fn go(&mut self, place: Place, cx: &mut Context<Self>) {
		self.nav_out = false;
		self.arrive(&place, cx);
		if place != *self.place.shown() {
			self.place.swap_to(place, cx);
		}
		cx.notify();
	}

	/// A topic typed on Home: the recorded lesson opens in `space` at its first moment.
	pub(crate) fn study_topic(&mut self, space: Option<SharedString>, cx: &mut Context<Self>) {
		self.go(Place::Lesson(space), cx);
		self.lesson.update(cx, LessonPage::begin);
	}

	/// The lesson's teacher turn, as Activity lists it: while the teacher works, why, then each
	/// step; once it is done, its steps. A stay-and-watch timeline still playing stops.
	pub(crate) fn lesson_work(&mut self, cause: Option<TurnCause>, steps: Vec<SharedString>, cx: &mut Context<Self>) {
		let teacher = self.feed.read(cx).data().teacher_name();
		let working = cause.map(|cause| ActivityRow::Working(wait_sentence(&teacher, cause).into()));
		// A row already listed keeps its number, so it does not fade in again.
		let mut kept = std::mem::take(&mut self.watched);
		for row in working.into_iter().chain(steps.into_iter().map(ActivityRow::Step)) {
			let number = kept.iter().position(|(_, listed)| *listed == row).map_or_else(|| self.next_row(), |at| kept.remove(at).0);
			self.watched.push((number, row));
		}
		self._watching = Task::ready(());
		cx.notify();
	}

	/// The number the next row Activity is given goes by.
	fn next_row(&mut self) -> u64 {
		self.rows_added += 1;
		self.rows_added
	}

	/// "Study something new" on a space's page: Home opens with that space in its box's chip, and
	/// the box takes the keys, so there is one place to type a new topic.
	pub(crate) fn study_in(&mut self, space: SharedString, cx: &mut Context<Self>) {
		self.home.update(cx, |home, cx| home.choose(space, cx));
		self.go(Place::Home, cx);
	}

	/// A "stay and watch" key asked the teacher `asked`: Activity opens by itself, and the scripted
	/// teacher's rows land in it one by one.
	pub(crate) fn stay_and_watch(&mut self, asked: SharedString, cx: &mut Context<Self>) {
		if !self.activity.is_open() {
			self.activity_changed = Some(Moment::now(cx));
		}
		self.activity.watch();
		self.watched.clear();
		self._watching = play_timeline(watch(asked).into(), cx, |frame: &mut Self, row, cx| {
			let number = frame.next_row();
			frame.watched.push((number, row));
			cx.notify();
		});
		cx.notify();
	}

	/// The teacher's key: the learner opens or closes Activity.
	pub(crate) fn toggle_activity(&mut self, cx: &mut Context<Self>) {
		self.activity.toggle();
		self.activity_changed = Some(Moment::now(cx));
		cx.notify();
	}

	/// Activity's close key, or "Hide".
	pub(crate) fn close_activity(&mut self, cx: &mut Context<Self>) {
		self.activity.close();
		self.activity_changed = Some(Moment::now(cx));
		cx.notify();
	}

	/// Slides the navigation in over a narrow page, or away.
	pub(crate) fn slide_nav(&mut self, out: bool, cx: &mut Context<Self>) {
		self.nav_out = out;
		cx.notify();
	}

	/// Reads another sample's folder in place of the open one. The route stays where it is.
	pub(crate) fn open_sample(&mut self, kind: SampleKind, cx: &mut Context<Self>) {
		let Some(app) = self.samples.iter().find(|sample| sample.kind == kind).map(|sample| sample.app.clone()) else { return };
		if let Some(bar) = &self.bar {
			bar.update(cx, LessonBar::close_windows);
		}
		self.feed = cx.new(|cx| Feed::new(app.clone(), cx));
		self._feed = Frame::watch(&self.feed, cx);
		self.changes.feed += 1;
		self.bar = Some(cx.new(|cx| LessonBar::new(app, TITLE, cx)));
		self.open = kind;
		cx.notify();
	}

	fn head(&self, spaces: &[Space], cx: &App) -> Head {
		match self.place.shown() {
			Place::Home => {
				let open: Vec<&Space> = spaces.iter().collect();
				Head::Home { long: date_words(self.now, false).into(), short: date_words(self.now, true).into(), studied: studied_of(self.feed.read(cx).data(), &open, self.now) }
			}
			Place::Ask => Head::Named { title: "Ask".into() },
			Place::Space { id, page } => match spaces.iter().find(|space| &space.id == id) {
				Some(space) => Head::Space { space: space.clone(), page: *page },
				// The spaces are being read again, after a sample switch.
				None => Head::Named { title: page.name().into() },
			},
			Place::Lesson(space) => Head::Lesson { space: spaces.iter().find(|open| Some(&open.id) == space.as_ref()).cloned(), lesson: self.lesson.clone(), plugins: self.bar.clone() },
			Place::Outside(name) => Head::Named { title: name.clone() },
		}
	}

	/// The page of `place`, composed for its room, from its model as kept or built anew.
	fn page(&mut self, place: &Place, frame: &Entity<Frame>, cx: &App) -> AnyElement {
		let (feed, changes, now) = (self.feed.read(cx), self.changes, self.now);
		match place {
			Place::Home => {
				let entities = (frame.clone(), self.home.clone());
				let last = self.last_space.clone();
				let model = self.models.home.of((changes.feed, changes.home, now, last.clone()), || HomeModel::new(feed, now, entities, last.as_ref(), cx));
				container_query(move |size, window, cx| quiet::home(&model, Room::of(size), window, cx)).into_any_element()
			}
			Place::Lesson(space) => {
				let (lesson, open) = (self.lesson.clone(), self.activity.is_open());
				let model = self.models.lesson.of((changes.feed, space.clone(), open), || LessonModel::new(feed.data(), space.as_ref(), lesson, open));
				container_query(move |size, window, cx| quiet::lesson(&model, Room::of(size), window, cx)).into_any_element()
			}
			Place::Space { id, page: SpacePage::Progress } => {
				let entities = (frame.clone(), self.progress.clone());
				let model = self.models.progress.of((changes.feed, changes.progress, now, id.clone()), || ProgressModel::new(feed, id, now, entities, cx));
				// Every state the look keeps for the page belongs to this space, so another space's
				// page starts afresh.
				let space = ElementId::Name(format!("space:{id}").into());
				container_query(move |size, window, cx| window.with_element_namespace(space.clone(), |window| quiet::progress(&model, Room::of(size), window, cx))).into_any_element()
			}
			Place::Ask | Place::Space { .. } | Place::Outside(_) => not_in_trial::page(),
		}
	}

	/// The page area: the page left fading out, then the new one fading in as it rises.
	fn page_area(&mut self, frame: &Entity<Frame>, window: &mut Window, cx: &App) -> AnyElement {
		let drawn = self.place.drawn(cx.look().moves.page, window, cx);
		div().size_full().relative().left(drawn.off.0).top(drawn.off.1).opacity(drawn.opacity).child(self.page(&drawn.content, frame, cx)).into_any_element()
	}
}

/// How many times the feed and the pages whose state a model reads have told of a change.
#[derive(Clone, Copy, Default)]
struct Changes {
	feed: u64,
	home: u64,
	progress: u64,
}

/// The pages' models, each kept with what it was built from: the changes counted, the time and
/// the frame's own state it reads.
#[derive(Default)]
struct Models {
	home: Kept<(u64, u64, i64, Option<SharedString>), HomeModel>,
	progress: Kept<(u64, u64, i64, SharedString), ProgressModel>,
	lesson: Kept<(u64, Option<SharedString>, bool), LessonModel>,
}

/// A model kept between frames with what it was built from, and built again only once that
/// changed.
struct Kept<K, M>(Option<(K, Rc<M>)>);

impl<K, M> Default for Kept<K, M> {
	fn default() -> Self {
		Kept(None)
	}
}

impl<K: PartialEq, M> Kept<K, M> {
	fn of(&mut self, key: K, build: impl FnOnce() -> M) -> Rc<M> {
		if let Some((built, model)) = &self.0
			&& *built == key
		{
			return model.clone();
		}
		let model = Rc::new(build());
		self.0 = Some((key, model.clone()));
		model
	}
}

/// "Mark done", or with `done` false "Undo", from any page: the feed holds it, with the moment its
/// move starts from.
pub(crate) fn mark_done(frame: &Entity<Frame>, id: &SharedString, done: bool, cx: &mut App) {
	let feed = frame.read(cx).feed().clone();
	feed.update(cx, |feed, cx| feed.set_done(id, done, cx));
}

/// A click handler that takes the window to `place`.
pub(crate) fn go_to(frame: &Entity<Frame>, place: Place, window: &Window) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
	window.listener_for(frame, move |frame, _: &ClickEvent, _, cx| frame.go(place.clone(), cx))
}

/// A click handler that makes `change` to the frame.
pub(crate) fn act(frame: &Entity<Frame>, window: &Window, change: fn(&mut Frame, &mut Context<Frame>)) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
	window.listener_for(frame, move |frame, _: &ClickEvent, _, cx| change(frame, cx))
}

impl Render for Frame {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let frame = cx.entity();
		let spaces: Vec<Space> = self.feed.read(cx).data().spaces.ready().into_iter().flatten().filter(|space| !space.closed).cloned().collect();
		let head = self.head(&spaces, cx);
		let page = self.page_area(&frame, window, cx);
		let open = self.open;
		let teacher = self.feed.read(cx).data().teacher_name();
		let (activity, activity_changed, nav_out, watched) = (self.activity, self.activity_changed, self.nav_out, self.watched.clone());
		let new_learner = self.feed.read(cx).data().spaces.ready().is_some() && spaces.is_empty();
		let doing = self.lesson.read(cx).doing();
		let parts = FrameParts { frame: frame.clone(), place: self.place.shown().clone(), spaces, new_learner, head, page, teacher, doing, activity, activity_changed, watched, nav_out };
		let composed = quiet::frame(parts, window, cx);
		v_flex().size_full().child(div().flex_1().min_h_0().child(composed)).child(trial::bar::bar(&frame, open, window))
	}
}
