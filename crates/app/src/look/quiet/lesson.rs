//! Quiet's lesson: the plan under the head, the reading column with each step's number hanging in
//! its gutter and the wait at its end, and Your turn, a raised column at the right of a wide page
//! and docked at the foot of a narrow or medium one. The reading measure is 680 and its text the
//! reading face at 17 on 28; nothing else on the page is as bright as the newest words.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, Pixels, ScrollEvent, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use crate::kit::lesson::figure::figure;
use crate::kit::lesson::plan::{PlanAt, plan};
use crate::kit::lesson::record::{answered, plate};
use crate::kit::lesson::turn::{TurnParts, above, well};
use crate::kit::lesson::wait::wait_block;
use crate::kit::{reg, reg_fills};
use crate::kit::scroll_edges::with_edge_fades;
use crate::kit::words::{Role, Words, in_role};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::pages::lesson::{Block, LessonModel, LessonPage, Waits, Work};
use crate::pages::lesson_state::BoxView;
use crate::writing::WritingBox;

const MEASURE: f32 = 680.;
/// The gutter the step numbers hang in, and a narrow page's.
const GUTTER: f32 = 48.;
const GUTTER_NARROW: f32 = 40.;
/// Your turn's column on a wide page, and on a very wide one.
const TURN: f32 = 380.;
const TURN_VERY_WIDE: f32 = 440.;
/// Steps apart in the column, and the other blocks of a step.
const STEPS_APART: f32 = 48.;
const BLOCKS_APART: f32 = 24.;
/// A step number's drop from the top of its step's first line, to sit on that line's baseline.
const NUMBER_DROP: f32 = 5.;

/// What the page shows this frame, taken from the lesson page in one read.
struct Seen {
	blocks: Vec<Block>,
	waits: Waits,
	work: Option<Work>,
	steps: Vec<SharedString>,
	plan_steps: Vec<SharedString>,
	plan_done: usize,
	plan_current: Option<usize>,
	plan_lit: Option<(usize, crate::motion::moment::Moment)>,
	plan_open: bool,
	failure: Option<SharedString>,
	folded: bool,
	printed: bool,
	column: ScrollHandle,
	turn_scroll: ScrollHandle,
	writing: Entity<WritingBox>,
	view: BoxView,
}

impl Seen {
	fn of(model: &LessonModel, cx: &App) -> Seen {
		let page = model.page.read(cx);
		Seen {
			blocks: page.blocks.clone(),
			waits: page.waits.clone(),
			work: page.work.clone(),
			steps: page.steps.clone(),
			plan_steps: page.plan_steps.clone(),
			plan_done: page.done,
			plan_current: page.current,
			plan_lit: page.lit,
			plan_open: page.plan_open,
			failure: page.failure.clone(),
			folded: page.folded,
			printed: page.printed,
			column: page.column.clone(),
			turn_scroll: page.turn_scroll.clone(),
			writing: page.writing.clone(),
			view: page.box_view(&model.teacher, cx),
		}
	}

	fn plan_at(&self) -> PlanAt<'_> {
		PlanAt { steps: &self.plan_steps, done: self.plan_done, current: self.plan_current, lit: self.plan_lit, open: self.plan_open }
	}

	fn turn<'a>(&'a self, page: &'a Entity<LessonPage>, docked: bool, changed: Option<crate::motion::moment::Moment>, width: Pixels) -> TurnParts<'a> {
		let allow = self.work.as_ref().is_some_and(|work| !work.approvals.is_empty());
		TurnParts {
			page,
			scroll: &self.turn_scroll,
			waits: &self.waits,
			busy: self.work.is_some(),
			allow,
			failure: self.failure.as_ref(),
			view: self.view.clone(),
			writing: &self.writing,
			docked: docked.then_some(self.folded),
			changed,
			width,
		}
	}
}

