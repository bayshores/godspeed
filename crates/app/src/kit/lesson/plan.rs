//! Compact one-line plan bar pinned over the chat stream of a chat with no right column, while a
//! problem is open or a plan or homework problem list is active, plus shared `PlanAt` metadata for `plan_map`.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, SharedString, TestSupportExt as _, Window, div, px};

use crate::kit::figure_sheet::figure_key;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::lesson::plan_map::plan_map_key;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::tint;
use crate::motion::Travel;
use crate::motion::moment::Moment;
use crate::pages::lesson::{Enlarged, LessonPage};
use crate::records::lesson_sheets::{OpenProblem, ProblemListItem, next_problem, problem_title};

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
	/// A lesson with a problem list shows its problems, in order, in place of steps.
	pub(crate) problems: Option<&'a [ProblemListItem]>,
	/// The problem open now, listed or not.
	pub(crate) open_problem: Option<&'a OpenProblem>,
}

/// How lit the step marked done last is, 0 to 1: in, held, then out.
fn lit_share(lit: Option<(usize, Moment)>, window: &mut Window, cx: &App) -> f32 {
	let Some((_, moment)) = lit else { return 0. };
	let moves = cx.look().moves.lesson;
	let into = moment.at(moves.lit_in, Duration::ZERO, Travel::Tone, window, cx);
	let out = moment.at(moves.lit_out, moves.lit_in.length + moves.lit_held, Travel::Tone, window, cx);
	(into * (1. - out)).clamp(0., 1.)
}

/// Compact one-line plan bar for a chat with no right column: the open problem with Open, which
/// shows it whole over the chat, and Map and End plan while a plan runs; else the problem list's next
/// problem; else `Step N of M`, the current step's title (separated by space, no dot dividers),
/// `Map`, and `End plan`.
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
	let problem_line = |number: Option<&str>, title: Option<SharedString>| {
		let count = number.map_or_else(|| "Problem".to_owned(), problem_title);
		h_flex()
			.flex_1()
			.min_w_0()
			.items_center()
			.gap(px(8.))
			.child(div().flex_none().child(Words::new(count, Role::Count, tokens.text.two).named("lesson", "plan-count")))
			.children(title.map(|title| div().flex_1().min_w_0().flex().child(Words::new(title, Role::Ui, tokens.text.one).named("lesson", "plan-current").cut())))
			.into_any_element()
	};
	// A running plan keeps its Map and End plan in reach, also while a problem is open.
	let map_key = || {
		let running = plan_running && !at.steps.is_empty();
		running.then(|| plan_map_key(page, at, cx)).flatten().or_else(|| {
			(running && at.steps.len() > 1).then(|| {
				let map_page = page.clone();
				Key::new(ctl("lesson", "plan-map-open"), KeyKind::Tile)
					.h(tokens.size.key)
					.px(px(10.))
					.gap(px(6.))
					.child(PixelIcon::new(PixelGlyph::Branch).color(tokens.text.two))
					.child(Words::new("Map", Role::Key, tokens.text.one).named("lesson", "plan-map-label"))
					.on_click(move |_, window, cx| map_page.update(cx, |page, cx| page.enlarge(Enlarged::Plan, window, cx)))
					.into_any_element()
			})
		})
	};
	// A running plan keeps End plan in reach, also while a problem is open.
	let end_plan = || {
		(plan_running && !at.steps.is_empty()).then(|| {
			let end_page = page.clone();
			let end_key = Key::new(ctl("lesson", "end-plan"), KeyKind::Tile)
				.h(tokens.size.key)
				.px(px(10.))
				.disabled(busy)
				.child(Words::new("End plan", Role::Key, tokens.text.one).named("lesson", "end-plan"));
			if busy { end_key } else { end_key.on_click(move |_, _, cx| end_page.update(cx, LessonPage::end_plan)) }.into_any_element()
		})
	};
	let (label_el, map_el, end_el): (AnyElement, Option<AnyElement>, Option<AnyElement>) = if let Some(problem) = at.open_problem {
		let number = problem.number.as_deref();
		let listed = at.problems.and_then(|problems| problems.iter().find(|p| Some(p.number.as_ref()) == number));
		let title = listed.filter(|p| p.title != p.number).map(|p| p.title.clone());
		let open_page = page.clone();
		let open = figure_key("lesson", "problem-open", IconName::Maximize, "Open", tokens.text.two).on_click(move |_, window, cx| open_page.update(cx, |page, cx| page.enlarge(Enlarged::Problem, window, cx)));
		let keys = h_flex().flex_none().items_center().gap(px(8.)).child(open).children(map_key()).into_any_element();
		(problem_line(number, title), Some(keys), end_plan())
	} else if let Some(problems) = at.problems {
		if problems.is_empty() {
			return None;
		}
		let line = match next_problem(problems) {
			Some(p) => problem_line(Some(&p.number), (p.title != p.number).then(|| p.title.clone())),
			None => {
				let done = problems.iter().filter(|p| p.done).count();
				Words::new(format!("{done} of {} done", problems.len()), Role::Count, tokens.text.two).named("lesson", "plan-count").into_any_element()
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
		(label, map_key(), end_plan())
	};

	let lit = lit_share(at.lit, window, cx);
	let tokens = &cx.look().tokens;
	let bg = tint::mix(tokens.surface.raised, tokens.surface.selected, lit);
	let dot = div().size(px(8.)).flex_none().rounded(tokens.radius.square).bg(color);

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
