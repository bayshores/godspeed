//! Shared middle sheet for One Window Space and Home, plus the reusable `earlier_section` widget
//! shared with folderless spaces.

use std::rc::Rc;

use gpui_kit::base::Interpolate as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use crate::derive::one_window::{ContinueHero, ContinueTarget, EarlierKind, EarlierRow};
use crate::frame::{Frame, go_to};
use crate::kit::ask::quick_check::quick_check_card;
use crate::kit::ask::writing::writing_row;
use crate::kit::corner_room;
use crate::kit::ideas_card::ideas_card;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::pencil::stepped_list;
use crate::kit::scroll_edges::{EndRoom, with_edge_fades_past};
use crate::kit::sheet::sheet;
use crate::kit::space_pick::space_pick;
use crate::kit::words::{Role, TipPlace, Words};
use crate::kit::writing_row::OnPress;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel};
use crate::pages::Place;
use crate::pages::ask::AskModel;
use crate::records::space_study::Outcome;

/// Maximum readable inner column width inside the elevated middle sheet (matches chat `MEASURE`).
pub(crate) const MIDDLE_MAX_W: f32 = 668.;

/// Parameters for rendering the elevated One Window middle sheet.
pub(crate) struct MiddleSheetSpec<'a> {
	pub(crate) page: &'static str,
	/// `Some(color_index)` on a Space (draws `2 px` space accent line at bottom on dark); `None` on Home.
	pub(crate) space_color: Option<usize>,
	pub(crate) headline: SharedString,
	pub(crate) continue_hero: Option<&'a ContinueHero>,
	/// Due spaced-repetition count; renders the right-aligned `Quick check N due` plate only when > 0.
	pub(crate) due_reviews: usize,
	pub(crate) on_quick_check: Option<OnPress>,
	pub(crate) ask_model: &'a AskModel,
	/// True on Home (renders the space picker beside `Ideas`); false on Space.
	pub(crate) show_space_picker: bool,
	/// True on narrow (`< 960 px`) overview so learners can reach chats without the left rail.
	pub(crate) show_earlier: bool,
	pub(crate) earlier: &'a [EarlierRow],
	pub(crate) total_sessions: usize,
	pub(crate) earlier_expanded: bool,
	pub(crate) earlier_expanded_at: Option<Moment>,
	pub(crate) show_row_space_square: bool,
	pub(crate) on_toggle_earlier: OnPress,
	pub(crate) frame: &'a Entity<Frame>,
	pub(crate) scroll: &'a ScrollHandle,
	/// True when in the full 3-column wide layout so the sheet fills window height seamlessly.
	pub(crate) fill_height: bool,
}

/// Renders the stationary elevated middle sheet shell around `contents` (opacity animated during
/// the 110ms leave / 160ms arrive inline swap while the sheet itself stays still).
pub(crate) fn middle_sheet_frame(
	page: &'static str,
	space_color: Option<usize>,
	fill_height: bool,
	contents: AnyElement,
	opacity: f32,
	cx: &App,
) -> AnyElement {
	let base = sheet(space_color, cx)
		.id(reg(&format!("{page}:sheet")))
		.w_full()
		.flex()
		.flex_col()
		.overflow_hidden()
		.test_support();
	let wrapped = div()
		.w_full()
		.when(fill_height, |d| d.flex_1().min_h_0())
		.flex()
		.flex_col()
		.opacity(opacity)
		.child(contents);
	if fill_height {
		base.h_full().child(wrapped).into_any_element()
	} else {
		base.child(wrapped).into_any_element()
	}
}