pub(crate) fn lesson(model: &LessonModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let seen = Seen::of(model, cx);
	let changed = model.page.read(cx).waits_changed;
	let tokens = &cx.look().tokens;
	let color = model.space.as_ref().map_or(tokens.text.one, |space| tokens.spaces[space.color_index].fill);
	let side = tokens.space.page_side.at(room.width);
	let gutter = px(if room.width == Width::Narrow { GUTTER_NARROW } else { GUTTER });
	let id = match room.width {
		Width::Narrow | Width::Medium => reg_fills(&format!("lesson:{}", room.width.name()), "docks Your turn at the foot while the lesson grows"),
		Width::Wide | Width::VeryWide => reg(&format!("lesson:{}", room.width.name())),
	};
	let plan = plan(&model.page, seen.plan_at(), color, window, cx);
	let column = column(model, &seen, gutter, color, window, cx);
	match room.width {
		Width::Wide | Width::VeryWide => {
			let wide = room.width == Width::Wide;
			let turn_width = px(if wide { TURN } else { TURN_VERY_WIDE });
			let card = card(&seen.turn(&model.page, false, changed, turn_width - px(40.)), room.size.height - px(24.), px(20.), false, window, cx);
			let bottom = cx.look().tokens.space.section;
			let reading = v_flex().h_full().min_w_0().children(plan.map(|plan| div().pl(side + gutter - px(8.)).pr(side).pt(px(8.)).child(plan))).child(scrolling(&seen.column, &model.page, column, (side, bottom), cx));
			let turn = div().w(turn_width).flex_none().pt(px(8.)).pb(px(8.)).pr(px(16.)).child(card);
			let group = if wide {
				h_flex().size_full().items_start().child(reading.flex_1()).child(turn)
			} else {
				// The reading column and Your turn centre together as one group.
				let reading = reading.w(side * 2. + gutter + px(MEASURE)).flex_none();
				h_flex().size_full().items_start().justify_center().gap(px(16.)).child(reading).child(turn)
			};
			group.id(id).test_support().into_any_element()
		}
		Width::Narrow | Width::Medium => {
			let measure = gutter + px(MEASURE);
			let centred = |content: AnyElement| div().w_full().max_w(measure).mx_auto().child(content).into_any_element();
			let plan = plan.map(|plan| div().w_full().px(side).child(centred(div().pl(gutter - px(8.)).pt(px(8.)).child(plan).into_any_element())));
			let column = column.into_iter().map(centred).collect();
			let reading = v_flex().w_full().flex_1().min_h_0().children(plan).child(scrolling(&seen.column, &model.page, column, (side, px(24.)), cx));
			let padding = px(if room.width == Width::Narrow { 16. } else { 20. });
			let dock_width = (room.size.width - px(12.)).min(measure + side * 2.);
			let card = card(&seen.turn(&model.page, true, changed, dock_width - padding * 2.), room.size.height * 0.5, padding, true, window, cx);
			let dock = div().w_full().flex_none().flex().justify_center().px(px(6.)).child(div().w(dock_width).child(card));
			v_flex().id(id).size_full().child(reading).child(dock).test_support().into_any_element()
		}
	}
}

/// The reading column's scrolling region, `side` in from each side and `bottom` from its foot,
/// with the column's `items` as its own children, so a step can be scrolled to by its place.
/// Scrolled up by the learner, it stops following its end.
fn scrolling(handle: &ScrollHandle, page: &Entity<LessonPage>, items: Vec<AnyElement>, (side, bottom): (Pixels, Pixels), cx: &App) -> AnyElement {
	let page = page.clone();
	let region = div()
		.id(reg("scroll:lesson:column"))
		.w_full()
		.flex_1()
		.min_h_0()
		.flex()
		.flex_col()
		.px(side)
		.pt(px(16.))
		.pb(bottom)
		.overflow_y_scroll()
		.track_scroll(handle)
		.on_scroll(move |event: &ScrollEvent, _, cx| {
			if event.delta.pixel_delta(px(20.)).y > px(0.) {
				page.update(cx, |page, cx| {
					page.following = false;
					cx.notify();
				});
			}
		})
		.children(items)
		.test_support();
	with_edge_fades(region, handle, cx.look().tokens.surface.page).flex_1().into_any_element()
}

