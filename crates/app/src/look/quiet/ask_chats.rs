//! The unified Study hub's Sessions sidebar (`reg:study:sessions`):
//! - Header: `28 px` Literata Light `"Sessions"` + `"New"` (`ctl:study:new`)
//! - Space filter dropdown (`ctl:study:filter`): `All spaces`, each open space with its color
//!   square, and `No space` (shown whenever at least one open space exists)
//! - Filtered list of ALL sessions (Lessons and quick Talk chats) newest-first, each with its
//!   space color square (hollow for No space), 1-line title with `…` + hover tip, quiet status or
//!   DotGothic16 age, and hover/focus lazy `More` menu (`Rename`, `Move to another space`,
//!   `Delete`) + inline rename field.

use std::rc::Rc;

use gpui_kit::base::Selectable as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, MouseButton, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use crate::derive::talk::{ChatRowState, chat_state};
use crate::frame::go_to;
use crate::kit::ask::PAGE;
use crate::kit::corner_room;
use crate::kit::cull::{ViewportBand, ViewportSlot, plan_viewport};
use crate::kit::field::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::{hollow_square, square};
use crate::kit::menu::{self, MenuItem};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::placeholder;
use crate::kit::popup;
use crate::kit::scroll_edges::{EndRoom, with_edge_fades_past};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::motion::fill;
use crate::pages::Place;
use crate::pages::ask::{AskModel, SessionRow};
use crate::pages::ask_actions::SessionFilter;
use crate::records::Read;

/// Renders the Study hub's Sessions `.lh-sheet` card. When `active_id` overrides `model.chat_id`
/// (e.g. when toggled open beside an active Lesson), that session highlights in the list.
pub(super) fn chats_column(
	model: &AskModel,
	width: Option<Pixels>,
	active_override: Option<&SharedString>,
	back_to_lesson: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let list_empty = matches!(&model.sessions, Read::Ready(_)) && !model.has_sessions;
	let active_id = active_override.or(model.chat_id.as_ref());
	let show_new = !(list_empty && active_id.is_none() && !back_to_lesson);
	let new_btn = show_new.then(|| {
		Key::new(ctl(PAGE, "new"), KeyKind::Plain)
			.h(tokens.size.key)
			.px(tokens.space.key_side)
			.child(Words::new("New", Role::Key, tokens.text.one).named(PAGE, "new"))
			.on_click(go_to(&model.frame, Place::Study(None), window))
	});

	let back_row = back_to_lesson.then(|| {
		let ask = model.ask.clone();
		h_flex().w_full().flex_none().child(
			Key::new(ctl(PAGE, "back-lesson"), KeyKind::Flat)
				.h(tokens.size.small_key)
				.pl(px(0.))
				.pr(px(8.))
				.gap(px(4.))
				.child(PixelIcon::new(PixelGlyph::Chevron).rotate(180).color(tokens.text.two))
				.child(Words::new("Back to lesson", Role::Key, tokens.text.two).named(PAGE, "back-lesson"))
				.on_click(move |_, _, cx| ask.update(cx, |page, cx| page.close_lesson_sidebar(cx))),
		)
	});

	let head = h_flex()
		.id(reg("study:sessions-head"))
		.w_full()
		.min_h(px(48.))
		.flex_none()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(Words::new("Sessions", Role::Display, tokens.text.one).named(PAGE, "sessions-head"))
		.children(new_btn)
		.test_support();

	let filter_row = (!model.open.is_empty() && !list_empty).then(|| filter_picker(model, &model.filter, window, cx));

	let body: AnyElement = match &model.sessions {
		Read::Waiting { .. } => v_flex()
			.w_full()
			.gap(px(8.))
			.child(placeholder::block(px(200.), px(34.), cx))
			.child(placeholder::block(px(170.), px(34.), cx))
			.child(placeholder::block(px(190.), px(34.), cx))
			.into_any_element(),
		Read::Failed(_) => Words::new("Couldn't load your sessions.", Role::Ui, cx.look().tokens.status.wrong).named(PAGE, "sessions-failed").wraps().into_any_element(),
		Read::Ready(_) if !model.has_sessions => Words::new(format!("Your lessons and chats with {} are kept here.", model.teacher), Role::Ui, cx.look().tokens.text.two)
			.named(PAGE, "sessions-empty")
			.wraps()
			.into_any_element(),
		Read::Ready(shown) if shown.is_empty() => {
			Words::new("No sessions here yet.", Role::Ui, cx.look().tokens.text.two).named(PAGE, "sessions-filter-empty").wraps().into_any_element()
		}
		Read::Ready(shown) => {
			let picked = active_id.and_then(|id| shown.iter().position(|s| &s.id == id));
			let cull_win = (shown.len() > 30).then(|| ViewportBand::from_scroll(&model.chats_scroll, 320.)).flatten();
			if let Some(band) = cull_win {
				culled_session_list(model, shown, picked, band, window, cx)
			} else {
				let rows: Vec<AnyElement> = shown.iter().enumerate().map(|(at, s)| session_row(model, s, at, Some(at) == picked, false, window, cx)).collect();
				let list_el = v_flex().w_full().gap(px(6.)).children(rows);
				let tone = cx.look().tokens.surface.highlight;
				fill::sliding("study-sessions", list_el, picked, tone, window, cx)
			}
		}
	};

	let surface = cx.look().tokens.surface.sheet;
	let scroll = div()
		.id(reg_fills("scroll:study:sessions", "scrolls the list of Study sessions"))
		.w_full()
		.flex_1()
		.min_h_0()
		.overflow_y_scroll()
		.track_scroll(&model.chats_scroll)
		.child(body)
		.child(corner_room::foot(cx))
		.test_support();
	let room = EndRoom { top: px(0.), bottom: corner_room::height(cx) };
	let list_wrap = with_edge_fades_past(scroll, &model.chats_scroll, surface, room).flex_1().ml(px(-12.)).mr(px(-20.));

	let card = sheet(None, cx)
		.id(reg_fills("study:sessions", "fills the Sessions card beside the active Study canvas"))
		.flex()
		.flex_col()
		.pt(px(20.))
		.px(px(24.))
		.pb(px(24.))
		.gap(px(12.))
		.children(back_row)
		.child(head)
		.children(filter_row)
		.child(list_wrap)
		.test_support();
	match width {
		Some(w) => card.w(w).h_full().flex_none().into_any_element(),
		None if back_to_lesson => card.w_full().h_full().flex_1().min_h_0().into_any_element(),
		None => card.w_full().max_h(px(260.)).flex_none().into_any_element(),
	}
}

