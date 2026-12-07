//! Shared right column (`336 px` wide) for One Window Space and Home:
//! 1. Teacher's question card at the very top when a gap exists (warm tint,
//!    gliding open/closed while cards below glide smoothly).
//! 2. Featured next deadline card (full-width space-colored top banner `3 days`, `28 px` title,
//!    single supporting line `Tuesday` + readiness squares + `65% ready`, `2 px` bottom accent).
//! 3. Later deadlines list (`late` tag when overdue, space square on Home) + `+ Add a deadline` plate.
//! 4. `Made` section (cheat sheets, mocks, Obsidian/Notes — hidden when empty).

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, FontWeight, Hsla, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px, white};
use gs_core::spaces::space_gaps::Gap;

use crate::derive::one_window::{FeaturedDeadline, LaterDeadline, MadeItem, MadeKind};
use crate::frame::{Frame, go_to};
use crate::kit::corner_room;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::meters::status_color;
use crate::kit::pixel;
use crate::kit::scroll_edges::{EndRoom, with_edge_fades_past};
use crate::kit::words::{Role, Words};
use crate::kit::writing_row::OnPress;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide_open;
use crate::pages::{Place, SpacePage};

/// Gap question card data when the teacher has a question for the learner on this screen.
#[derive(Clone)]
pub(crate) struct RightGapData {
	pub(crate) gap: Gap,
	pub(crate) space_name: SharedString,
	pub(crate) space_color: usize,
	pub(crate) teacher: SharedString,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
}

/// One action row rendered at the foot of `Made` on a Space (same row look as `Made` items).
pub(crate) struct MadeFooterAction {
	pub(crate) thing: &'static str,
	pub(crate) icon: IconName,
	pub(crate) label: &'static str,
	pub(crate) selected: bool,
	pub(crate) on_click: OnPress,
}

/// Parameters for rendering the shared One Window right column.
pub(crate) struct RightColumnSpec<'a> {
	pub(crate) page: &'static str,
	/// Active space color on Space (`Some`), or `None` on Home (shows space squares on later rows).
	pub(crate) space_color: Option<usize>,
	pub(crate) gap: Option<&'a RightGapData>,
	pub(crate) featured_deadline: Option<&'a FeaturedDeadline>,
	pub(crate) later_deadlines: &'a [LaterDeadline],
	/// Pre-built `+ Add a deadline` tonal plate key (space-direct or multi-space menu).
	pub(crate) add_deadline_btn: Option<AnyElement>,
	pub(crate) made: &'a [MadeItem],
	/// Currently opened inline cheat sheet's deadline key (lights its row in `Made`).
	pub(crate) selected_sheet_id: Option<&'a str>,
	/// Action rows placed at the foot of `Made` (whole-space `Take a mock` and `Cheat sheet`).
	pub(crate) made_actions: Vec<MadeFooterAction>,
	pub(crate) frame: &'a Entity<Frame>,
	pub(crate) scroll: &'a ScrollHandle,
	pub(crate) scrollable: bool,
	/// Single-column stacked layout (`< 760 px`): puts the countdown tile on the left of the
	/// featured deadline card instead of a top banner.
	pub(crate) horizontal_featured: bool,
}

