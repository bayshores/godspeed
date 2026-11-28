//! The window's root: the look's frame around the page of the place you are at, and the trial bar
//! along the window's foot. The frame holds what a look switch must not touch: the route, the open
//! sample's feed, the lesson page and the time the pages count from.

use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::apply_system_reduce_motion;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Context, Entity, SharedString, Subscription, Task, Window, container_query, div, px};
use gs_base::clock;

use crate::derive::home::date_words;
use crate::derive::nearest::nearest;
use crate::derive::time_left::next_wake;
use crate::kit::not_in_trial;
use crate::lesson_bar::LessonBar;
use crate::lesson_screen::LessonScreen;
use crate::look::compose::{FrameParts, Head, Room};
use crate::look::{self, ActiveLook as _, LookKind};
use crate::motion::moment::Moment;
use crate::motion::swap::Swap;
use crate::pages::Place;
use crate::pages::activity::{ActivityRow, ActivityState};
use crate::pages::home::{HomeModel, HomePage, studied_of};
use crate::records::Read;
use crate::records::feed::Feed;
#[cfg(test)]
use crate::records::feed::Snapshot;
use crate::records::spaces::Space;
use crate::trial;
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
	/// The learner put a look's docked navigation away.
	nav_shut: bool,
	/// The spaces whose pages a look's navigation lists under them: the one you are in opens by
	/// itself, and the others stay as the learner left them.
	expanded: HashSet<SharedString>,
	/// What the scripted teacher did since the last stay-and-watch key, as Activity lists it.
	watched: Vec<ActivityRow>,
	/// The space whose page was open last.
	last_space: Option<SharedString>,
	home: Entity<HomePage>,
	lesson: Entity<LessonScreen>,
	/// The lesson's plugins and demo, from the open sample's services; none in a fixed frame.
	bar: Option<Entity<LessonBar>>,
	_feed: Subscription,
	_clock: Task<()>,
	_watching: Task<()>,
	_activation: Subscription,
}

impl Frame {
	/// Opens on Home with the first sample.
	pub(crate) fn new(samples: [Sample; 3], window: &mut Window, cx: &mut Context<Self>) -> Self {
		let [first, ..] = &samples;
		let (open, app) = (first.kind, first.app.clone());
		let lesson = cx.new(|cx| LessonScreen::new(window, cx));
		let topic = lesson.read(cx).topic();
		let feed = cx.new(|cx| Feed::new(app.clone(), cx));
		let bar = cx.new(|cx| LessonBar::new(app, topic, cx));
		Frame::holding(samples.into(), open, feed, (lesson, Some(bar)), window, cx)
	}

	/// A frame that draws `data` and reads nothing.
	#[cfg(test)]
	pub(crate) fn fixed(data: Snapshot, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let lesson = cx.new(|cx| LessonScreen::new(window, cx));
		let feed = cx.new(|_| Feed::fixed(data));
		Frame::holding(Vec::new(), SampleKind::YourData, feed, (lesson, None), window, cx)
	}

	fn holding(samples: Vec<Sample>, open: SampleKind, feed: Entity<Feed>, (lesson, bar): (Entity<LessonScreen>, Option<Entity<LessonBar>>), window: &mut Window, cx: &mut Context<Self>) -> Self {
		let _feed = Frame::watch(&feed, cx);
		// The Mac's Reduce motion switch is read again each time the window comes to the front, so
		// turning it on in System Settings counts on return.
		let _activation = cx.observe_window_activation(window, |_, _, cx| {
			apply_system_reduce_motion(cx);
			cx.notify();
		});
		let (activity, activity_changed, nav_out) = (ActivityState::default(), None, false);
		let this = cx.weak_entity();
		let home = cx.new(|cx| HomePage::new(this, window, cx));
		let mut frame = Frame {
			samples,
			open,
			feed,
			place: Swap::new(Place::Home),
			now: clock::now_ms(),
			activity,
			activity_changed,
			nav_out,
			nav_shut: false,
			expanded: HashSet::new(),
			watched: Vec::new(),
			last_space: None,
			home,
			lesson,
			bar,
			_feed,
			_clock: Task::ready(()),
			_watching: Task::ready(()),
			_activation,
		};
		frame.tick(cx);
		frame
	}

