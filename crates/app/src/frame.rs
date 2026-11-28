//! The window's root: the look's frame around the page of the place you are at, and the trial bar
//! along the window's foot. The frame holds what a look switch must not touch: the route, the open
//! sample's feed and the lesson page.

use std::rc::Rc;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, Subscription, Window, container_query, div, px};
use gs_base::clock;

use crate::derive::home::date_words;
use crate::lesson_bar::LessonBar;
use crate::lesson_screen::LessonScreen;
use crate::look::compose::{FrameParts, Head, Room};
use crate::look::{self, ActiveLook as _, LookKind};
use crate::pages::Place;
use crate::pages::home::HomeModel;
use crate::records::feed::Feed;
#[cfg(test)]
use crate::records::feed::Snapshot;
use crate::trial;
use crate::trial::samples::{Sample, SampleKind};

pub(crate) struct Frame {
	/// Every sample of the trial; none in a test's fixed frame.
	samples: Vec<Sample>,
	open: SampleKind,
	feed: Entity<Feed>,
	place: Place,
	lesson: Entity<LessonScreen>,
	/// The lesson's plugins and demo, from the open sample's services; none in a fixed frame.
	bar: Option<Entity<LessonBar>>,
	_feed: Subscription,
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
		Frame::holding(samples.into(), open, feed, lesson, Some(bar), cx)
	}

	/// A frame that draws `data` and reads nothing.
	#[cfg(test)]
	pub(crate) fn fixed(data: Snapshot, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let lesson = cx.new(|cx| LessonScreen::new(window, cx));
		let feed = cx.new(|_| Feed::fixed(data));
		Frame::holding(Vec::new(), SampleKind::YourData, feed, lesson, None, cx)
	}

	fn holding(samples: Vec<Sample>, open: SampleKind, feed: Entity<Feed>, lesson: Entity<LessonScreen>, bar: Option<Entity<LessonBar>>, cx: &mut Context<Self>) -> Self {
		let _feed = cx.observe(&feed, |_, _, cx| cx.notify());
		Frame { samples, open, feed, place: Place::Home, lesson, bar, _feed }
	}

	pub(crate) fn feed(&self) -> &Entity<Feed> {
		&self.feed
	}

	pub(crate) fn lesson(&self) -> &Entity<LessonScreen> {
		&self.lesson
	}

	pub(crate) fn bar(&self) -> Option<&Entity<LessonBar>> {
		self.bar.as_ref()
	}

	#[cfg(test)]
	pub(crate) fn place(&self) -> Place {
		self.place
	}

	pub(crate) fn go(&mut self, place: Place, cx: &mut Context<Self>) {
		self.place = place;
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
		self._feed = cx.observe(&self.feed, |_, _, cx| cx.notify());
		self.bar = Some(cx.new(|cx| LessonBar::new(app, topic, cx)));
		self.open = kind;
		cx.notify();
	}

	pub(crate) fn switch_look(&mut self, kind: LookKind, window: &mut Window, cx: &mut Context<Self>) {
		look::switch(kind, window, cx);
		cx.notify();
	}
}

impl Render for Frame {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let frame = cx.entity();
		let data = self.feed.read(cx).data();
		let spaces = data.spaces.ready().into_iter().flatten().filter(|space| !space.closed).cloned().collect();
		let (head, page) = match self.place {
			Place::Home => {
				let now = clock::now_ms();
				let model = Rc::new(HomeModel::new(data, now, frame.clone()));
				let head = Head::Home { long: date_words(now, false).into(), short: date_words(now, true).into() };
				let page = container_query(move |size, window, cx| cx.look().compose().home(&model, Room::of(size), window, cx)).into_any_element();
				(head, page)
			}
			Place::Lesson => {
				let head = Head::Lesson { title: self.lesson.read(cx).topic().into() };
				let bar = self.bar.clone().map(|bar| div().px(px(16.)).pt(px(8.)).child(bar));
				let page = v_flex().size_full().font_family(cx.look().tokens.fonts.reading).children(bar).child(div().flex_1().min_h_0().child(self.lesson.clone()));
				(head, page.into_any_element())
			}
		};
		let (look, open) = (cx.look().kind, self.open);
		let parts = FrameParts { frame: frame.clone(), place: self.place, spaces, head, page };
		let composed = cx.look().compose().frame(parts, window, cx);
		v_flex().size_full().child(div().flex_1().min_h_0().child(composed)).child(trial::bar::bar(&frame, look, open, window))
	}
}
