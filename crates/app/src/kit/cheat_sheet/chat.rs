//! Sheet chat column for Cheat Sheet Studio: a rules key fixed above the
//! thread that opens the rule chips (with remove `✕`) in a capped region, learner message plates
//! (pointed region note + image thumbnails / file chips),
//! agent `TeacherText` replies with clickable `"Made version N · Show"` and saved-rule lines,
//! live working indicator + `Stop`, `AskedOn::Sheet` Permission/Plan approval cards, failure +
//! `Try again`, and the foot `WritingBox` with the pointed-region chip and `"Ask <teacher>"`.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Entity, ImageSource, Pixels, SharedString, TestSupportExt as _, Window, div, img, px};

use super::PAGE;
use super::approvals::sheet_approval_card;
use crate::derive::cheat_sheet::{PointedRegion, RulesOpen, empty_chat_line, pointed_label, rules_open_shape};
use crate::kit::corner_room;
use crate::kit::pixel::DITHER_BAND;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::lesson::figure_image::inked_image;
use crate::kit::scroll_edges::{EndRoom, SCROLL_GUTTER, with_edge_fades, with_edge_fades_past};
use crate::kit::sheet::{inset, sheet};
use crate::kit::words::{Role, Words, in_role};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::pages::cheat_sheet::CheatSheetModel;
use crate::records::cheat_sheet::{SheetFileRef, SheetMessageRecord, SheetRuleRecord, SheetStudioView};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};

/// The space between the rules key and the open rules' well under it.
const RULES_TOP: f32 = 8.;

/// The well's own padding above and below the rules, and left of them.
const RULES_WELL_PAD: f32 = 6.;
const RULES_WELL_LEFT: f32 = 8.;

/// The space between the rules' well and the thread under it: a whole fade band, so the well's
/// bottom fade and the thread's top fade never touch.
pub(crate) const RULES_APART: f32 = DITHER_BAND;

/// Everything around the rules list in the box shape: the space under the key, the well's padding
/// and the space down to the thread.
pub(crate) const RULES_CHROME: f32 = RULES_TOP + 2. * RULES_WELL_PAD + RULES_APART;

/// A rule chip's remove key, the padding above and below it, and the gap between two chips.
const RULE_REMOVE: f32 = 24.;
const RULE_PAD_Y: f32 = 4.;
const RULE_GAP: f32 = 6.;

/// The height of two one-line rule chips and the gap between them.
pub(crate) fn two_rule_rows(cx: &App) -> f32 {
	let row = f32::from(cx.look().tokens.type_.ui.line).max(RULE_REMOVE) + 2. * RULE_PAD_Y;
	2. * row + RULE_GAP
}

/// The chat panel, which fills its column.
pub(crate) fn panel_id() -> gpui_kit::ElementId {
	reg_fills("cheat-sheet:panel", "a chat log fills its column")
}

pub(crate) const NEWER_NOTICE: &str = "A newer godspeed saved this cheat sheet. Update godspeed to change it.";

/// Bare writing box shown inline inside the centered empty studio before anything is asked.
pub(crate) fn bare_sheet_box(model: &CheatSheetModel, view: &SheetStudioView, cx: &mut App) -> AnyElement {
	let notes = box_notes(model, view, cx);
	let box_card = writing_card(model, view, cx);
	v_flex().id(reg("cheat-sheet:bare-box")).w_full().gap(px(10.)).children(notes).child(box_card).test_support().into_any_element()
}