fn filter_picker(model: &AskModel, filter: &SessionFilter, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (mark, label): (Option<AnyElement>, SharedString) = match filter {
		SessionFilter::All => (None, "All spaces".into()),
		SessionFilter::NoSpace => (Some(hollow_square(tokens.text.four, cx).into_any_element()), "No space".into()),
		SessionFilter::Space(id) => match model.known.iter().find(|s| &s.id == id) {
			Some(space) => (Some(square(space.color_index, cx).flex_none().into_any_element()), space.name.clone()),
			None => (None, "All spaces".into()),
		},
	};
	let trigger = Key::new(ctl(PAGE, "filter"), KeyKind::Flat)
		.min_w_0()
		.max_w_full()
		.h(tokens.size.small_key)
		.px(px(10.))
		.gap(px(8.))
		.corner(tokens.radius.key)
		.fill(tokens.surface.hover)
		.children(mark)
		.child(div().min_w_0().flex_shrink(1.).flex().child(Words::new(label, Role::Ui, tokens.text.one).named(PAGE, "filter-label").cut()))
		.child(div().flex_none().child(PixelIcon::new(PixelGlyph::Chevron).rotate(90).color(tokens.text.two)));

	let ask = model.ask.clone();
	let open = model.open.clone();
	h_flex()
		.w_full()
		.min_w_0()
		.flex_none()
		.child(
			div().min_w_0().max_w_full().child(menu::menu_lazy(
				"study-filter",
				trigger,
				Anchor::TopLeft,
				move || {
					let mut items = Vec::with_capacity(open.len() + 2);
					let ask_all = ask.clone();
					items.push(MenuItem {
						id: "filter-all".into(),
						square: None,
						label: "All spaces".into(),
						end: None,
						danger: false,
						on_pick: Rc::new(move |_, cx| ask_all.update(cx, |page, cx| page.set_filter(SessionFilter::All, cx))),
					});
					for space in &open {
						let ask_sp = ask.clone();
						let id = space.id.clone();
						items.push(MenuItem {
							id: format!("filter-{}", space.id).into(),
							square: Some(space.color_index),
							label: space.name.clone(),
							end: None,
							danger: false,
							on_pick: Rc::new(move |_, cx| ask_sp.update(cx, |page, cx| page.set_filter(SessionFilter::Space(id.clone()), cx))),
						});
					}
					let ask_none = ask.clone();
					items.push(MenuItem {
						id: "filter-none".into(),
						square: None,
						label: "No space".into(),
						end: None,
						danger: false,
						on_pick: Rc::new(move |_, cx| ask_none.update(cx, |page, cx| page.set_filter(SessionFilter::NoSpace, cx))),
					});
					items
				},
				window,
				cx,
			)),
		)
		.into_any_element()
}