/// Renders the One Window right column.
pub(crate) fn right_column(spec: RightColumnSpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let show_space_square = spec.space_color.is_none();
	let spot = spec.space_color.map_or(tokens.text.two, |idx| tokens.spaces[idx % tokens.spaces.len()].spot);

	let has_below = spec.featured_deadline.is_some()
		|| !spec.later_deadlines.is_empty()
		|| spec.add_deadline_btn.is_some()
		|| !spec.made.is_empty()
		|| !spec.made_actions.is_empty();

	let gap_el = {
		let card = spec
			.gap
			.map(|g| {
				div()
					.w_full()
					.when(has_below, |d| d.pb(px(16.)))
					.child(teacher_question_card(spec.page, g, spec.frame, cx))
					.into_any_element()
			})
			.unwrap_or_else(|| div().into_any_element());
		glide_open(&format!("ow-{}-gap", spec.page), spec.gap.is_some(), card, window, cx)
	};

	let featured = spec.featured_deadline.map(|dl| featured_deadline_card(spec.page, dl, spec.horizontal_featured, spec.frame, window, cx));

	let later = (!spec.later_deadlines.is_empty()).then(|| {
		let rows: Vec<AnyElement> = spec
			.later_deadlines
			.iter()
			.map(|dl| later_deadline_row(spec.page, dl, show_space_square, spec.frame, window, cx))
			.collect();
		v_flex().w_full().gap(px(2.)).children(rows)
	});

	let add_row = spec.add_deadline_btn.map(|btn| h_flex().w_full().child(btn));

	let made_el = (!spec.made.is_empty() || !spec.made_actions.is_empty())
		.then(|| made_section(spec.page, (spec.made, spec.selected_sheet_id, spec.made_actions), spot, spec.frame, window, cx));

	let rest = has_below.then(|| {
		v_flex()
			.w_full()
			.gap(px(16.))
			.children(featured)
			.children(later)
			.children(add_row)
			.children(made_el)
	});

	let corner_h = if spec.scrollable { corner_room::height(cx) } else { px(0.) };
	let body = v_flex()
		.w_full()
		.pb(px(24.) + corner_h)
		.child(gap_el)
		.children(rest);

	if spec.scrollable {
		let page_bg = cx.look().tokens.surface.page;
		let room = EndRoom { top: px(0.), bottom: corner_h };
		let scroller = div()
			.id(reg(&format!("scroll:ow-{}-right", spec.page)))
			.size_full()
			.overflow_y_scroll()
			.track_scroll(spec.scroll)
			.child(body)
			.test_support();
		with_edge_fades_past(scroller, spec.scroll, page_bg, room).size_full().into_any_element()
	} else {
		body.into_any_element()
	}
}

/// Teacher's question card: warm tonal surface with title,
/// body line, and two filled tonal plate buttons (`Ask <teacher>` and wave-off answer).
fn teacher_question_card(page: &'static str, data: &RightGapData, frame: &Entity<Frame>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let warm_bg = tokens.surface.highlight.blend(tokens.surface.sheet.opacity(0.62));
	let head = Words::new(data.gap.title.clone(), Role::Section, tokens.text.one).named(page, "gap-title").wraps();
	let line = Words::new(data.gap.line.clone(), Role::Ui, tokens.text.two).named(page, "gap-line").wraps();
	let error = data.error.clone().map(|err| Words::new(err, Role::Ui, tokens.status.wrong).named(page, "gap-error").wraps());

	let primary_btn = if data.gap.close {
		let (f, key, sp_id, sp_name, color) = (
			frame.clone(),
			SharedString::from(data.gap.key.clone()),
			SharedString::from(data.gap.space_id.clone()),
			data.space_name.clone(),
			data.space_color,
		);
		let mut k = Key::new(ctl(page, "gap-primary"), KeyKind::OnRaised)
			.h(tokens.size.key)
			.px(px(14.))
			.disabled(data.busy)
			.child(Words::new("Close space", Role::Key, tokens.text.one).named(page, "gap-primary"));
		if !data.busy {
			k = k.on_click(move |_, _, cx| f.update(cx, |frame, cx| frame.close_space_from_gap(key.clone(), sp_id.clone(), sp_name.clone(), color, cx)));
		}
		k
	} else {
		let (f, key, sp_name) = (frame.clone(), SharedString::from(data.gap.key.clone()), data.space_name.clone());
		let label = format!("Ask {}", data.teacher);
		let mut k = Key::new(ctl(page, "gap-primary"), KeyKind::OnRaised)
			.h(tokens.size.key)
			.px(px(14.))
			.disabled(data.busy)
			.child(Words::new(label, Role::Key, tokens.text.one).named(page, "gap-primary"));
		if !data.busy {
			k = k.on_click(move |_, _, cx| f.update(cx, |frame, cx| frame.ask_gap_update(key.clone(), sp_name.clone(), cx)));
		}
		k
	};

	let wave_btn = {
		let (f, sp_id, key) = (
			frame.clone(),
			SharedString::from(data.gap.space_id.clone()),
			SharedString::from(data.gap.key.clone()),
		);
		let mut k = Key::new(ctl(page, "gap-wave"), KeyKind::OnRaised)
			.h(tokens.size.key)
			.px(px(14.))
			.disabled(data.busy)
			.child(Words::new(data.gap.answer.clone(), Role::Key, tokens.text.one).named(page, "gap-wave"));
		if !data.busy {
			k = k.on_click(move |_, _, cx| f.update(cx, |frame, cx| frame.answer_gap(sp_id.clone(), key.clone(), cx)));
		}
		k
	};

	let actions = h_flex().w_full().flex_wrap().items_center().gap(px(8.)).pt(px(4.)).child(primary_btn).child(wave_btn);

	v_flex()
		.id(reg(&format!("{page}:teacher-gap")))
		.w_full()
		.p(px(18.))
		.gap(px(8.))
		.rounded(tokens.radius.raised)
		.bg(warm_bg)
		.child(head)
		.child(line)
		.children(error)
		.child(actions)
		.test_support()
		.into_any_element()
}