/// Full side/bottom chat panel once the sheet has any version, message, or rule.
pub(crate) fn sheet_chat_panel(model: &CheatSheetModel, view: &SheetStudioView, window: &mut Window, cx: &mut App) -> AnyElement {
	let rules = (!view.rules.is_empty()).then(|| rules_parts(model, &view.rules, window, cx));
	let empty_line = (view.current().is_some() && view.messages.is_empty()).then(|| {
		Words::new(empty_chat_line(true), Role::Ui, cx.look().tokens.text.two).named(PAGE, "chat-empty").wraps()
	});

	let current_n = view.current().map(|v| v.n);
	let messages: Vec<AnyElement> = view
		.messages
		.iter()
		.enumerate()
		.map(|(idx, msg)| match msg {
			SheetMessageRecord::You { text, files, region, .. } => learner_message(model, view, idx, text, files, region.as_ref(), cx),
			SheetMessageRecord::Agent { id, text, version, rules } => {
				let can_show = version.is_some_and(|n| view.version(n).is_some());
				agent_message(model, idx, id, text, *version, current_n, can_show, rules, cx)
			}
		})
		.collect();

	let live = live_status(model, view, window, cx);
	let tokens = &cx.look().tokens;
	let surface = tokens.surface.sheet;

	// A thread read to its end stays at its end while the rules above it glide open or shut. The
	// page's `scroll_chat_to_end` lands on one layout; the glide shrinks the thread over many.
	let chat = &model.chat_scroll;
	if chat.offset().y <= -chat.max_offset().y + px(1.) {
		chat.scroll_to_bottom();
	}
	let room = EndRoom { top: px(16.), bottom: px(16.) + corner_room::height(cx) };
	let thread = v_flex()
		.id(reg("scroll:cheat-sheet:thread"))
		.w_full()
		.flex_1()
		.min_h_0()
		.gap(px(14.))
		.pl(px(18.))
		.pt(room.top)
		.pb(room.bottom)
		.overflow_y_scroll()
		.track_scroll(&model.chat_scroll)
		.children(empty_line)
		.children(messages)
		.children(live)
		.test_support();

	let notes = box_notes(model, view, cx);
	let box_card = writing_card(model, view, cx);
	let foot = v_flex().id(reg("cheat-sheet:foot")).w_full().flex_none().gap(px(8.)).px(px(18.)).pt(px(8.)).pb(px(16.)).children(notes).child(box_card).test_support();

	// Its own column, so the measures read the column whole and its key, rules and foot, not the
	// sheet's backdrop.
	let column = v_flex().size_full().min_h_0();
	let mut panel = sheet(None, cx);
	let (column, thread_hidden) = match rules {
		Some(RulesParts { key, region, measured, thread_hidden }) => {
			let whole = measured.clone();
			panel = panel.on_children_prepainted(move |children, window, cx| {
				if let Some(column) = children.last() {
					remeasure(&whole, window, cx, |room| room.panel = f32::from(column.size.height));
				}
			});
			let column = column.on_children_prepainted(move |children, window, cx| measure_rules_parts(&measured, &children, window, cx));
			(column.child(key).child(region), thread_hidden)
		}
		None => (column, false),
	};
	let thread = (!thread_hidden).then(|| with_edge_fades_past(thread, &model.chat_scroll, surface, room).flex_1().min_h_0().pr(px(18. - SCROLL_GUTTER)));
	let column = column.children(thread).child(foot);
	panel
		.id(panel_id())
		.flex()
		.flex_col()
		.size_full()
		.min_w_0()
		.min_h_0()
		.overflow_hidden()
		.child(column)
		.test_support()
		.into_any_element()
}

/// The chat column's height and its rules key, open rules and foot, measured on the last frame.
/// The column's height holds whether or not the thread is drawn, so the rules' shape follows the
/// window as it grows or shrinks.
#[derive(Clone, Copy, Default, PartialEq)]
struct RulesRoom {
	panel: f32,
	key: f32,
	region: f32,
	foot: f32,
}

impl RulesRoom {
	/// The room the open rules and the thread share.
	fn shared(self) -> f32 {
		self.panel - self.key - self.foot
	}
}

/// The rules key, which stays above the thread and never scrolls, and the region under it that
/// glides open with the rule chips.
struct RulesParts {
	key: AnyElement,
	region: AnyElement,
	measured: Entity<RulesRoom>,
	/// The open rules have grown over all the room they share with the thread.
	thread_hidden: bool,
}