	/// Draws again when the feed changes. A space's page whose space is no longer open goes Home.
	fn watch(feed: &Entity<Feed>, cx: &mut Context<Self>) -> Subscription {
		cx.observe(feed, |frame, feed, cx| {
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

	pub(crate) fn home_page(&self) -> &Entity<HomePage> {
		&self.home
	}

	pub(crate) fn lesson(&self) -> &Entity<LessonScreen> {
		&self.lesson
	}

	pub(crate) fn bar(&self) -> Option<&Entity<LessonBar>> {
		self.bar.as_ref()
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
	pub(crate) fn open_at(&mut self, place: Place) {
		if let Place::Space { id, .. } = &place {
			self.expanded.insert(id.clone());
		}
		self.place = Swap::new(place);
	}

	/// Goes to `place`: the page there comes in with the look's page change, and the navigation
	/// slid in over a narrow page slides away.
	pub(crate) fn go(&mut self, place: Place, cx: &mut Context<Self>) {
		self.nav_out = false;
		match &place {
			Place::Space { id, .. } => {
				self.last_space = Some(id.clone());
				self.expanded.insert(id.clone());
			}
			Place::Home => self.home.update(cx, |home, _| home.ask_focus()),
			Place::Ask | Place::Lesson | Place::Outside(_) => {}
		}
		if place != *self.place.shown() {
			self.place.swap_to(place, cx);
		}
		cx.notify();
	}

	/// A "stay and watch" key asked the teacher `asked`: Activity opens by itself, and the scripted
	/// teacher's rows land in it one by one.
	pub(crate) fn stay_and_watch(&mut self, asked: SharedString, cx: &mut Context<Self>) {
		if !self.activity.is_open() {
			self.activity_changed = Some(Moment::now(cx));
		}
		self.activity.watch();
		self.watched.clear();
		self._watching = cx.spawn(async move |frame, cx| {
			let mut played = Duration::ZERO;
			for (at, row) in trial::teacher::watch(asked) {
				cx.background_executor().timer(at.saturating_sub(played)).await;
				played = at;
				let landed = frame.update(cx, |frame, cx| {
					frame.watched.push(row);
					cx.notify();
				});
				// The frame is gone only once its window has closed.
				if landed.is_err() {
					return;
				}
			}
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

	/// The key that puts a look's docked navigation away, or brings it back.
	pub(crate) fn toggle_nav(&mut self, cx: &mut Context<Self>) {
		self.nav_shut = !self.nav_shut;
		cx.notify();
	}

	/// Lists the pages of the space `id` under it in a look's navigation, or folds them away.
	pub(crate) fn toggle_space(&mut self, id: SharedString, cx: &mut Context<Self>) {
		if !self.expanded.remove(&id) {
			self.expanded.insert(id);
		}
		cx.notify();
	}

	/// Reads another sample's folder in place of the open one. The route stays where it is.
	pub(crate) fn open_sample(&mut self, kind: SampleKind, cx: &mut Context<Self>) {
		let Some(app) = self.samples.iter().find(|sample| sample.kind == kind).map(|sample| sample.app.clone()) else { return };
		if let Some(bar) = &self.bar {
			bar.update(cx, LessonBar::close_windows);
		}
		let topic = self.lesson.read(cx).topic();
		self.feed = cx.new(|cx| Feed::new(app.clone(), cx));
		self._feed = Frame::watch(&self.feed, cx);
		self.bar = Some(cx.new(|cx| LessonBar::new(app, topic, cx)));
		self.open = kind;
		cx.notify();
	}

	pub(crate) fn switch_look(&mut self, kind: LookKind, window: &mut Window, cx: &mut Context<Self>) {
		look::switch(kind, window, cx);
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
			Place::Lesson => Head::Lesson { title: self.lesson.read(cx).topic().into() },
			Place::Outside(name) => Head::Named { title: (*name).into() },
		}
	}

	/// What Home shows now.
	fn home_model(&self, frame: &Entity<Frame>, cx: &App) -> Rc<HomeModel> {
		Rc::new(HomeModel::new(self.feed.read(cx).data(), self.now, (frame.clone(), self.home.clone()), self.last_space.as_ref(), cx))
	}

	/// The page of `place`, composed for its room. `home` is Home's model where it was worked out
	/// for this frame already.
	fn page(&self, place: &Place, frame: &Entity<Frame>, home: Option<&Rc<HomeModel>>, cx: &App) -> AnyElement {
		match place {
			Place::Home => {
				let model = home.cloned().unwrap_or_else(|| self.home_model(frame, cx));
				container_query(move |size, window, cx| cx.look().compose().home(&model, Room::of(size), window, cx)).into_any_element()
			}
			Place::Lesson => {
				let bar = self.bar.clone().map(|bar| div().px(px(16.)).pt(px(8.)).child(bar));
				v_flex().size_full().font_family(cx.look().tokens.fonts.reading).children(bar).child(div().flex_1().min_h_0().child(self.lesson.clone())).into_any_element()
			}
			Place::Ask | Place::Space { .. } | Place::Outside(_) => not_in_trial::page(),
		}
	}

	/// The page area: the page left fading out, then the new one fading in as it rises.
	fn page_area(&mut self, frame: &Entity<Frame>, home: Option<&Rc<HomeModel>>, window: &mut Window, cx: &App) -> AnyElement {
		let drawn = self.place.drawn(cx.look().moves.page, window, cx);
		div().size_full().relative().left(drawn.off.0).top(drawn.off.1).opacity(drawn.opacity).child(self.page(&drawn.content, frame, home, cx)).into_any_element()
	}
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
		let home = (matches!(self.place.shown(), Place::Home) || cx.look().compose().home_everywhere()).then(|| self.home_model(&frame, cx));
		let page = self.page_area(&frame, home.as_ref(), window, cx);
		let (look, open) = (cx.look().kind, self.open);
		let teacher = self.feed.read(cx).data().teacher.ready().cloned().unwrap_or_default();
		let (activity, activity_changed, nav_out, watched) = (self.activity, self.activity_changed, self.nav_out, self.watched.clone());
		let data = self.feed.read(cx).data();
		let new_learner = data.spaces.ready().is_some() && spaces.is_empty();
		let nearest = data.deadlines.ready().map(|lists| nearest(&lists.open, &spaces, self.now)).unwrap_or_default();
		let no_space_lessons = data.no_space.ready().is_some_and(|lessons| !lessons.lessons.is_empty());
		let (nav_shut, expanded) = (self.nav_shut, self.expanded.clone());
		let place = self.place.shown().clone();
		let parts = FrameParts { frame: frame.clone(), place, spaces, new_learner, nearest, no_space_lessons, head, page, home, teacher, activity, activity_changed, watched, nav_out, nav_shut, expanded };
		let composed = cx.look().compose().frame(parts, window, cx);
		v_flex().size_full().child(div().flex_1().min_h_0().child(composed)).child(trial::bar::bar(&frame, look, open, window))
	}
}