/// Renders the default teacher/composer/Earlier interior of the elevated middle sheet.
pub(crate) fn middle_sheet_default_contents(spec: MiddleSheetSpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let spot = spec.space_color.map_or(tokens.text.two, |idx| tokens.spaces[idx % tokens.spaces.len()].spot);

	let headline_el = Words::new(spec.headline.clone(), Role::Display, tokens.text.one)
		.named(spec.page, "headline")
		.wraps();

	let quick_open = spec.ask_model.quick_check_open;
	let show_quick_btn = spec.due_reviews > 0 && !quick_open && spec.on_quick_check.is_some();
	let hero_quiet = spec.ask_model.can_send || quick_open;
	let hero_row = (spec.continue_hero.is_some() || show_quick_btn).then(|| {
		let left = spec
			.continue_hero
			.map(|hero| continue_hero_group(spec.page, hero, hero_quiet, spec.frame, spot, window, cx));
		let tokens = &cx.look().tokens;
		let right = if show_quick_btn
			&& let Some(on_qc) = &spec.on_quick_check
		{
			let on_qc = on_qc.clone();
			let due_text = format!("{} due", spec.due_reviews);
			let btn = Key::new(ctl(spec.page, "quick-check"), KeyKind::OnRaised)
				.h(px(48.))
				.px(px(16.))
				.gap(px(10.))
				.child(Words::new("Quick check", Role::Key, tokens.text.one).named(spec.page, "quick-check"))
				.child(Words::new(due_text, Role::Count, spot).named(spec.page, "quick-check-due"))
				.on_click(move |_, window, cx| on_qc(window, cx));
			Some(btn)
		} else {
			None
		};
		h_flex()
			.w_full()
			.flex_wrap()
			.items_center()
			.justify_between()
			.gap(px(16.))
			.children(left)
			.children(right)
	});

	let quick_card = quick_check_card(spec.ask_model, cx);
	let composer = one_window_composer(spec.page, spec.ask_model, spec.show_space_picker, true, window, cx);
	let earlier = spec.show_earlier.then(|| {
		earlier_section(
			EarlierSectionSpec {
				page: spec.page,
				rows: spec.earlier,
				total_sessions: spec.total_sessions,
				expanded: spec.earlier_expanded,
				expanded_at: spec.earlier_expanded_at,
				show_space_square: spec.show_row_space_square,
				spot,
				on_toggle: spec.on_toggle_earlier,
				frame: spec.frame,
			},
			window,
			cx,
		)
	}).flatten();

	// Anchor cleanly near the top to match the left Files and right Deadline columns at every
	// window height (no vertical centering void). Tighten vertical rhythm slightly while the inline
	// Quick check card is open so all sections sit comfortably inside standard 900 px windows.
	let (pad_top, gap_y) = if quick_card.is_some() { (px(20.), px(16.)) } else { (px(28.), px(22.)) };
	let corner_h = if spec.fill_height { corner_room::height(cx) } else { px(0.) };
	let inner = v_flex()
		.w_full()
		.max_w(px(MIDDLE_MAX_W))
		.mx_auto()
		.px(px(28.))
		.pt(pad_top)
		.pb(px(36.) + corner_h)
		.gap(gap_y)
		.child(headline_el)
		.children(hero_row)
		.children(quick_card)
		.child(composer)
		.children(earlier);

	if spec.fill_height {
		let sheet_bg = cx.look().tokens.surface.sheet;
		let room = EndRoom { top: px(0.), bottom: corner_h };
		let scroller = div()
			.id(reg(&format!("scroll:ow-{}-middle", spec.page)))
			.flex_1()
			.min_h_0()
			.w_full()
			.overflow_y_scroll()
			.track_scroll(spec.scroll)
			.child(inner)
			.test_support();
		with_edge_fades_past(scroller, spec.scroll, sheet_bg, room).flex_1().min_h_0().into_any_element()
	} else {
		inner.into_any_element()
	}
}