/// Reads the column's first child (the rules key), second (the rules) and last (the foot).
fn measure_rules_parts(measured: &Entity<RulesRoom>, children: &[Bounds<Pixels>], window: &Window, cx: &mut App) {
	let (Some(key), Some(rules), Some(foot)) = (children.first(), children.get(1), children.last()) else { return };
	remeasure(measured, window, cx, |room| {
		room.key = f32::from(key.size.height);
		room.region = f32::from(rules.size.height);
		room.foot = f32::from(foot.size.height);
	});
}

/// Writes a measure, and draws again only when it changed.
fn remeasure(measured: &Entity<RulesRoom>, window: &Window, cx: &mut App, change: impl FnOnce(&mut RulesRoom)) {
	let mut room = *measured.read(cx);
	change(&mut room);
	if *measured.read(cx) != room {
		measured.update(cx, |measured, _| {
			*measured = room;
		});
		crate::motion::redraw_next_frame(window);
	}
}

fn rules_parts(model: &CheatSheetModel, rules: &[SheetRuleRecord], window: &mut Window, cx: &mut App) -> RulesParts {
	let measured = window.use_keyed_state("cheat-sheet:rules-room", cx, |_, _| RulesRoom::default());
	let (shape, filled) = {
		let room = *measured.read(cx);
		(rules_open_shape(room.panel, room.shared(), RULES_CHROME, two_rule_rows(cx)), room.region >= room.shared() - 1.)
	};
	// The thread leaves only once the rules have glided over its room, and comes back at once on
	// a fold, so the two never snap.
	let thread_hidden = model.rules_open && filled && matches!(shape, RulesOpen::Whole(_));
	let tokens = &cx.look().tokens;
	let toggle_page = model.page.clone();
	let toggle = Key::new(ctl(PAGE, "rules-toggle"), KeyKind::Flat)
		.h(tokens.size.bar_key)
		.px(px(6.))
		.gap(px(6.))
		.child(PixelIcon::new(PixelGlyph::Chevron).rotate(if model.rules_open { 90 } else { 0 }).color(tokens.text.two))
		.child(Words::new(format!("This sheet's rules ({})", rules.len()), Role::Ui, tokens.text.two).named(PAGE, "rules-toggle"))
		.on_click(move |_, _, cx| toggle_page.update(cx, |p, cx| p.toggle_rules(cx)));
	let key = h_flex().id(reg("cheat-sheet:rules")).w_full().flex_none().px(px(12.)).pt(px(12.)).child(toggle).test_support().into_any_element();

	let well_fill = tokens.surface.well;
	let open = model.rules_open.then(|| {
		let chips = rules.iter().enumerate().map(|(i, rule)| rule_chip(model, i, rule, cx));
		let list = v_flex()
			.id(reg("scroll:cheat-sheet:rules"))
			.w_full()
			.map(|list| match shape {
				RulesOpen::Box(cap) => list.max_h(px(cap)),
				RulesOpen::Whole(room) => list.h(px(room - 2. * RULES_WELL_PAD)),
			})
			.gap(px(RULE_GAP))
			.overflow_y_scroll()
			.track_scroll(&model.rules_scroll)
			.children(chips)
			.test_support();
		// The rules sit in a well, so where both scroll the rules' bottom fade and the thread's top
		// fade lie on different fills, a band apart.
		let well = inset(cx).id(reg("cheat-sheet:rules-well")).w_full().flex().pl(px(RULES_WELL_LEFT)).py(px(RULES_WELL_PAD)).child(with_edge_fades(list, &model.rules_scroll, well_fill).flex_1().min_w_0()).test_support();
		let boxed = matches!(shape, RulesOpen::Box(_));
		div().w_full().when(boxed, |region| region.pt(px(RULES_TOP)).pb(px(RULES_APART))).pl(px(18. - RULES_WELL_LEFT)).pr(px(18. - SCROLL_GUTTER)).child(well)
	});
	// Rules that took the thread's room fill it, so the foot stays at the panel's foot while the
	// window grows and the rules glide to the new room.
	let region = div().w_full().flex_none().when(thread_hidden, |region| region.flex_1().min_h_0()).child(glide("cheat-sheet:rules", div().w_full().children(open), window, cx)).into_any_element();
	RulesParts { key, region, measured, thread_hidden }
}

