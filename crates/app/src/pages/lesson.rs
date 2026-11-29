//! The lesson page, with no look in it: the recorded lesson as far as it has gone, what waits in
//! Your turn, and the scripted teacher's turn while it plays (`lesson_play`). Every way into a
//! lesson opens the recorded lesson at its first question, in the space it was opened from; a
//! topic typed on Home opens it at its first moment, where the teacher gets the first step ready.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, Context, Entity, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window, point, px};
use gs_core::session::turn_cause::TurnCause;

use super::{Place, SpacePage};
use super::home::SpaceRef;
use super::lesson_state::{BoxAction, BoxTurn, BoxView, lesson_box};
use crate::derive::lesson::{DONE_FOR_TODAY, LAST_TOPIC, Verdict, stop_line};
use crate::frame::Frame;
use crate::motion::moment::Moment;
use crate::reading::{FoundAgain, SourceOpened, TeacherText, reveal_in};
use crate::records::feed::Snapshot;
use crate::trial::recorded::{CHOICE, PLAN, STEP_ONE, STEP_TWO, TYPED};
use crate::trial::teacher::{Timeline, Turn};
use crate::writing::{BoxEvent, TypedMath, WritingBox};

/// A block of the reading column, in order.
#[derive(Clone)]
pub(crate) enum Block {
	/// The teacher's words. A step's first passage has the step's number, which hangs in the gutter.
	Passage { number: Option<usize>, text: Entity<TeacherText> },
	/// The printed page the step reads.
	Figure,
	/// The learner's own words, sent to the teacher.
	Plate(SharedString),
	/// An answered question as the record keeps it, with its verdict once the teacher gives it.
	Answered { question: Question, answer: Answer, verdict: Option<Verdict> },
}

/// The recorded lesson's two questions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Question {
	/// Four choices, side by side.
	Choice,
	/// Math typed in the box.
	Typed,
}

impl Question {
	pub(crate) fn words(self) -> &'static str {
		match self {
			Question::Choice => CHOICE.question,
			Question::Typed => TYPED.question,
		}
	}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
	Picked(usize),
	Typed(TypedMath),
	DontKnow,
}

/// A question waiting in Your turn.
#[derive(Clone)]
pub(crate) struct Asking {
	pub(crate) question: Question,
	pub(crate) picked: Option<usize>,
	/// How sure, from 1 to 5; none is unrated.
	pub(crate) sure: Option<usize>,
	/// The answer sent, and the verdict it will get.
	pub(crate) sent: Option<(Answer, Verdict)>,
	/// When the teacher gave the verdict, which shows from then.
	pub(crate) judged: Option<Moment>,
}

/// What waits in Your turn.
#[derive(Clone)]
pub(crate) enum Waits {
	Asking(Asking),
	/// Nothing: the next step's key above the box, if there is one.
	Nothing(Option<NextKey>),
}

/// The key above the box when the lesson can move on, with today's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NextKey {
	Continue,
	DoneForToday,
	/// A first reply stopped: the lesson starts over.
	StartAgain,
}

impl NextKey {
	pub(crate) fn words(self) -> &'static str {
		match self {
			NextKey::Continue => "Continue",
			NextKey::DoneForToday => DONE_FOR_TODAY,
			NextKey::StartAgain => "Start again",
		}
	}

	/// The line before the key: what comes next, or that nothing does.
	pub(crate) fn line(self) -> Option<String> {
		match self {
			NextKey::Continue => PLAN.last().map(|next| stop_line(next)),
			NextKey::DoneForToday => Some(LAST_TOPIC.to_owned()),
			NextKey::StartAgain => None,
		}
	}
}

/// The teacher working on a turn.
#[derive(Clone)]
pub(crate) struct Work {
	pub(crate) cause: TurnCause,
	/// The step that opens the printed page has come.
	pub(crate) reads: bool,
	/// When its words began; the wait's sentence goes from then.
	pub(crate) writing: Option<Moment>,
	/// An Allow card waits for the learner.
	pub(crate) allow: bool,
	/// When it began, for the wait block's rise.
	pub(crate) since: Moment,
	/// The number of the step it writes, shown in the gutter while it waits.
	pub(crate) number: Option<usize>,
}

