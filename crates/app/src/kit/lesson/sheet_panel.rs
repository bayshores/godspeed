//! Docked Cheat sheet panel beside a lesson: shares the `view_state["lesson-dock"]` resizable
//! slot, shows a deadline picker (`kit::choice::select`) when the space has multiple deadlines,
//! renders cheat sheet rules and sections (with inline math via `reading::math_line`), updates
//! live on `EventKind::CheatSheetChanged`, and links to the full Cheat sheet page.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use crate::derive::lesson_dock::{DOCK_DEFAULT_W, DOCK_MIN_W, DOCK_WIDTH_KEY, dock_max_width, dock_width};
use crate::frame::{Frame, go_to};
use crate::kit::choice::{ChoiceOption, SelectSpec, select_on_page};
use crate::kit::glass;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pane::{PaneBounds, PaneSpec, resizable_pane};
use crate::kit::pixel_icon::PixelGlyph;
use crate::kit::scroll_edges::{EndRoom, with_edge_fades_past};
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::lesson::LessonPage;
use crate::reading::{column_width, math_line_within, width_sensor};
use crate::records::lesson_panels::{SheetDeadline, SheetViewData};

/// Inputs needed to render the docked Cheat sheet panel.
pub(crate) struct SheetPanelView<'a> {
	pub(crate) frame: &'a Entity<Frame>,
	pub(crate) page: &'a Entity<LessonPage>,
	pub(crate) saved_width: Option<f32>,
	pub(crate) window_w: f32,
}

/// Renders the docked Cheat sheet panel inside `kit::pane::resizable_pane`.
pub(crate) fn sheet_panel(view: SheetPanelView<'_>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let (deadlines, picked_id, sheet_view, scroll) = {
		let state = view.page.read(cx);
		if state.panels.sheet_deadlines.is_empty() {
			return None;
		}
		(
			state.panels.sheet_deadlines.clone(),
			state.panels.picked_sheet_id.clone().or_else(|| state.panels.sheet_deadlines.first().map(|d| d.id.clone())),
			state.panels.sheet_view.clone(),
			state.panels.sheet_scroll.clone(),
		)
	};
	let max_w = dock_max_width(view.window_w);
	let width = dock_width(view.saved_width.unwrap_or(DOCK_DEFAULT_W), view.window_w);
	let bounds = PaneBounds { initial: DOCK_DEFAULT_W, min: DOCK_MIN_W, max: max_w };

	let header = sheet_header(view.frame, view.page, &deadlines, picked_id.as_ref(), window, cx);
	let text_w = column_width("lesson:sheet-panel-text-w", window, cx);
	let body = sheet_body(sheet_view.as_ref(), &scroll, (&text_w, view.page), cx);
	let tokens = &cx.look().tokens;
	let inner = v_flex()
		.id(reg_fills("lesson:sheet-panel", "docked cheat sheet panel fills the lesson height"))
		.size_full()
		.min_h_0()
		.relative()
		.rounded(tokens.radius.raised)
		.overflow_hidden()
		.child(glass::backdrop(tokens.glass.panel))
		.child(header)
		.child(body)
		.test_support();
	let frame = view.frame.clone();
	Some(resizable_pane(
		PaneSpec { page: "sheet-panel", thing: "resize".into(), width, bounds },
		inner,
		Rc::new(move |next, _, cx| {
			frame.update(cx, |frame, cx| frame.set_pane_width(DOCK_WIDTH_KEY, next, cx));
		}),
		window,
		cx,
	))
}

fn sheet_header(
	frame: &Entity<Frame>,
	page: &Entity<LessonPage>,
	deadlines: &[SheetDeadline],
	picked_id: Option<&SharedString>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let left: AnyElement = if deadlines.len() > 1 {
		let picked = picked_id.and_then(|id| deadlines.iter().position(|d| &d.id == id));
		let ids: Vec<_> = deadlines.iter().map(|d| d.id.clone()).collect();
		let options: Vec<ChoiceOption> = deadlines.iter().map(|d| ChoiceOption { id: format!("sheet-{}", d.id).into(), label: d.name.clone() }).collect();
		let pick_page = page.clone();
		let picker = select_on_page(
			SelectSpec { id: "lesson-sheet-pick".into(), page: "sheet-panel", thing: "pick".into(), placeholder: "Cheat sheet".into(), options, picked },
			Rc::new(move |idx, _, cx| {
				if let Some(id) = ids.get(idx).cloned() {
					pick_page.update(cx, |p, cx| p.pick_sheet_deadline(id, cx));
				}
			}),
			window,
			cx,
		);
		div().flex_1().min_w_0().child(picker).into_any_element()
	} else {
		let title = deadlines.first().map(|d| d.name.clone()).unwrap_or_else(|| SharedString::from("Cheat sheet"));
		let tokens = &cx.look().tokens;
		div().flex_1().min_w_0().child(Words::new(title, Role::Body, tokens.text.one).named("sheet-panel", "title").medium().cut()).into_any_element()
	};
	let open_full = picked_id.map(|id| {
		let tokens = &cx.look().tokens;
		Key::new(ctl("sheet-panel", "open-full"), KeyKind::Tile)
			.h(tokens.size.small_key)
			.px(px(10.))
			.child(Words::new("Open full page", Role::Key, tokens.text.one).upright().named("sheet-panel", "open-full"))
			.on_click(go_to(frame, Place::CheatSheet(id.clone()), window))
	});
	let close_page = page.clone();
	let close = keys::icon("sheet-panel", "close", PixelGlyph::Close, "Close cheat sheet", cx).on_click(move |_, _, cx| close_page.update(cx, LessonPage::close_dock));
	h_flex().w_full().flex_none().items_center().gap(px(6.)).px(px(12.)).py(px(10.)).child(left).children(open_full).child(close).into_any_element()
}