fn rule_chip(model: &CheatSheetModel, idx: usize, rule: &SheetRuleRecord, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let rm_page = model.page.clone();
	let text_to_remove = rule.text.clone();
	let remove = Key::new(ctl(PAGE, &format!("rule-remove-{idx}")), KeyKind::Flat)
		.size(px(RULE_REMOVE))
		.justify_center()
		.tip("Remove rule")
		.child(Icon::new(IconName::Close).size(px(12.)).text_color(tokens.text.three))
		.on_click(move |_, _, cx| rm_page.update(cx, |p, cx| p.remove_rule(text_to_remove.clone(), cx)));

	h_flex()
		.id(reg(&format!("cheat-sheet:rule-{idx}")))
		.max_w_full()
		.items_center()
		.gap(px(6.))
		.pl(px(10.))
		.pr(px(4.))
		.py(px(RULE_PAD_Y))
		.rounded(tokens.radius.row)
		.bg(tokens.surface.raised)
		.child(div().flex_1().min_w_0().child(Words::new(rule.text.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("rule-{idx}")).wraps()))
		.child(remove)
		.test_support()
		.into_any_element()
}

fn learner_message(
	model: &CheatSheetModel,
	view: &SheetStudioView,
	idx: usize,
	text: &SharedString,
	files: &[SheetFileRef],
	region: Option<&crate::derive::cheat_sheet::SheetRegion>,
	cx: &mut App,
) -> AnyElement {
	let pointed_line = region.map(|r| {
		let label = format!("Pointed at {}", pointed_label(r, view.pages_of(r.n)));
		Words::new(label, Role::Ui, cx.look().tokens.text.two).named(PAGE, &format!("msg-pointed-{idx}")).wraps()
	});
	let body = (!text.trim().is_empty()).then(|| Words::new(text.clone(), Role::Body, cx.look().tokens.text.one).named(PAGE, &format!("msg-you-{idx}")).wraps());
	let files_row = (!files.is_empty()).then(|| learner_files(model, idx, files, cx));

	let tokens = &cx.look().tokens;
	v_flex()
		.id(reg(&format!("cheat-sheet:msg-{idx}")))
		.w_full()
		.p(px(12.))
		.gap(px(6.))
		.rounded(tokens.radius.block)
		.bg(tokens.surface.well)
		.children(pointed_line)
		.children(body)
		.children(files_row)
		.test_support()
		.into_any_element()
}

fn learner_files(model: &CheatSheetModel, msg_idx: usize, files: &[SheetFileRef], cx: &mut App) -> AnyElement {
	let items: Vec<AnyElement> = files
		.iter()
		.enumerate()
		.map(|(i, f)| {
			if !f.is_pdf
				&& let Some(file_key) = &f.file
				&& let Some(bytes) = model.chat_pictures.get(file_key)
				&& let Some(rendered) = inked_image(bytes, true, cx)
			{
				let tokens = &cx.look().tokens;
				return div()
					.id(reg(&format!("cheat-sheet:pic-{msg_idx}-{i}")))
					.h(px(96.))
					.w(px(128.))
					.rounded(tokens.radius.row)
					.bg(tokens.surface.page)
					.overflow_hidden()
					.child(img(ImageSource::Render(rendered)).size_full().rounded(tokens.radius.row))
					.test_support()
					.into_any_element();
			}
			let tokens = &cx.look().tokens;
			h_flex()
				.max_w(px(220.))
				.px(px(8.))
				.py(px(4.))
				.rounded(tokens.radius.row)
				.bg(tokens.surface.page)
				.child(Words::new(f.name.clone(), Role::Ui, tokens.text.two).named(PAGE, &format!("file-{msg_idx}-{i}")).cut())
				.into_any_element()
		})
		.collect();
	h_flex().w_full().flex_wrap().items_start().gap(px(8.)).children(items).into_any_element()
}