/// Find in the lesson's text: the field in the head, and each place found as its passage's block
/// and its place among that passage's.
pub(crate) struct Find {
	pub(crate) field: Entity<InputState>,
	pub(crate) places: Vec<(usize, usize)>,
	pub(crate) at: Option<usize>,
	_typing: Subscription,
}

pub(crate) struct LessonPage {
	pub(super) frame: WeakEntity<Frame>,
	pub(crate) space: Option<SharedString>,
	pub(crate) blocks: Vec<Block>,
	pub(crate) waits: Waits,
	/// When what waits last changed, for Your turn's move.
	pub(crate) waits_changed: Option<Moment>,
	pub(crate) work: Option<Work>,
	/// The last turn's steps, in the server's words: the wait lists them while the teacher works.
	pub(crate) steps: Vec<SharedString>,
	/// How many of the plan's steps are done, and the one being worked on.
	pub(crate) done: usize,
	pub(crate) current: Option<usize>,
	/// The plan step marked done last, and when, for its lit row.
	pub(crate) lit: Option<(usize, Moment)>,
	pub(crate) plan_open: bool,
	/// Your turn, docked at the foot, folded to its writing box.
	pub(crate) folded: bool,
	/// The printed page shown as printed, not in the look's ink.
	pub(crate) printed: bool,
	pub(crate) find: Option<Find>,
	pub(crate) writing: Entity<WritingBox>,
	pub(crate) column: ScrollHandle,
	/// What waits in Your turn, where it scrolls above the writing box.
	pub(crate) turn: ScrollHandle,
	/// The column keeps its end in sight as the wait and the words grow, from the start of a turn
	/// until the learner scrolls up or finds a word.
	pub(crate) following: bool,
	/// The turn being played and its task; what is left of it while an Allow card waits; the
	/// passage its words go into.
	pub(super) playing: Option<Turn>,
	pub(super) task: Task<()>,
	pub(super) rest: Timeline,
	pub(super) writing_to: Option<usize>,
	/// What the passages say: a source mark clicked, or places found again.
	heard: Vec<Subscription>,
	_box: Subscription,
}