/// Renders the shared unified `AskPage` composer for One Window:
/// optional `Ideas` plate + optional space picker plate on bottom-left; Model picker + single
/// `Send` key on bottom-right.
pub(crate) fn one_window_composer(
	page: &'static str,
	ask_model: &AskModel,
	show_space_picker: bool,
	show_ideas: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let ask_idea = ask_model.ask.clone();
	let askable = ask_model.health.askable;
	let on_idea = Rc::new(move |line: SharedString, _: &mut Window, cx: &mut App| {
		if askable {
			ask_idea.update(cx, |p, cx| p.send_line(line, cx));
		}
	});
	let ideas = show_ideas.then(|| ideas_card(page, ask_model.all_ideas.clone(), on_idea, window, cx));
	let picker = (show_space_picker && !ask_model.open.is_empty()).then(|| {
		let ask = ask_model.ask.clone();
		space_pick(page, ask_model.space.as_ref(), &ask_model.open, move |sp, _, cx| ask.update(cx, |p, cx| p.choose_space(sp, cx)), window, cx)
	});
	let leading = match (ideas, picker) {
		(Some(a), Some(b)) => Some(h_flex().items_center().gap(px(8.)).child(a).child(b).into_any_element()),
		(Some(only), None) | (None, Some(only)) => Some(only),
		(None, None) => None,
	};
	let row = writing_row(ask_model, leading, window, cx);
	match crate::look::quiet::setup_foot(ask_model, window, cx) {
		Some(setup) => v_flex().w_full().gap(px(10.)).child(setup).child(row).into_any_element(),
		None => row,
	}
}

/// Primary `Continue` / `Study` key shared by Space (`48 px` hero) and Home (`small` resume strip).
/// Quiets smoothly in `110 ms` from bright space (or neutral main) fill to `KeyKind::OnRaised` while
/// `quiet` is true so `Send` or inline `Quick check` remains the sole bright key.
pub(crate) fn continue_action_key(
	(page, thing, label): (&'static str, &'static str, &'static str),
	space_color: Option<usize>,
	quiet: bool,
	compact: bool,
	window: &mut Window,
	cx: &mut App,
) -> Key {
	let mv = cx.look().moves.hover.enter;
	let quiet_t = window.with_element_namespace(ctl(page, thing), |window| {
		motion::to("quiet", if quiet { 1. } else { 0. }, mv, Travel::Tone, window, cx)
	});
	let tokens = &cx.look().tokens;
	let size_key = |key: Key| if compact { key.small().px(px(12.)) } else { key.h(px(48.)).px(px(28.)) };
	if quiet && quiet_t >= 0.99 {
		let role = if compact { Role::Key } else { Role::Section };
		return size_key(Key::new(ctl(page, thing), KeyKind::OnRaised))
			.aria_label(label)
			.child(Words::new(label, role, tokens.text.one).named(page, thing));
	}
	let (bright_fill, bright_ink) = match space_color {
		Some(idx) => (tokens.spaces[idx % tokens.spaces.len()].fill, tokens.text.on_space),
		None => (tokens.keys.main.rest, tokens.text.on_main),
	};
	let quiet_fill = tokens.surface.sheet.blend(tokens.keys.on_raised.face.rest);
	let fill = bright_fill.interpolate(&quiet_fill, quiet_t);
	let ink = bright_ink.interpolate(&tokens.text.one, quiet_t);
	let role = if compact {
		if quiet_t < 0.5 { Role::MainKey } else { Role::Key }
	} else {
		Role::Section
	};
	let words = Words::new(label, role, ink).named(page, thing);
	let words = if compact { words } else { words.medium() };
	size_key(Key::new(ctl(page, thing), KeyKind::Main))
		.fill(fill)
		.aria_label(label)
		.child(words)
}

fn continue_hero_group(
	page: &'static str,
	hero: &ContinueHero,
	quiet: bool,
	frame: &Entity<Frame>,
	spot: Hsla,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let f = frame.clone();
	let target = hero.target.clone();
	let btn = continue_action_key((page, "continue", hero.button_label), Some(hero.space_color), quiet, false, window, cx).on_click(move |_, _, cx| {
		run_continue_target(&f, &target, cx);
	});
	let tokens = &cx.look().tokens;

	let title_el = Words::new(hero.title.clone(), Role::Ui, tokens.text.one).named(page, "continue-title").clamped(2);
	let progress_line = hero.blocks.filter(|b| b.total > 0).map(|blocks| {
		let label = format!("{} of {}", blocks.done, blocks.total);
		h_flex()
			.items_center()
			.gap(px(8.))
			.child(step_squares(blocks.done, blocks.total, cx))
			.child(Words::new(label, Role::Count, spot).named(page, "continue-steps"))
	});

	let text_stack = v_flex().flex_1().min_w_0().gap(px(6.)).child(title_el).children(progress_line);
	let meta = h_flex()
		.flex_1()
		.min_w_0()
		.items_start()
		.gap(px(10.))
		.children(hero.show_space_square.then(|| div().pt(px(7.)).flex_none().child(square(hero.space_color, cx))))
		.child(text_stack);
	h_flex().flex_1().min_w(px(260.)).items_center().justify_between().gap(px(16.)).child(meta).child(btn).into_any_element()
}

fn run_continue_target(frame: &Entity<Frame>, target: &ContinueTarget, cx: &mut App) {
	match target {
		ContinueTarget::Lesson { chat_id } => {
			let id = chat_id.clone();
			frame.update(cx, |f, cx| f.go(Place::SavedLesson(id), cx));
		}
		ContinueTarget::Deadline { space_id, deadline_id, homework } => {
			let (sp, dl, hw) = (space_id.clone(), deadline_id.clone(), *homework);
			frame.update(cx, |f, cx| f.start_deadline_lesson(sp, dl, hw, cx));
		}
		ContinueTarget::Topic { space_id, topic_id } => {
			let (sp, tid) = (space_id.clone(), topic_id.clone());
			frame.update(cx, |f, cx| f.start_topics_lesson(Some(sp), vec![tid], cx));
		}
		ContinueTarget::PathTopic { space_id, topic_id } => {
			let (sp, tid) = (space_id.clone(), topic_id.clone());
			frame.update(cx, |f, cx| f.start_path_lesson(sp, tid, cx));
		}
	}
}

/// Parameters for the reusable `Earlier` sessions section.
pub(crate) struct EarlierSectionSpec<'a> {
	pub(crate) page: &'static str,
	pub(crate) rows: &'a [EarlierRow],
	pub(crate) total_sessions: usize,
	pub(crate) expanded: bool,
	pub(crate) expanded_at: Option<Moment>,
	pub(crate) show_space_square: bool,
	pub(crate) spot: Hsla,
	pub(crate) on_toggle: OnPress,
	pub(crate) frame: &'a Entity<Frame>,
}