#[expect(clippy::too_many_arguments, reason = "renders one agent chat reply with optional version chip and saved rules")]
fn agent_message(
	model: &CheatSheetModel,
	idx: usize,
	id: &SharedString,
	text: &SharedString,
	version: Option<usize>,
	current_n: Option<usize>,
	has_versions: bool,
	saved_rules: &[SharedString],
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let body: Option<AnyElement> = if let Some(entity) = model.teacher_texts.get(id) {
		Some(in_role(Role::Reading, tokens.text.body, cx).w_full().child(entity.clone()).into_any_element())
	} else if !text.trim().is_empty() {
		Some(Words::new(text.clone(), Role::Body, tokens.text.one).named(PAGE, &format!("msg-agent-{idx}")).wraps().into_any_element())
	} else {
		None
	};

	let made = version.map(|n| {
		let label = if Some(n) == current_n { format!("Made version {n}, the sheet now") } else { format!("Made version {n}") };
		let show_el = has_versions.then(|| Words::new("Show", Role::Key, tokens.text.two).named(PAGE, &format!("made-show-{idx}")));
		let page = model.page.clone();
		Key::new(ctl(PAGE, &format!("made-{idx}")), KeyKind::Plain)
			.h(tokens.size.bar_key)
			.px(px(10.))
			.gap(px(8.))
			.child(Words::new(label, Role::Ui, tokens.text.one).named(PAGE, &format!("made-label-{idx}")).cut())
			.children(show_el)
			.on_click(move |_, _, cx| {
				if has_versions {
					page.update(cx, |p, cx| p.show_version(n, cx));
				}
			})
	});

	let rule_lines = saved_rules.iter().enumerate().map(|(r_idx, rule)| {
		Words::new(format!("Saved a rule for this sheet: {rule}"), Role::Ui, tokens.text.two).named(PAGE, &format!("saved-rule-{idx}-{r_idx}")).wraps()
	});

	v_flex()
		.id(reg(&format!("cheat-sheet:agent-{idx}")))
		.w_full()
		.gap(px(8.))
		.children(body)
		.children(made.map(|btn| h_flex().w_full().child(btn)))
		.children(rule_lines)
		.test_support()
		.into_any_element()
}

fn live_status(model: &CheatSheetModel, view: &SheetStudioView, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	let mut out = Vec::new();
	if view.running.is_some() {
		let stop_page = model.page.clone();
		let stop_btn = keys::quiet(PAGE, "stop", "Stop", cx).h(cx.look().tokens.size.bar_key).on_click(move |_, _, cx| stop_page.update(cx, |p, cx| p.stop_run(cx)));
		let tokens = &cx.look().tokens;
		out.push(
			h_flex()
				.id(reg("cheat-sheet:working"))
				.w_full()
				.flex_wrap()
				.items_center()
				.gap(px(10.))
				.child(Words::new(format!("{} is on it", model.teacher), Role::Ui, tokens.text.two).named(PAGE, "working"))
				.child(stop_btn)
				.test_support()
				.into_any_element(),
		);
		for (at, approval) in view.approvals.iter().enumerate() {
			out.push(sheet_approval_card(&model.page, approval, at, window, cx));
		}
	} else if let Some(err) = &view.error {
		let retry_page = model.page.clone();
		let retry_btn = keys::plain(PAGE, "retry", "Try again", cx).h(cx.look().tokens.size.bar_key).on_click(move |_, _, cx| retry_page.update(cx, |p, cx| p.retry_run(cx)));
		let tokens = &cx.look().tokens;
		out.push(
			v_flex()
				.id(reg("cheat-sheet:failed"))
				.w_full()
				.p(px(12.))
				.gap(px(8.))
				.rounded(tokens.radius.block)
				.bg(tokens.surface.raised)
				.child(Words::new(format!("{} couldn't finish that.", model.teacher), Role::Ui, tokens.status.wrong).named(PAGE, "failed-head").wraps())
				.child(Words::new(err.clone(), Role::Ui, tokens.text.two).named(PAGE, "failed-body").wraps())
				.child(h_flex().child(retry_btn))
				.test_support()
				.into_any_element(),
		);
	}
	out
}