impl LessonPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, window: &mut Window, cx: &mut Context<Self>) -> LessonPage {
		let writing = cx.new(|cx| WritingBox::new(window, cx));
		let _box = cx.subscribe(&writing, |page, _, event: &BoxEvent, cx| match event {
			BoxEvent::Changed => cx.notify(),
			BoxEvent::Enter => page.enter(cx),
		});
		let mut page = LessonPage {
			frame,
			space: None,
			blocks: Vec::new(),
			waits: Waits::Nothing(None),
			waits_changed: None,
			work: None,
			steps: Vec::new(),
			done: 0,
			current: None,
			lit: None,
			plan_open: false,
			folded: false,
			printed: false,
			find: None,
			writing,
			column: ScrollHandle::new(),
			turn: ScrollHandle::new(),
			following: false,
			playing: None,
			task: Task::ready(()),
			rest: Vec::new(),
			writing_to: None,
			heard: Vec::new(),
			_box,
		};
		page.open(None, cx);
		page
	}

	/// Opens the recorded lesson in `space`, at its first question: step one done, step two and
	/// its printed page shown.
	pub(crate) fn open(&mut self, space: Option<SharedString>, cx: &mut Context<Self>) {
		self.reset(space, cx);
		let (one, two) = (self.passage(Some(1), STEP_ONE, cx), self.passage(Some(2), STEP_TWO, cx));
		self.blocks = vec![one, two, Block::Figure];
		(self.done, self.current) = (1, Some(1));
		self.waits = Waits::Asking(Asking::new(Question::Choice));
		// The newest step is what the learner sees first.
		self.column.scroll_to_top_of_item(1);
	}

	/// A topic typed on Home: the lesson's first moment, with only the wait for the first step.
	pub(crate) fn begin(&mut self, cx: &mut Context<Self>) {
		self.reset(self.space.clone(), cx);
		self.current = Some(0);
		self.play(Turn::First, cx);
	}

	fn reset(&mut self, space: Option<SharedString>, cx: &mut Context<Self>) {
		self.space = space;
		(self.blocks, self.heard, self.steps, self.rest) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
		(self.waits, self.waits_changed, self.work, self.lit, self.find) = (Waits::Nothing(None), None, None, None, None);
		(self.done, self.current, self.playing, self.writing_to) = (0, None, None, None);
		(self.plan_open, self.folded, self.printed, self.following) = (false, false, false, false);
		self.task = Task::ready(());
		self.writing.update(cx, |writing, cx| writing.clear(cx));
		self.column.set_offset(point(px(0.), px(0.)));
		self.settle_box(cx);
		cx.notify();
	}

	/// A passage of the teacher's words. A source mark in it leads to the Files page of the
	/// lesson's space, where its file is, until the file has a page of its own.
	pub(super) fn passage(&mut self, number: Option<usize>, text: &str, cx: &mut Context<Self>) -> Block {
		let reveal = reveal_in(self.column.clone());
		let text = cx.new(|cx| TeacherText::new(text, Some(reveal), cx));
		self.heard.push(cx.subscribe(&text, |page, _, SourceOpened(source): &SourceOpened, cx| page.open_source(source, cx)));
		self.heard.push(cx.subscribe(&text, |page, _, _: &FoundAgain, cx| page.count_found(cx)));
		Block::Passage { number, text }
	}

	/// A source mark naming `source` was pressed: the Files page of the lesson's space, where the
	/// file is. A lesson with no space has no files to show.
	fn open_source(&mut self, source: &str, cx: &mut Context<Self>) {
		match self.space.clone() {
			Some(id) => self.go(Place::Space { id, page: SpacePage::Files }, cx),
			None => eprintln!("[lesson] {source} was pressed in a lesson with no space, whose files have no page"),
		}
	}

	pub(super) fn go(&self, place: Place, cx: &mut App) {
		if let Some(frame) = self.frame.upgrade() {
			frame.update(cx, |frame, cx| frame.go(place, cx));
		}
	}

	/// Step one's text, for the self-test's count of its formulas.
	pub(crate) fn first_passage(&self) -> Option<&Entity<TeacherText>> {
		self.blocks.iter().find_map(|block| match block {
			Block::Passage { text, .. } => Some(text),
			_ => None,
		})
	}

	pub(crate) fn busy(&self) -> bool {
		self.work.is_some()
	}

	/// Your turn's writing box as the state table has it.
	pub(crate) fn box_view(&self, teacher: &str, cx: &App) -> BoxView {
		let typed = !self.writing.read(cx).text(cx).trim().is_empty();
		// An answer sent leaves nothing to answer until the next question comes.
		let turn = match &self.waits {
			Waits::Asking(asking) if asking.sent.is_none() && asking.question == Question::Choice => BoxTurn::Choice { picked: asking.picked.is_some() },
			Waits::Asking(asking) if asking.sent.is_none() => BoxTurn::Written,
			Waits::Asking(_) => BoxTurn::Ask { next_key: false },
			Waits::Nothing(next) => BoxTurn::Ask { next_key: next.is_some() && !self.busy() },
		};
		lesson_box(teacher, self.busy(), typed, turn)
	}

	/// The writing box's placeholder, and whether its words are math, for what waits and the
	/// teacher's work now. It is set once the work at hand is over, as the teacher's name is read
	/// from the frame, which may be what called.
	pub(super) fn settle_box(&mut self, cx: &mut Context<Self>) {
		let page = cx.weak_entity();
		cx.defer(move |cx| {
			// The page is gone only once its window has closed, and the box with it.
			page.update(cx, |page, cx| {
				let teacher = page.frame.upgrade().map(|frame| frame.read(cx).feed().read(cx).data().teacher_name()).unwrap_or_default();
				let math = matches!(&page.waits, Waits::Asking(asking) if asking.question == Question::Typed && asking.sent.is_none());
				let placeholder = SharedString::from(page.box_view(&teacher, cx).placeholder);
				page.writing.update(cx, |writing, cx| writing.set_state(placeholder, math, cx));
			})
			.unwrap_or_default();
		});
	}

	/// Enter in the box presses what the state table says.
	fn enter(&mut self, cx: &mut Context<Self>) {
		match self.box_view("", cx).enter {
			Some(BoxAction::Submit) => self.submit(cx),
			Some(BoxAction::Send) => self.send(cx),
			None => {}
		}
	}

	/// A key of the box.
	pub(crate) fn press(&mut self, action: BoxAction, cx: &mut Context<Self>) {
		match action {
			BoxAction::Submit => self.submit(cx),
			BoxAction::Send => self.send(cx),
		}
	}

	pub(crate) fn pick(&mut self, at: usize, cx: &mut Context<Self>) {
		let busy = self.busy();
		if let Waits::Asking(asking) = &mut self.waits
			&& asking.sent.is_none()
			&& !busy
		{
			asking.picked = Some(at);
			cx.notify();
		}
	}

	/// "How sure?": a level from 1 to 5.
	pub(crate) fn rate(&mut self, level: usize, cx: &mut Context<Self>) {
		if let Waits::Asking(asking) = &mut self.waits
			&& asking.sent.is_none()
		{
			asking.sure = Some(level);
			cx.notify();
		}
	}

	/// "Submit answer": the pick, or the box's words for the typed question. Words typed under a
	/// pick go with it as the learner's reasoning.
	fn submit(&mut self, cx: &mut Context<Self>) {
		let typed: SharedString = self.writing.read(cx).text(cx).trim().to_owned().into();
		let Waits::Asking(asking) = &self.waits else { return };
		if asking.sent.is_some() || self.busy() {
			return;
		}
		let (answer, right, reasoning) = match (asking.question, asking.picked) {
			(Question::Choice, Some(at)) => (Answer::Picked(at), at == CHOICE.right, (!typed.is_empty()).then_some(typed)),
			(Question::Typed, _) if !typed.is_empty() => (Answer::Typed(TypedMath::new(typed.clone())), TYPED.takes(&typed), None),
			_ => return,
		};
		self.send_answer(answer, if right { Verdict::Right } else { Verdict::Wrong }, reasoning, cx);
	}

	/// "I don't know".
	pub(crate) fn dont_know(&mut self, cx: &mut Context<Self>) {
		if let Waits::Asking(asking) = &self.waits
			&& asking.sent.is_none()
			&& !self.busy()
		{
			self.send_answer(Answer::DontKnow, Verdict::DidntKnow, None, cx);
		}
	}

	fn send_answer(&mut self, answer: Answer, verdict: Verdict, reasoning: Option<SharedString>, cx: &mut Context<Self>) {
		let Waits::Asking(asking) = &mut self.waits else { return };
		let question = asking.question;
		asking.sent = Some((answer.clone(), verdict));
		self.blocks.extend(reasoning.map(Block::Plate));
		self.blocks.push(Block::Answered { question, answer, verdict: None });
		self.writing.update(cx, |writing, cx| writing.clear(cx));
		self.settle_box(cx);
		self.play(Turn::Answer { second: question == Question::Typed, right: verdict == Verdict::Right }, cx);
	}

	/// The box's words: while the teacher works they steer its reply, and otherwise they ask it.
	fn send(&mut self, cx: &mut Context<Self>) {
		let typed = self.writing.read(cx).text(cx).trim().to_owned();
		if typed.is_empty() {
			return;
		}
		self.writing.update(cx, |writing, cx| writing.clear(cx));
		self.say(typed.into(), cx);
	}

	/// Words sent as if typed: a stuck key's line, a "Try asking" line or the box's words.
	pub(crate) fn say(&mut self, words: SharedString, cx: &mut Context<Self>) {
		self.blocks.push(Block::Plate(words));
		if self.busy() {
			self.steps.push("Read your note".into());
			self.show_work(cx);
		} else {
			self.play(Turn::Ask, cx);
		}
		self.follow_newest();
		cx.notify();
	}

	/// The key above the box.
	pub(crate) fn press_next(&mut self, cx: &mut Context<Self>) {
		let Waits::Nothing(Some(key)) = self.waits else { return };
		match key {
			NextKey::Continue => {
				self.waits_now(Waits::Nothing(None), cx);
				self.play(Turn::Next, cx);
			}
			NextKey::DoneForToday => self.go(Place::Home, cx),
			NextKey::StartAgain => self.begin(cx),
		}
	}

	pub(super) fn waits_now(&mut self, waits: Waits, cx: &mut Context<Self>) {
		self.waits = waits;
		self.waits_changed = Some(Moment::now(cx));
		self.settle_box(cx);
	}

	/// The reading column shows its end, where the newest words are, and keeps it in sight.
	pub(super) fn follow_newest(&mut self) {
		self.following = true;
		self.column.scroll_to_bottom();
	}

	pub(crate) fn toggle_plan(&mut self, cx: &mut Context<Self>) {
		self.plan_open = !self.plan_open;
		cx.notify();
	}

	pub(crate) fn toggle_fold(&mut self, cx: &mut Context<Self>) {
		self.folded = !self.folded;
		cx.notify();
	}

	pub(crate) fn toggle_printed(&mut self, cx: &mut Context<Self>) {
		self.printed = !self.printed;
		cx.notify();
	}

	/// The head's Find key: the field takes the title's place and the keys, or goes.
	pub(crate) fn toggle_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.find.take().is_some() {
			self.mark_found("", cx);
			cx.notify();
			return;
		}
		let field = cx.new(|cx| InputState::new(window, cx).placeholder("Find in this lesson"));
		let _typing = cx.subscribe(&field, |page, field, event: &InputEvent, cx| match event {
			InputEvent::Change => {
				let word = field.read(cx).value();
				page.mark_found(&word, cx);
			}
			InputEvent::PressEnter { shift, .. } => page.find_step(!shift, cx),
			InputEvent::Focus | InputEvent::Blur => {}
		});
		field.update(cx, |field, cx| field.focus(window, cx));
		self.find = Some(Find { field, places: Vec::new(), at: None, _typing });
		cx.notify();
	}

	/// Marks every place `word` shows in the passages, and shows the first.
	fn mark_found(&mut self, word: &str, cx: &mut Context<Self>) {
		let mut places = Vec::new();
		for (at, block) in self.blocks.iter().enumerate() {
			if let Block::Passage { text, .. } = block {
				text.update(cx, |text, cx| text.mark(word, cx));
				places.extend((0..text.read(cx).found()).map(|place| (at, place)));
			}
		}
		if let Some(find) = &mut self.find {
			(find.at, find.places) = ((!places.is_empty()).then_some(0), places);
		}
		self.show_found(cx);
	}

	/// A passage found its places again as its words grew: Find's count follows, still on the place
	/// it showed, and nothing scrolls.
	fn count_found(&mut self, cx: &mut Context<Self>) {
		let Some(find) = &mut self.find else { return };
		let shown = find.at.and_then(|at| find.places.get(at)).copied();
		let counts = self.blocks.iter().enumerate().filter_map(|(at, block)| match block {
			Block::Passage { text, .. } => Some((at, text.read(cx).found())),
			_ => None,
		});
		find.places = counts.flat_map(|(at, count)| (0..count).map(move |place| (at, place))).collect();
		find.at = shown.and_then(|shown| find.places.iter().position(|place| *place == shown));
		cx.notify();
	}

	/// The next place found, or the one before; past the last it starts again.
	pub(crate) fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
		if let Some(find) = &mut self.find
			&& let Some(at) = find.at
		{
			let count = find.places.len();
			find.at = Some(if forward { (at + 1) % count } else { (at + count - 1) % count });
		}
		self.show_found(cx);
	}

	fn show_found(&mut self, cx: &mut Context<Self>) {
		self.following = false;
		let shown = self.find.as_ref().and_then(|find| find.places.get(find.at?)).copied();
		for (at, block) in self.blocks.iter().enumerate() {
			if let Block::Passage { text, .. } = block {
				let place = shown.filter(|(block, _)| *block == at).map(|(_, place)| place);
				text.update(cx, |text, cx| text.show(place, cx));
			}
		}
		cx.notify();
	}
}

/// What the lesson's look is handed each frame besides the page itself.
pub(crate) struct LessonModel {
	pub(crate) page: Entity<LessonPage>,
	/// The space it was opened from, once the spaces are read; none for a lesson with no space.
	pub(crate) space: Option<SpaceRef>,
	pub(crate) teacher: SharedString,
	/// Activity is open, so the wait's steps show there and not on the page.
	pub(crate) activity_open: bool,
}

impl LessonModel {
	pub(crate) fn new(data: &Snapshot, space: Option<&SharedString>, page: Entity<LessonPage>, activity_open: bool) -> LessonModel {
		let found = space.and_then(|id| data.spaces.ready()?.iter().find(|open| &open.id == id));
		LessonModel { page, space: found.map(SpaceRef::of), teacher: data.teacher_name(), activity_open }
	}
}

impl Asking {
	pub(super) fn new(question: Question) -> Asking {
		Asking { question, picked: None, sure: None, sent: None, judged: None }
	}
}