/// Row height (40 pt) + vertical gap (6 pt) for culling long Study session lists.
const SESSION_ROW_PITCH: f32 = 46.0;

fn culled_session_list(model: &AskModel, shown: &[SessionRow], picked: Option<usize>, band: ViewportBand, window: &mut Window, cx: &mut App) -> AnyElement {
	let renaming_id = model.ask.read(cx).actions.renaming.as_ref().filter(|r| !r.in_bar).map(|r| r.id.clone());
	let mut menu_buf = String::with_capacity(32);
	let plan = plan_viewport(shown.len(), 0.0, band, |at| {
		let s = &shown[at];
		let pinned = if Some(at) == picked || renaming_id.as_ref() == Some(&s.id) {
			true
		} else {
			menu_buf.clear();
			menu_buf.push_str("study-more:");
			menu_buf.push_str(&s.id);
			popup::is_shown(&menu_buf, cx)
		};
		(SESSION_ROW_PITCH, pinned)
	});
	let mut children = Vec::with_capacity(plan.len());
	for slot in plan {
		match slot {
			ViewportSlot::Gap(h) => children.push(div().w_full().h(px(h)).flex_none().into_any_element()),
			ViewportSlot::Item(at) => {
				let row = session_row(model, &shown[at], at, Some(at) == picked, true, window, cx);
				children.push(div().w_full().when(at + 1 < shown.len(), |d| d.pb(px(6.))).child(row).into_any_element());
			}
		}
	}
	v_flex().w_full().children(children).into_any_element()
}