/// Renders the `Earlier` sessions header + `"All N sessions"` plate button + session rows with
/// `stepped_list` reveal when expanding and `glide` container height smoothing.
pub(crate) fn earlier_section(spec: EarlierSectionSpec<'_>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if spec.rows.is_empty() && spec.total_sessions == 0 {
		return None;
	}
	let tokens = &cx.look().tokens;
	let show_toggle = spec.total_sessions > spec.rows.len() || spec.expanded;
	let toggle_btn = show_toggle.then(|| {
		let label: SharedString = if spec.expanded {
			"Show fewer".into()
		} else {
			format!("All {} sessions", spec.total_sessions).into()
		};
		let on_toggle = spec.on_toggle.clone();
		Key::new(ctl(spec.page, "all-sessions"), KeyKind::OnRaised)
			.small()
			.px(px(12.))
			.child(Words::new(label, Role::Key, tokens.text.one).named(spec.page, "all-sessions"))
			.on_click(move |_, window, cx| on_toggle(window, cx))
	});

	let head = h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(Words::new("Earlier", Role::Ui, tokens.text.two).named(spec.page, "earlier-head"))
		.children(toggle_btn);

	let row_els: Vec<AnyElement> = spec
		.rows
		.iter()
		.map(|row| earlier_row(spec.page, row, spec.show_space_square, spec.spot, spec.frame, window, cx))
		.collect();

	let animated_rows = if spec.expanded && spec.expanded_at.is_some() {
		stepped_list(spec.expanded_at, row_els, window, cx)
	} else {
		row_els
	};

	let list = glide(
		&format!("{}:earlier-list", spec.page),
		v_flex().w_full().gap(px(2.)).children(animated_rows),
		window,
		cx,
	);

	Some(
		v_flex()
			.id(reg(&format!("{}:earlier", spec.page)))
			.w_full()
			.pt(px(6.))
			.gap(px(10.))
			.child(head)
			.child(list)
			.test_support()
			.into_any_element(),
	)
}