/// Featured next deadline card: full-width space-colored top banner (`3 days`) in multi-column
/// layouts, or a left-side square countdown block when stacked in a single narrow column (`< 760 px`).
fn featured_deadline_card(page: &'static str, dl: &FeaturedDeadline, horizontal: bool, frame: &Entity<Frame>, window: &mut Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let space_fill = tokens.spaces[dl.color_index % tokens.spaces.len()].fill;
	let on_space = tokens.text.on_space;

	let num_el = div()
		.id(ElementId::Name(format!("txt:{page}:feat-dl-num").into()))
		.font_family(tokens.fonts.pixel)
		.text_size(tokens.type_.display.size)
		.line_height(tokens.type_.display.line)
		.font_weight(FontWeight::MEDIUM)
		.text_color(on_space)
		.whitespace_nowrap()
		.child(dl.count_num.clone())
		.test_support();
	let unit_el = (!dl.count_unit.is_empty()).then(|| Words::new(dl.count_unit.clone(), Role::Ui, on_space).named(page, "feat-dl-unit"));

	let title = Words::new(dl.title.clone(), Role::Display, tokens.text.one).named(page, "feat-dl-title").wraps();

	let squares = (!dl.statuses.is_empty()).then(|| {
		h_flex()
			.flex_none()
			.items_center()
			.gap(px(3.))
			.children(dl.statuses.iter().take(6).map(|status| {
				div().size(px(10.)).flex_none().rounded(px(2.)).bg(status_color(*status, cx))
			}))
	});
	let ready = dl.ready_label.as_ref().map(|r| Words::new(r.clone(), Role::Ui, tokens.text.one).named(page, "feat-dl-ready"));
	let support = h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(10.))
		.child(Words::new(dl.day_label.clone(), Role::Ui, tokens.text.two).named(page, "feat-dl-day"))
		.children(squares)
		.children(ready);

	let (sheet_fill, accent, raised_radius, is_light) = (
		tokens.surface.sheet,
		(!tokens.is_light).then(|| tokens.sheet_lip_for(Some(dl.color_index))),
		tokens.radius.raised,
		tokens.is_light,
	);
	Key::new(ctl(page, "featured-deadline"), KeyKind::Flat)
		.w_full()
		.corner(raised_radius)
		.p(px(0.))
		.content_with_wash(move |wash, _| {
			let banner_bg = space_fill.blend(white().opacity(0.16 * wash));
			let card_bg = sheet_fill.blend(white().opacity((if is_light { 0.24 } else { 0.06 }) * wash));
			let base = div().relative().w_full().overflow_hidden().child(pixel::sheet_backdrop(card_bg, accent));
			if horizontal {
				let tile = v_flex()
					.flex_none()
					.w(px(96.))
					.min_h(px(92.))
					.px(px(10.))
					.py(px(14.))
					.rounded_tl(raised_radius)
					.rounded_bl(raised_radius)
					.bg(banner_bg)
					.items_center()
					.justify_center()
					.gap(px(2.))
					.child(num_el)
					.children(unit_el);
				let body = v_flex().flex_1().min_w_0().px(px(20.)).py(px(16.)).justify_center().gap(px(8.)).child(title).child(support);
				base.flex().flex_row().items_stretch().child(tile).child(body).into_any_element()
			} else {
				let banner = h_flex()
					.w_full()
					.min_h(px(48.))
					.px(px(16.))
					.py(px(8.))
					.rounded_tl(raised_radius)
					.rounded_tr(raised_radius)
					.bg(banner_bg)
					.items_baseline()
					.justify_center()
					.gap(px(6.))
					.child(num_el)
					.children(unit_el);
				let body = v_flex().w_full().px(px(20.)).pt(px(16.)).pb(px(18.)).gap(px(8.)).child(title).child(support);
				base.flex().flex_col().child(banner).child(body).into_any_element()
			}
		})
		.on_click(go_to(frame, Place::Deadline(dl.id.clone()), window))
		.into_any_element()
}