fn session_row(model: &AskModel, session: &SessionRow, at: usize, is_picked: bool, direct_highlight: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let (renaming_input, rename_failed) = {
		let state = model.ask.read(cx);
		let input = state.actions.renaming.as_ref().filter(|r| !r.in_bar && r.id == session.id).map(|r| r.field.clone());
		let failed = state.actions.rename_failed.as_ref() == Some(&session.id);
		(input, failed)
	};
	let tokens = &cx.look().tokens;
	let mark: AnyElement = match session.color_index {
		Some(color) => square(color, cx).flex_none().into_any_element(),
		None => hollow_square(tokens.text.four, cx).into_any_element(),
	};
	if let Some(input) = renaming_input {
		return h_flex()
			.w_full()
			.px(px(12.))
			.py(px(6.))
			.gap(px(10.))
			.items_center()
			.child(mark)
			.child(div().flex_1().min_w_0().child(field(PAGE, &format!("rename-{}", session.id), &input, None, window, cx)))
			.into_any_element();
	}

	let status_el: AnyElement = match chat_state(session.running, session.asking) {
		ChatRowState::NeedsYou => {
			// Contrast the pill against the sliding highlight when this row is active.
			let pill_bg = if is_picked { tokens.surface.sheet } else { tokens.surface.highlight };
			div()
				.flex_none()
				.px(px(6.))
				.py(px(1.))
				.rounded(tokens.radius.block)
				.bg(pill_bg)
				.child(Words::new("needs you", Role::Small, tokens.text.one).named(PAGE, &format!("session-status-{at}")).medium())
				.into_any_element()
		}
		ChatRowState::Working => div()
			.flex_none()
			.child(Words::new("working", Role::Ui, tokens.text.two).named(PAGE, &format!("session-status-{at}")))
			.into_any_element(),
		ChatRowState::Idle if session.unfinished => div()
			.flex_none()
			.child(Words::new("open", Role::Small, tokens.text.two).named(PAGE, &format!("session-status-{at}")))
			.into_any_element(),
		ChatRowState::Idle => div()
			.flex_none()
			.child(Words::new(session.age.clone(), Role::Count, tokens.text.two).named(PAGE, &format!("session-status-{at}")))
			.into_any_element(),
	};

	let menu_id = format!("study-more:{}", session.id);
	let open = popup::is_shown(&menu_id, cx);
	let more_btn = session_more_menu(model, session, &menu_id, window, cx);
	let dest = if session.is_lesson { Place::SavedLesson(session.id.clone()) } else { Place::Study(Some(session.id.clone())) };
	let tokens = &cx.look().tokens;
	let row_el = Key::new(ctl(PAGE, &format!("session-{at}")), KeyKind::Flat)
		.row_accent(tokens.active_spot)
		.slid(is_picked && !direct_highlight)
		.when(is_picked && direct_highlight, |key| key.selected(true).fill(tokens.surface.highlight))
		.when(!is_picked, |key| key.fill(tokens.surface.hover))
		.w_full()
		.h(px(40.))
		.px(px(12.))
		.gap(px(10.))
		.corner(tokens.radius.row)
		.tip(session.title.clone())
		.child(mark)
		.child(div().flex_1().min_w_0().flex().child(Words::new(session.display_title.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("session-title-{at}")).cut()))
		.end(status_el, more_btn)
		.keep_end(open)
		.on_click(go_to(&model.frame, dest, window))
		.into_any_element();

	if rename_failed {
		v_flex()
			.w_full()
			.gap(px(2.))
			.child(row_el)
			.child(div().px(px(12.)).child(Words::new("Couldn't rename. Try again.", Role::Ui, tokens.status.wrong).named(PAGE, &format!("rename-err-{}", session.id))))
			.into_any_element()
	} else {
		row_el
	}
}

fn session_more_menu(model: &AskModel, session: &SessionRow, menu_id: &str, window: &mut Window, cx: &mut App) -> AnyElement {
	let trigger = keys::quiet(PAGE, &format!("more-{}", session.id), "More", cx).small();
	let ask = model.ask.clone();
	let id = session.id.clone();
	let title = session.title.clone();
	let can_move = !model.open.is_empty() || session.space_id.is_some();
	let menu_el = menu::menu_lazy(
		SharedString::from(menu_id.to_owned()),
		trigger,
		Anchor::TopRight,
		move || {
			let (a_ren, id_ren, title_ren) = (ask.clone(), id.clone(), title);
			let (a_mov, id_mov) = (ask.clone(), id.clone());
			let (a_del, id_del) = (ask, id);
			let mut items = vec![MenuItem {
				id: "session-rename".into(),
				square: None,
				label: "Rename".into(),
				end: None,
				danger: false,
				on_pick: Rc::new(move |window, cx| a_ren.update(cx, |p, cx| p.start_row_rename(id_ren.clone(), title_ren.clone(), window, cx))),
			}];
			if can_move {
				items.push(MenuItem {
					id: "session-move".into(),
					square: None,
					label: "Move to another space".into(),
					end: None,
					danger: false,
					on_pick: Rc::new(move |window, cx| a_mov.update(cx, |p, cx| p.open_move_session(&id_mov, window, cx))),
				});
			}
			items.push(MenuItem {
				id: "session-delete".into(),
				square: None,
				label: "Delete".into(),
				end: None,
				danger: true,
				on_pick: Rc::new(move |window, cx| a_del.update(cx, |p, cx| p.open_delete_session(&id_del, window, cx))),
			});
			items
		},
		window,
		cx,
	);
	div().flex_none().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(menu_el).into_any_element()
}