/// The blocks of the lesson, then the wait while the teacher works.
fn column(model: &LessonModel, seen: &Seen, gutter: Pixels, color: Hsla, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	let newest = seen.work.as_ref().and_then(|work| work.number).or_else(|| seen.blocks.iter().rev().find_map(|block| if let Block::Passage { number, .. } = block { *number } else { None }));
	let mut items = Vec::new();
	for (at, block) in seen.blocks.iter().enumerate() {
		let (number, content, apart) = match block {
			Block::Passage { number, text } => (*number, in_role(Role::Reading, cx.look().tokens.text.one, cx).id(reg(&format!("lesson:passage-{at}"))).w_full().child(text.clone()).test_support().into_any_element(), if number.is_some() { STEPS_APART } else { BLOCKS_APART }),
			Block::Figure(data) => (None, figure(&model.page, data, seen.printed, cx), BLOCKS_APART),
			Block::Plate(words) => (None, plate(words, at, cx), BLOCKS_APART),
			Block::Answered(block) => (None, answered(block, at, cx), BLOCKS_APART),
		};
		let apart = if at == 0 { 0. } else { apart };
		items.push(hanging(number, newest, content, gutter, color, cx).pt(px(apart)).into_any_element());
	}
	// The wait stands where the step it writes will be, so it takes that step's room above it.
	let wait_number = seen.work.as_ref().and_then(|work| work.number);
	let wait_apart = if seen.blocks.is_empty() { 0. } else if wait_number.is_some() { STEPS_APART } else { BLOCKS_APART };
	let wait = wait_block(&model.page, seen.work.as_ref(), &seen.steps, &model.teacher, !model.activity_open, window, cx);
	items.push(hanging(wait_number, newest, wait, gutter, color, cx).pt(px(if seen.work.is_some() { wait_apart } else { 0. })).into_any_element());
	items
}

/// `content` beside the gutter, with its step's `number` hanging there: the newest in the space's
/// color, the others quieter.
fn hanging(number: Option<usize>, newest: Option<usize>, content: AnyElement, gutter: Pixels, color: Hsla, cx: &App) -> gpui_kit::Div {
	let tokens = &cx.look().tokens;
	let numeral = number.map(|number| {
		let tone = if Some(number) == newest { color } else { tokens.text.three };
		div().pt(px(NUMBER_DROP)).child(Words::new(number.to_string(), Role::Key, tone).named("lesson", &format!("step-number-{number}")))
	});
	h_flex().w_full().items_start().child(div().w(gutter).flex_none().children(numeral)).child(div().flex_1().min_w_0().max_w(px(MEASURE)).child(content))
}

/// Your turn as a raised card, `max_height` at most: what waits scrolls inside it while the well
/// stays at its foot. Docked, its top corners are round and it sits on the panel's foot.
fn card(parts: &TurnParts, max_height: Pixels, padding: Pixels, docked: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let above = above(parts, window, cx);
	let well = well(parts, cx);
	let tokens = &cx.look().tokens;
	let card = v_flex()
		.id(reg("lesson:turn"))
		.w_full()
		.max_h(max_height)
		.p(padding)
		.gap(px(16.))
		.bg(tokens.surface.raised)
		.shadow(tokens.shadow.raised.clone())
		.child(with_edge_fades(div().id(reg("scroll:lesson:turn")).w_full().min_h_0().flex_shrink(1.).overflow_y_scroll().track_scroll(parts.scroll).child(above).test_support(), parts.scroll, tokens.surface.raised).flex_shrink(1.))
		.child(well);
	let card = if docked { card.rounded_t(tokens.radius.raised) } else { card.rounded(tokens.radius.raised) };
	card.test_support().into_any_element()
}