fn later_deadline_row(
	page: &'static str,
	dl: &LaterDeadline,
	show_space_square: bool,
	frame: &Entity<Frame>,
	window: &mut Window,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let spot = tokens.spaces[dl.color_index % tokens.spaces.len()].spot;
	let date_color = if show_space_square { tokens.text.two } else { spot };
	let late_chip = dl.late.then(|| {
		div()
			.flex_none()
			.h(px(22.))
			.px(px(8.))
			.rounded(px(4.))
			.bg(tokens.status.wrong_wash)
			.flex()
			.items_center()
			.child(Words::new("late", Role::Small, tokens.status.wrong).named(page, &format!("dl-late-{}", dl.id)))
	});

	Key::new(ctl(page, &format!("deadline-{}", dl.id)), KeyKind::Flat)
		.row_accent(spot)
		.w_full()
		.min_w_0()
		.min_h(px(36.))
		.px(px(6.))
		.py(px(6.))
		.gap(px(10.))
		.justify_between()
		.child(
			h_flex()
				.flex_1()
				.min_w_0()
				.items_center()
				.gap(px(10.))
				.children(show_space_square.then(|| square(dl.color_index, cx)))
				.child(div().flex_1().min_w_0().child(Words::new(dl.title.clone(), Role::Ui, tokens.text.one).named(page, &format!("dl-{}", dl.id)).wraps())),
		)
		.child(
			h_flex()
				.flex_none()
				.items_center()
				.gap(px(8.))
				.children(late_chip)
				.child(Words::new(dl.date_label.clone(), Role::Count, date_color).named(page, &format!("dl-date-{}", dl.id))),
		)
		.on_click(go_to(frame, Place::Deadline(dl.id.clone()), window))
		.into_any_element()
}

fn made_section(
	page: &'static str,
	(items, selected_sheet_id, actions): (&[MadeItem], Option<&str>, Vec<MadeFooterAction>),
	spot: Hsla,
	frame: &Entity<Frame>,
	window: &mut Window,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let has_items = !items.is_empty();
	let item_rows: Vec<AnyElement> = items.iter().map(|item| made_row(page, item, selected_sheet_id, spot, frame, window, cx)).collect();
	let action_plates: Vec<AnyElement> = actions.into_iter().map(|action| made_footer_plate(page, action, cx)).collect();
	let items_group = has_items.then(|| v_flex().w_full().gap(px(2.)).children(item_rows));
	// Filled tonal plates for creation actions, separated cleanly beneath any created items.
	let actions_group = (!action_plates.is_empty()).then(|| {
		h_flex()
			.w_full()
			.flex_wrap()
			.items_center()
			.when(has_items, |d| d.pt(px(8.)))
			.gap(px(8.))
			.children(action_plates)
	});
	v_flex()
		.id(reg(&format!("{page}:made")))
		.w_full()
		.when(has_items, |d| d.pt(px(8.)))
		.gap(px(8.))
		.children(has_items.then(|| Words::new("Made", Role::Ui, tokens.text.two).named(page, "made-head")))
		.children(items_group)
		.children(actions_group)
		.test_support()
		.into_any_element()
}