fn box_notes(model: &CheatSheetModel, view: &SheetStudioView, cx: &mut App) -> Vec<AnyElement> {
	let mut out = Vec::new();
	let err = if view.newer {
		Some(SharedString::from(NEWER_NOTICE))
	} else {
		model.action_error.clone()
	};
	if let Some(msg) = err {
		out.push(Words::new(msg, Role::Ui, cx.look().tokens.status.wrong).named(PAGE, "error").wraps().into_any_element());
	}
	if let Some(pointed) = &model.pointed {
		out.push(pointed_chip(model, view, pointed, cx));
	}
	out
}

fn pointed_chip(model: &CheatSheetModel, view: &SheetStudioView, pointed: &PointedRegion, cx: &mut App) -> AnyElement {
	let thumb = (!pointed.png.is_empty()).then(|| inked_image(&pointed.png, true, cx)).flatten().map(|picture| {
		div()
			.w(px(36.))
			.h(px(24.))
			.flex_none()
			.rounded(px(3.))
			.bg(gpui_kit::rgb(0xffffff))
			.overflow_hidden()
			.child(img(ImageSource::Render(picture)).size_full().rounded(px(3.)))
	});
	let tokens = &cx.look().tokens;
	let label = format!("Pointing at {}", pointed_label(&pointed.region, view.pages_of(pointed.region.n)));
	let clear_page = model.page.clone();
	let clear_btn = Key::new(ctl(PAGE, "pointed-clear"), KeyKind::Flat)
		.size(px(24.))
		.justify_center()
		.tip("Don't send the part you pointed at")
		.child(Icon::new(IconName::Close).size(px(12.)).text_color(tokens.text.two))
		.on_click(move |_, _, cx| clear_page.update(cx, |p, cx| p.clear_pointed(cx)));

	h_flex()
		.id(reg("cheat-sheet:pointed-chip"))
		.max_w_full()
		.items_center()
		.gap(px(8.))
		.px(px(8.))
		.py(px(5.))
		.rounded(tokens.radius.row)
		.bg(tokens.surface.raised)
		.children(thumb)
		.child(div().flex_1().min_w_0().child(Words::new(label, Role::Ui, tokens.text.one).named(PAGE, "pointed-chip").cut()))
		.child(clear_btn)
		.test_support()
		.into_any_element()
}

fn writing_card(model: &CheatSheetModel, view: &SheetStudioView, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let enabled = model.can_send;
	let ask_label = format!("Ask {}", model.teacher);
	let has_approval = view.running.is_some() && !view.approvals.is_empty();
	// Never place a second bright key beside a waiting approval card's Allow / Approve button.
	let key_kind = if enabled && !has_approval { KeyKind::Main } else { KeyKind::OnRaised };
	let text_tone = if key_kind == KeyKind::Main { tokens.text.on_main } else { tokens.text.two };
	let send_page = model.page.clone();
	let ask_btn = Key::new(ctl(PAGE, "ask"), key_kind)
		.h(tokens.size.key)
		.px(tokens.space.key_side)
		.when(!enabled, |k| k.opacity(0.5))
		.child(Words::new(ask_label, key_kind.words_role(), text_tone).named(PAGE, "ask"))
		.on_click(move |_, _, cx| {
			if enabled {
				send_page.update(cx, |p, cx| p.submit_box(cx));
			}
		});

	let blocked = view.running.is_some() || view.newer || model.busy_send;
	v_flex()
		.id(reg("cheat-sheet:writing"))
		.w_full()
		.flex_none()
		.pt(px(12.))
		.px(px(14.))
		.pb(px(10.))
		.gap(px(8.))
		.rounded(tokens.radius.field)
		.bg(tokens.surface.page)
		.border_2()
		.border_color(tokens.surface.edge)
		.when(blocked, |el| el.opacity(0.65))
		.child(div().id(ctl(PAGE, "writing")).w_full().child(model.writing.clone()).test_support())
		.child(h_flex().w_full().justify_end().child(ask_btn))
		.test_support()
		.into_any_element()
}
