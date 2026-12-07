//! Compact one-line narrow (`< 960 pt`) plan bar pinned over the chat stream when a plan or
//! homework problem list is active, plus shared `PlanAt` / `ProblemsAt` metadata for `plan_map`.

use std::time::Duration;

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, SharedString, TestSupportExt as _, Window, div, px};

use crate::kit::keys::{Key, KeyKind};
use crate::kit::lesson::plan_map::plan_map_key;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::moment::Moment;
use crate::pages::lesson::{Enlarged, LessonPage};
use crate::records::lesson_sheets::{ProblemListItem, next_problem, problem_title};

/// Where the plan is: its steps, links for its map, steps done, current step, and any lit moment.
#[derive(Clone, Copy)]
pub(crate) struct PlanAt<'a> {
	pub(crate) steps: &'a [SharedString],
	/// The plan's links between steps, for its map.
	pub(crate) links: &'a [(usize, usize)],
	/// How many steps are done.
	pub(crate) done: usize,
	pub(crate) current: Option<usize>,
	pub(crate) lit: Option<(usize, Moment)>,
	/// A lesson with a problem list shows its problems in place of steps.
	pub(crate) problems: Option<ProblemsAt<'a>>,
}

/// A lesson's problem list: every problem in order and the open one.
#[derive(Clone, Copy)]
pub(crate) struct ProblemsAt<'a> {
	pub(crate) list: &'a [ProblemListItem],
	pub(crate) open: Option<&'a str>,
}

/// How lit the step marked done last is, 0 to 1: in, held, then out.
fn lit_share(lit: Option<(usize, Moment)>, window: &mut Window, cx: &App) -> f32 {
	let Some((_, moment)) = lit else { return 0. };
	let moves = cx.look().moves.lesson;
	let into = moment.at(moves.lit_in, Duration::ZERO, Travel::Tone, window, cx);
	let out = moment.at(moves.lit_out, moves.lit_in.length + moves.lit_held, Travel::Tone, window, cx);
	(into * (1. - out)).clamp(0., 1.)
}

/// Compact one-line plan bar for narrow (`< 960 pt`) chat windows: `Step N of M`, current step
/// title (separated by space, no dot dividers), `Map`, and `End plan`.
pub(crate) fn narrow_plan_bar(
	page: &Entity<LessonPage>,
	at: PlanAt<'_>,
	plan_running: bool,
	busy: bool,
	color: Hsla,
	window: &mut Window,
	cx: &App,
) -> Option<AnyElement> {
	let tokens = &cx.look().tokens;
	let (label_el, map_el, end_el): (AnyElement, Option<AnyElement>, Option<AnyElement>) = if let Some(problems) = at.problems {
		if problems.list.is_empty() {
			return None;
		}
		let current = |p: &ProblemListItem| problems.open == Some(p.number.as_ref());
		let line = match problems.list.iter().find(|p| current(p)).or_else(|| next_problem(problems.list)) {
			Some(p) => h_flex()
				.flex_1()
				.min_w_0()
				.items_center()
				.gap(px(8.))
				.child(div().flex_none().child(Words::new(problem_title(&p.number), Role::Count, tokens.text.two).named("lesson", "plan-count")))
				.children((p.title != p.number).then(|| {
					div().flex_1().min_w_0().flex().child(Words::new(p.title.clone(), Role::Ui, tokens.text.one).named("lesson", "plan-current").cut())
				}))
				.into_any_element(),
			None => {
				let done = problems.list.iter().filter(|p| p.done).count();
				Words::new(format!("{done} of {} done", problems.list.len()), Role::Count, tokens.text.two).named("lesson", "plan-count").into_any_element()
			}
		};
		(line, None, None)
	} else {
		if !plan_running || at.steps.is_empty() {
			return None;
		}
		let active_index = at.current.or(at.done.checked_sub(1)).unwrap_or(0);
		let count = Words::new(format!("Step {} of {}", active_index + 1, at.steps.len()), Role::Count, tokens.text.two).named("lesson", "plan-count");
		let title = at.steps.get(active_index).map(|name| {
			div().flex_1().min_w_0().flex().child(Words::new(name.clone(), Role::Ui, tokens.text.one).named("lesson", "plan-current").cut())
		});
		let label = h_flex().flex_1().min_w_0().items_center().gap(px(8.)).child(div().flex_none().child(count)).children(title).into_any_element();
		let map_btn = plan_map_key(page, at, cx).or_else(|| {
			(at.steps.len() > 1).then(|| {
				let map_page = page.clone();
				Key::new(ctl("lesson", "plan-map-open"), KeyKind::OnRaised)
					.h(px(30.))
					.px(px(10.))
					.gap(px(6.))
					.child(PixelIcon::new(PixelGlyph::Branch).color(tokens.text.two))
					.child(Words::new("Map", Role::Key, tokens.text.one).named("lesson", "plan-map-label"))
					.on_click(move |_, window, cx| map_page.update(cx, |page, cx| page.enlarge(Enlarged::Plan, window, cx)))
					.into_any_element()
			})
		});
		let end_page = page.clone();
		let end_key = Key::new(ctl("lesson", "end-plan"), KeyKind::OnRaised)
			.h(px(30.))
			.px(px(10.))
			.disabled(busy)
			.child(Words::new("End plan", Role::Key, tokens.text.one).named("lesson", "end-plan"));
		let end_btn = if busy { end_key } else { end_key.on_click(move |_, _, cx| end_page.update(cx, LessonPage::end_plan)) };
		(label, map_btn, Some(end_btn.into_any_element()))
	};

	let lit = lit_share(at.lit, window, cx);
	let tokens = &cx.look().tokens;
	let bg = if lit > 0. { tokens.surface.raised.blend(tokens.surface.selected.opacity(lit)) } else { tokens.surface.raised };
	let dot = div().size(px(8.)).flex_none().rounded(px(2.)).bg(color);

	Some(
		h_flex()
			.id(reg("lesson:narrow-plan-bar"))
			.w_full()
			.min_w_0()
			.flex_none()
			.items_center()
			.justify_between()
			.gap(px(10.))
			.px(px(12.))
			.py(px(8.))
			.rounded(tokens.radius.raised)
			.bg(bg)
			.child(h_flex().flex_1().min_w_0().items_center().gap(px(8.)).child(dot).child(label_el))
			.child(h_flex().flex_none().items_center().gap(px(6.)).children(map_el).children(end_el))
			.test_support()
			.into_any_element(),
	)
}