fn earlier_row(
	page: &'static str,
	row: &EarlierRow,
	show_space_square: bool,
	spot: Hsla,
	frame: &Entity<Frame>,
	window: &mut Window,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let row_spot = row
		.color_index
		.map_or(spot, |idx| tokens.spaces[idx % tokens.spaces.len()].spot);
	let target = Place::SavedLesson(row.id.clone());
	let sq = show_space_square.then(|| match row.color_index {
		Some(idx) => square(idx, cx).into_any_element(),
		None => div().size(px(10.)).flex_none().rounded(tokens.radius.square).bg(tokens.surface.border).into_any_element(),
	});

	// Scale the tabular date column with `Role::Count` size so "Yesterday" keeps clean breathing
	// room beside the answer squares at 100%, 125%, and 150% text zoom.
	let date_w = px((f32::from(tokens.type_.count.size) * 7.2).round().max(84.));
	let suffix: AnyElement = match &row.kind {
		EarlierKind::InProgress { done, total } => h_flex()
			.flex_none()
			.items_center()
			.gap(px(12.))
			.child(step_squares(*done, *total, cx))
			.child(
				div()
					.w(date_w)
					.flex_none()
					.flex()
					.justify_end()
					.child(Words::new(format!("{done} of {total}"), Role::Count, if show_space_square { tokens.text.two } else { row_spot }).named(page, &format!("er-meta-{}", row.id))),
			)
			.into_any_element(),
		EarlierKind::Finished { answers, day } => h_flex()
			.flex_none()
			.items_center()
			.gap(px(12.))
			.children((!answers.is_empty()).then(|| answer_squares(answers, cx)))
			.child(
				div()
					.w(date_w)
					.flex_none()
					.flex()
					.justify_end()
					.child(Words::new(day.clone(), Role::Count, tokens.text.two).named(page, &format!("er-meta-{}", row.id))),
			)
			.into_any_element(),
	};

	Key::new(ctl(page, &format!("session-{}", row.id)), KeyKind::Flat)
		.row_accent(row_spot)
		.cut_tip(row.title.clone(), format!("{page}:er-{}", row.id), TipPlace::AboveWithin)
		.w_full()
		.min_w_0()
		.min_h(px(36.))
		.px(px(6.))
		.py(px(6.))
		.gap(px(12.))
		.justify_between()
		.child(
			h_flex()
				.flex_1()
				.min_w_0()
				.items_center()
				.gap(px(10.))
				.children(sq)
				.child(div().flex_1().min_w_0().flex().child(Words::new(row.title.clone(), Role::Ui, tokens.text.one).named(page, &format!("er-{}", row.id)).cut().publish_cut())),
		)
		.child(suffix)
		.on_click(go_to(frame, target, window))
		.into_any_element()
}

/// Compact `8 px` rounded squares showing in-progress steps (done in ink, remaining dim).
pub(crate) fn step_squares(done: u32, total: u32, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let count = total.min(10);
	h_flex()
		.flex_none()
		.items_center()
		.gap(px(3.))
		.children((0..count).map(|i| {
			let fill = if i < done { tokens.text.one } else { tokens.surface.border };
			div().size(px(8.)).flex_none().rounded(px(2.)).bg(fill)
		}))
		.into_any_element()
}

/// Compact `8 px` rounded squares showing graded answer outcomes (newest up to 10).
fn answer_squares(answers: &[Outcome], cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let start = answers.len().saturating_sub(10);
	h_flex()
		.flex_none()
		.items_center()
		.gap(px(3.))
		.children(answers[start..].iter().map(|outcome| {
			let fill = match outcome {
				Outcome::Right => tokens.status.right,
				Outcome::Hinted => tokens.status.soon,
				Outcome::Wrong => tokens.status.wrong,
				Outcome::DontKnow => tokens.surface.border,
			};
			div().size(px(8.)).flex_none().rounded(px(2.)).bg(fill)
		}))
		.into_any_element()
}