/// One section of the sheet, its math fitted to the cards' text width.
fn sheet_section_card(i: usize, heading: SharedString, body: SharedString, width: &Arc<AtomicU32>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	v_flex()
		.id(reg(&format!("sheet-panel:section-{i}")))
		.w_full()
		.p(px(CARD_PAD))
		.gap(px(6.))
		.relative()
		.child(glass::backdrop(tokens.glass.card))
		.child(Words::new(heading, Role::Ui, tokens.text.two).named("sheet-panel", &format!("sec-head-{i}")).medium())
		.child(in_role(Role::Body, tokens.text.one, cx).w_full().child(math_line_within(("sheet-section", i), body, width.clone())))
		.test_support()
		.into_any_element()
}

/// The padding of a rule or section card, so its text is the body's width less twice this.
const CARD_PAD: f32 = 12.;

fn sheet_body(view: Option<&SheetViewData>, scroll: &ScrollHandle, (width, page): (&Arc<AtomicU32>, &Entity<LessonPage>), cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let Some(sheet) = view else {
		return div()
			.flex_1()
			.p(px(16.))
			.child(Words::new("Loading cheat sheet...", Role::Body, tokens.text.two).named("sheet-panel", "loading"))
			.into_any_element();
	};
	let mut items: Vec<AnyElement> = Vec::new();
	if sheet.running {
		items.push(
			div()
				.id(reg("sheet-panel:running"))
				.w_full()
				.p(px(10.))
				.relative()
				.child(glass::backdrop(tokens.glass.card))
				.child(Words::new("Updating cheat sheet...", Role::Ui, tokens.text.two).named("sheet-panel", "running"))
				.test_support()
				.into_any_element(),
		);
	}
	if let Some(error) = &sheet.error {
		items.push(
			div()
				.id(reg("sheet-panel:error"))
				.w_full()
				.p(px(10.))
				.relative()
				.child(glass::backdrop(tokens.glass.card))
				.child(Words::new(error.clone(), Role::Ui, tokens.status.wrong).named("sheet-panel", "error").wraps())
				.test_support()
				.into_any_element(),
		);
	}
	let meta = match (&sheet.date, sheet.version_count) {
		(Some(date), n) if n > 0 => format!("Due {date}, version {n}"),
		(Some(date), _) => format!("Due {date}"),
		(None, n) if n > 0 => format!("Version {n}"),
		(None, _) => "No PDF version yet".to_owned(),
	};
	// The sensor under the meta line measures the cards' text width once for every rule and section.
	let sensor = div().w_full().px(px(CARD_PAD)).child(width_sensor(width.clone(), page.downgrade()));
	items.push(v_flex().w_full().child(Words::new(meta, Role::Ui, tokens.text.three).named("sheet-panel", "meta")).child(sensor).into_any_element());
	if !sheet.rules.is_empty() {
		let rule_rows = sheet.rules.iter().enumerate().map(|(i, rule)| {
			div()
				.w_full()
				.p(px(CARD_PAD))
				.relative()
				.child(glass::backdrop(tokens.glass.card))
				.child(in_role(Role::Body, tokens.text.one, cx).w_full().child(math_line_within(("sheet-rule", i), rule.clone(), width.clone())))
		});
		items.push(
			v_flex()
				.id(reg("sheet-panel:rules"))
				.w_full()
				.gap(px(6.))
				.child(Words::new("Sheet rules", Role::Ui, tokens.text.three).named("sheet-panel", "rules-head"))
				.children(rule_rows)
				.test_support()
				.into_any_element(),
		);
	}
	for (i, sec) in sheet.sections.iter().enumerate() {
		items.push(sheet_section_card(i, sec.heading.clone(), sec.body.clone(), width, cx));
	}
	if sheet.rules.is_empty() && sheet.sections.is_empty() && !sheet.running {
		items.push(
			div()
				.id(reg("sheet-panel:empty"))
				.w_full()
				.p(px(12.))
				.relative()
				.child(glass::backdrop(tokens.glass.card))
				.child(Words::new("No cheat sheet notes yet. Open the full page to build one.", Role::Body, tokens.text.two).named("sheet-panel", "empty").wraps())
				.test_support()
				.into_any_element(),
		);
	}
	let room = EndRoom { top: px(0.), bottom: px(16.) };
	let region = v_flex()
		.id(reg("scroll:sheet-panel:body"))
		.w_full()
		.flex_1()
		.min_h_0()
		.gap(px(10.))
		.pl(px(12.))
		.pb(room.bottom)
		.overflow_y_scroll()
		.track_scroll(scroll)
		.children(items)
		.test_support();
	with_edge_fades_past(region, scroll, cx.look().tokens.surface.raised, room).flex_1().into_any_element()
}
