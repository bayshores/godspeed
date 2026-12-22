//! Compact one-line plan bar pinned over the chat stream of a chat with no right column, while a
//! problem is open or a plan or homework problem list is active, plus shared `PlanAt` metadata for `plan_map`.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, SharedString, TestSupportExt as _, Window, div, px};

use crate::derive::plan_window::step_shown;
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

/// Where the plan is: its steps, links for its map, which are done, current step, and any lit moment.
#[derive(Clone, Copy)]
pub(crate) struct PlanAt<'a> {
	pub(crate) steps: &'a [SharedString],
	/// The plan's links between steps, for its map.
	pub(crate) links: &'a [(usize, usize)],
	/// Whether each step is done.
	pub(crate) visited: &'a [bool],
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

/// A key of the plan bar: Open, Map or Plan map, which stand side by side and so share one look.
pub(super) fn plan_bar_key(thing: &str, icon: impl IntoElement, words: &'static str, words_name: &str, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl("lesson", thing), KeyKind::Tile)
		.aria_label(words)
		.h(tokens.size.key)
		.px(px(12.))
		.gap(px(6.))
		.child(icon)
		.child(Words::new(words, Role::Key, tokens.text.one).named("lesson", words_name))
}

/// Compact one-line plan bar for a chat with no right column: the open problem with Open, which
/// shows it whole over the chat, and Map while a plan runs; else the problem list's next problem;
/// else `Step N of M`, that step's title (separated by space, no dot dividers), and `Map`. Once
/// all is done it says so, with no lit dot.
pub(crate) fn narrow_plan_bar(
	page: &Entity<LessonPage>,
	at: PlanAt<'_>,
	plan_running: bool,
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
	// A running plan keeps its Map in reach, also while a problem is open.
	let map_key = || {
		let running = plan_running && !at.steps.is_empty();
		running.then(|| plan_map_key(page, at, cx)).flatten().or_else(|| {
			(running && at.steps.len() > 1).then(|| {
				let map_page = page.clone();
				plan_bar_key("plan-map-open", PixelIcon::new(PixelGlyph::Branch).color(tokens.text.two), "Map", "plan-map-label", cx)
					.on_click(move |_, window, cx| map_page.update(cx, |page, cx| page.enlarge(Enlarged::Plan, window, cx)))
					.into_any_element()
			})
		})
	};
	let mut all_done = false;
	let (label_el, map_el): (AnyElement, Option<AnyElement>) = if let Some(problem) = at.open_problem {
		let number = problem.number.as_deref();
		let listed = at.problems.and_then(|problems| problems.iter().find(|p| Some(p.number.as_ref()) == number));
		let title = listed.filter(|p| p.title != p.number).map(|p| p.title.clone());
		let open_page = page.clone();
		let icon = Icon::new(IconName::Maximize).size(px(13.)).text_color(tokens.text.two);
		let open = plan_bar_key("problem-open", icon, "Open", "problem-open", cx).on_click(move |_, window, cx| open_page.update(cx, |page, cx| page.enlarge(Enlarged::Problem, window, cx)));
		let keys = h_flex().flex_none().items_center().gap(px(8.)).child(open).children(map_key()).into_any_element();
		(problem_line(number, title), Some(keys))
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
		(line, None)
	} else {
		if !plan_running || at.steps.is_empty() {
			return None;
		}
		let total = at.steps.len();
		let shown = step_shown(at.current, (0..total).map(|step| at.visited.get(step).copied().unwrap_or(false)));
		all_done = shown.is_none();
		let count = shown.map_or_else(|| format!("{total} of {total} done"), |step| format!("Step {} of {total}", step + 1));
		let count = Words::new(count, Role::Count, tokens.text.two).named("lesson", "plan-count");
		let title = shown.and_then(|step| at.steps.get(step)).map(|name| {
			div().flex_1().min_w_0().flex().child(Words::new(name.clone(), Role::Ui, tokens.text.one).named("lesson", "plan-current").cut())
		});
		let label = h_flex().flex_1().min_w_0().items_center().gap(px(8.)).child(div().flex_none().child(count)).children(title).into_any_element();
		(label, map_key())
	};

	let lit = lit_share(at.lit, window, cx);
	let tokens = &cx.look().tokens;
	let bg = tint::mix(tokens.surface.raised, tokens.surface.selected, lit);
	let dot = (!all_done).then(|| div().size(px(8.)).flex_none().rounded(tokens.radius.square).bg(color));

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
			.child(h_flex().flex_1().min_w_0().items_center().gap(px(8.)).children(dot).child(label_el))
			.children(map_el.map(|el| h_flex().flex_none().items_center().gap(px(6.)).child(el)))
			.test_support()
			.into_any_element(),
	)
}