fn made_footer_plate(page: &'static str, action: MadeFooterAction, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let on_click = action.on_click;
	Key::new(ctl(page, action.thing), KeyKind::Plain)
		.selected(action.selected)
		.h(tokens.size.key)
		.px(px(12.))
		.gap(px(8.))
		.child(Icon::new(action.icon).size(px(14.)).text_color(tokens.text.two))
		.child(Words::new(action.label, Role::Key, tokens.text.one).named(page, action.thing))
		.on_click(move |_, window, cx| on_click(window, cx))
		.into_any_element()
}

fn made_row(
	page: &'static str,
	item: &MadeItem,
	selected_sheet_id: Option<&str>,
	spot: Hsla,
	frame: &Entity<Frame>,
	window: &mut Window,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let icon_name = match &item.kind {
		MadeKind::CheatSheet { .. } => IconName::FileText,
		MadeKind::Mock { .. } => IconName::CalendarClock,
		MadeKind::Note { .. } => IconName::Pencil,
	};
	let selected = matches!(&item.kind, MadeKind::CheatSheet { deadline_id, .. } if selected_sheet_id == Some(deadline_id.as_ref()));
	let mut key = Key::new(ctl(page, &format!("made-{}", item.id)), KeyKind::Flat)
		.selected(selected)
		.row_accent(spot)
		.w_full()
		.min_w_0()
		.min_h(px(34.))
		.px(px(6.))
		.py(px(5.))
		.gap(px(10.))
		.items_start()
		.justify_between()
		.child(
			h_flex()
				.flex_1()
				.min_w_0()
				.items_start()
				.gap(px(10.))
				.child(div().pt(px(5.)).flex_none().child(Icon::new(icon_name).size(px(14.)).text_color(tokens.text.three)))
				.child(div().flex_1().min_w_0().child(Words::new(item.title.clone(), Role::Ui, tokens.text.one).named(page, &format!("made-{}", item.id)).wraps())),
		)
		.child(div().flex_none().child(Words::new(item.meta.clone(), Role::Ui, tokens.text.two).named(page, &format!("made-meta-{}", item.id))));

	match &item.kind {
		MadeKind::CheatSheet { space_id, deadline_id } => {
			let f = frame.clone();
			let sp = space_id.clone();
			let dl = deadline_id.clone();
			let title = item.title.clone();
			key = key.on_click(move |_, _, cx| f.update(cx, |frame, cx| frame.open_cheat_sheet_inline(Some(sp.clone()), dl.clone(), Some(title.clone()), cx)));
		}
		MadeKind::Mock { space_id, mock_id } => {
			key = key.on_click(go_to(frame, Place::Mock { space: space_id.clone(), mock: mock_id.clone() }, window));
		}
		MadeKind::Note { space_id, path, obsidian } => {
			let f = frame.clone();
			let sp = space_id.clone();
			let note_path = path.clone();
			let obsidian = *obsidian;
			key = key.on_click(move |_, _, cx| {
				if let Some(p) = &note_path
					&& !p.is_empty()
				{
					f.read(cx).open_vault_note(p, obsidian);
				} else {
					f.update(cx, |frame, cx| frame.go(Place::Space { id: sp.clone(), page: SpacePage::Graph }, cx));
				}
			});
		}
	}
	key.into_any_element()
}
