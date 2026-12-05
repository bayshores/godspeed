//! Cards, bars, popovers, and confirmation dialog for the Space Files tab:
//! linked-folder status and popover, pinned New files sheet,
//! Recent changes fold, Search-inside-files results card, PickedBar, and confirmation dialog.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::{ElementExt as _, Selectable as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Bounds, Entity, Hsla, PathBuilder, Pixels, SharedString, TestSupportExt as _, Window, canvas, div, fill, point, px, size};

use super::model::{
	EntryRow, FIRST_NEW_SHOWN, FIRST_RECENT_SHOWN, FileConfirm, RecentChange, confirm_copy, file_browser_name, folder_status_line, pick_of, picked_names, problem_line, skipped_lines,
};
use super::rows::{PAGE, RowContext, RowMeta, file_row};
use crate::kit::dialog::{self, AskFirst};
use crate::kit::fold::{self, FoldSpec};
use crate::kit::home_gap::dashed_outline;
use crate::kit::keys::{self, Key, KeyKind};
use crate::motion::{self, Travel};
use gs_base::time::parse_date;
use gs_core::spaces::today_note::{day_label, local_day};

/// Width and height of a `.lh-note-page` folded note card (`168×212 px`, `globals.css:637-653`).
pub(crate) const NOTE_PAGE_W: f32 = 168.;
pub(crate) const NOTE_PAGE_H: f32 = 212.;
/// Diagonal dog-ear corner fold size on a `.lh-note-page`.
const NOTE_FOLD: f32 = 22.;
/// Bottom accent band height on a `.lh-note-page`.
const NOTE_BAND_H: f32 = 8.;

/// Paints a `.lh-note-page` backdrop via `canvas`: either a 2 px dashed saving outline with a
/// half-width bottom bar, or a flat page with a 22 px diagonal folded top-right dog-ear corner
/// and full-width bottom color band.
pub(crate) fn folded_note_backdrop(page_fill: Hsla, fold_color: Hsla, band_color: Hsla, saving: bool) -> AnyElement {
	if saving {
		return div()
			.absolute()
			.inset_0()
			.child(dashed_outline(fold_color))
			.child(
				canvas(
					|_, _, _| {},
					move |bounds, (), window, _| {
						let w = f32::from(bounds.size.width);
						let h = f32::from(bounds.size.height);
						if w <= 0. || h <= NOTE_BAND_H {
							return;
						}
						let bar = Bounds::new(bounds.origin + point(px(0.), px(h - NOTE_BAND_H)), size(px(w * 0.5), px(NOTE_BAND_H)));
						window.paint_quad(fill(bar, fold_color));
					},
				)
				.size_full(),
			)
			.into_any_element();
	}
	canvas(
		|_, _, _| {},
		move |bounds, (), window, _| {
			let w = f32::from(bounds.size.width);
			let h = f32::from(bounds.size.height);
			if w <= NOTE_FOLD || h <= NOTE_FOLD {
				return;
			}
			let o = bounds.origin;
			let mut body = PathBuilder::fill();
			body.move_to(o);
			body.line_to(o + point(px(w - NOTE_FOLD), px(0.)));
			body.line_to(o + point(px(w), px(NOTE_FOLD)));
			body.line_to(o + point(px(w), px(h)));
			body.line_to(o + point(px(0.), px(h)));
			body.close();
			if let Ok(built) = body.build() {
				window.paint_path(built, page_fill);
			}
			let mut dog_ear = PathBuilder::fill();
			dog_ear.move_to(o + point(px(w - NOTE_FOLD), px(0.)));
			dog_ear.line_to(o + point(px(w), px(NOTE_FOLD)));
			dog_ear.line_to(o + point(px(w - NOTE_FOLD), px(NOTE_FOLD)));
			dog_ear.close();
			if let Ok(built) = dog_ear.build() {
				window.paint_path(built, fold_color);
			}
			if h > NOTE_BAND_H {
				let band = Bounds::new(o + point(px(0.), px(h - NOTE_BAND_H)), size(px(w), px(NOTE_BAND_H)));
				window.paint_quad(fill(band, band_color));
			}
		},
	)
	.absolute()
	.inset_0()
	.into_any_element()
}
use crate::kit::popup;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, TipPlace, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::files::FilesPage;
use crate::records::Read;
use crate::records::files::{FolderProblem, FolderStatus, SearchFilesResult, SpaceFile, SpaceFilesData};

/// Status line under the Files summary with a green/red indicator dot.
pub(crate) fn folder_status_row(path: &str, status: &FolderStatus, now_ms: i64, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (text, warn) = folder_status_line(path, status, now_ms);
	let dot_color = if warn { tokens.status.wrong } else { tokens.status.right };
	let text_color = if warn { tokens.status.wrong } else { tokens.text.two };
	h_flex()
		.w_full()
		.min_w_0()
		.items_start()
		.gap(px(8.))
		.child(div().mt(px(7.)).size(px(8.)).flex_none().rounded(px(2.)).bg(dot_color))
		.child(div().flex_1().min_w_0().child(Words::new(text, Role::Ui, text_color).named(PAGE, "folder-status").wraps()))
		.into_any_element()
}

/// "Linked folder" (`trigger`, a word in the top bar) and the card it hangs: the path, what is
/// skipped, and Pick folder again, Show in Finder and Unlink.
/// The linked folder's card: `w-[400px] px-[18px] py-3.5`.
const FOLDER_CARD_SIZE: popup::Size = popup::Size { width: px(400.), across: px(18.), down: px(14.) };

pub(crate) fn linked_folder_button(trigger: Key, page: &Entity<FilesPage>, path: SharedString, status: &FolderStatus, disabled: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let problem = status.problem;
	let unreadable = matches!(problem, Some(FolderProblem::Missing | FolderProblem::NotResponding));
	let skipped = skipped_lines(status.skipped.as_ref());
	let (p_pick, p_open, p_unlink, open_path) = (page.clone(), page.clone(), page.clone(), path.clone());
	popup::hanging_card(
		"files-linked-folder",
		trigger,
		Anchor::TopRight,
		FOLDER_CARD_SIZE,
		move |control, _, cx| {
			let tokens = &cx.look().tokens;
			let (c_pick, c_open, c_unlink) = (control.clone(), control.clone(), control);
			let (p_pick, p_open, p_unlink, open_path) = (p_pick.clone(), p_open.clone(), p_unlink.clone(), open_path.clone());
			let mut pick_again = dialog::plain_key("folder-card", "pick-again", "Pick folder again", cx);
			if !disabled {
				pick_again = pick_again.on_click(move |_, window, cx| {
					c_pick.close(window, cx);
					p_pick.update(cx, |p, cx| p.pick_folder_to_link(cx));
				});
			}
			let show_btn = (!unreadable).then(|| {
				dialog::plain_key("folder-card", "open", format!("Show in {}", file_browser_name()), cx).on_click(move |_, window, cx| {
					c_open.close(window, cx);
					p_open.update(cx, |p, cx| {
						if crate::pages::files_state::launch_or_report(&open_path, false, &mut p.error) {
							cx.notify();
						}
					});
				})
			});
			let mut unlink = Key::new(ctl("folder-card", "unlink"), KeyKind::Bar)
				.h(tokens.size.small_key)
				.px(px(10.))
				.child(Words::new("Unlink", Role::Key, tokens.bar.wrong).named("folder-card", "unlink"));
			if !disabled {
				unlink = unlink.on_click(move |_, window, cx| {
					c_unlink.close(window, cx);
					p_unlink.update(cx, |p, cx| p.ask_confirm(FileConfirm::Unlink, window, cx));
				});
			}
			let problem_el = problem.map(|p| Words::new(problem_line(p), Role::Ui, tokens.bar.wrong).named("folder-card", "problem").wraps());
			let skipped_el = (!skipped.is_empty()).then(|| Words::new(skipped.join(" "), Role::Ui, tokens.bar.muted).named("folder-card", "skipped").wraps());
			v_flex()
				.w_full()
				.gap(px(10.))
				.child(Words::new("Linked folder", Role::Display, tokens.bar.ink).named("folder-card", "title"))
				.child(Words::new(path.clone(), Role::Count, tokens.bar.ink).named("folder-card", "path").wraps())
				.children(problem_el)
				.children(skipped_el)
				.child(h_flex().w_full().flex_wrap().gap(px(8.)).pt(px(4.)).child(pick_again).children(show_btn).child(div().flex_1()).child(unlink))
				.into_any_element()
		},
		window,
		cx,
	)
}

/// Pinned top "New files" sheet combining newly arrived files and waiting-for-review study files
/// in one place, newest first, with direct Build facts / Keep searchable or Dismiss actions.
pub(crate) fn new_files_card(
	ctx: RowContext<'_>,
	record: &SpaceFilesData,
	entries: &[EntryRow],
	(collapsed, show_all): (bool, bool),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (boxes, disabled, picked) = {
		let state = ctx.page.read(cx);
		(state.boxes_shown(), state.busy, state.picked.clone())
	};
	let shown = if show_all { entries } else { &entries[..entries.len().min(FIRST_NEW_SHOWN)] };
	let more = entries.len().saturating_sub(shown.len());
	let new_ctx = RowContext { id_prefix: "new-", highlighted: None, ..ctx };
	let rows: Vec<AnyElement> = shown
		.iter()
		.map(|entry| {
			let meta = RowMeta {
				coverage: record.coverage.get(&entry.file.id).copied(),
				work: record.work.get(&entry.file.id),
				top_topic: record.file_topics.get(&entry.file.id).and_then(|v| v.first()),
				pick: pick_of(&picked, &entry.file.id),
				boxes,
				disabled,
			};
			file_row(new_ctx, entry, meta, window, cx)
		})
		.collect();

	let action_bar = if record.has_waiting_files() {
		let (p_build, p_keep) = (ctx.page.clone(), ctx.page.clone());
		let mut keep = keys::quiet(PAGE, "waiting-keep", "Keep searchable", cx);
		let mut build = keys::plain(PAGE, "waiting-build", "Build facts", cx);
		if !disabled {
			keep = keep.on_click(move |_, _, cx| p_keep.update(cx, |p, cx| p.decide_waiting(false, cx)));
			build = build.on_click(move |_, _, cx| p_build.update(cx, |p, cx| p.decide_waiting(true, cx)));
		}
		let note = Words::new("0 tokens to keep searchable, or build quiz facts.", Role::Ui, cx.look().tokens.text.two)
			.upright()
			.named(PAGE, "new-files-note")
			.wraps();
		h_flex()
			.w_full()
			.flex_wrap()
			.items_center()
			.justify_between()
			.gap(px(10.))
			.pb(px(6.))
			.child(div().flex_1().min_w(px(200.)).child(note))
			.child(h_flex().flex_none().items_center().gap(px(8.)).child(keep).child(build))
	} else {
		let p_dismiss = ctx.page.clone();
		let dismiss = keys::quiet(PAGE, "new-dismiss", "Dismiss", cx).on_click(move |_, _, cx| p_dismiss.update(cx, FilesPage::dismiss_new_files));
		let note = Words::new("Newest files, linked locally at 0 tokens.", Role::Ui, cx.look().tokens.text.two)
			.upright()
			.named(PAGE, "new-files-note")
			.wraps();
		h_flex()
			.w_full()
			.flex_wrap()
			.items_center()
			.justify_between()
			.gap(px(10.))
			.pb(px(6.))
			.child(div().flex_1().min_w(px(200.)).child(note))
			.child(dismiss)
	};

	let more_btn = (more > 0).then(|| {
		let p = ctx.page.clone();
		h_flex()
			.w_full()
			.justify_end()
			.pt(px(4.))
			.child(keys::quiet(PAGE, "new-more", format!("Show {more} more"), cx).on_click(move |_, _, cx| p.update(cx, FilesPage::show_all_new_files)))
	});

	let body = v_flex().w_full().child(action_bar).children(rows).children(more_btn);
	let p_toggle = ctx.page.clone();
	let count = entries.len();
	let count_label = format!("{count} {}", if count == 1 { "file" } else { "files" });
	let fold_el = fold::fold(
		FoldSpec {
			page: PAGE,
			thing: "new-files".into(),
			motion_key: "files:new-files".into(),
			title: "New files".into(),
			count: Some(count_label.into()),
			open: !collapsed,
			card: true,
		},
		body,
		move |_, _, cx| p_toggle.update(cx, |p, cx| p.toggle_group("new-files".into(), cx)),
		window,
		cx,
	);
	sheet(Some(ctx.color_index), cx)
		.id(reg("files:waiting-card"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.child(fold_el)
		.test_support()
		.into_any_element()
}

/// Recent changes collapsible card: files added or removed in the last 14 days (Added first,
/// clickable to jump straight to the file).
pub(crate) fn recent_changes_card(
	page: &Entity<FilesPage>,
	changes: &[RecentChange],
	collapsed: bool,
	show_all: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let shown = if show_all { changes } else { &changes[..changes.len().min(FIRST_RECENT_SHOWN)] };
	let more = changes.len().saturating_sub(shown.len());
	let rows: Vec<AnyElement> = {
		let tokens = &cx.look().tokens;
		shown
			.iter()
			.map(|c| {
				let kind_word = if c.removed { "Removed" } else { "Added" };
				let name_color = if c.removed { tokens.text.three } else { tokens.text.one };
				let kind_color = if c.removed { tokens.status.wrong } else { tokens.text.one };
				let day = parse_date(&c.at).map_or_else(|| day_label(c.at.get(..10).unwrap_or(&c.at)), |at| day_label(&local_day(at)));
				if c.removed {
					h_flex()
						.w_full()
						.min_w_0()
						.items_center()
						.py(px(6.))
						.px(px(6.))
						.gap(px(10.))
						.child(div().flex_1().min_w_0().child(Words::new(c.name.clone(), Role::Ui, name_color).named(PAGE, &format!("chg-{}", c.id)).cut().tip_place(TipPlace::AboveWithin)))
						.child(div().w(px(62.)).flex_none().child(Words::new(kind_word, Role::Ui, kind_color).named(PAGE, &format!("chg-kind-{}", c.id))))
						.child(h_flex().w(px(86.)).flex_none().justify_end().child(Words::new(day, Role::Count, tokens.text.two).named(PAGE, &format!("chg-day-{}", c.id))))
						.into_any_element()
				} else {
					let p_jump = page.clone();
					let fid = c.id.clone();
					Key::new(ctl(PAGE, &format!("chg-open-{}", c.id)), KeyKind::Flat)
						.w_full()
						.min_w_0()
						.py(px(6.))
						.px(px(6.))
						.gap(px(10.))
						.corner(tokens.radius.row)
						.child(div().flex_1().min_w_0().child(Words::new(c.name.clone(), Role::Ui, name_color).named(PAGE, &format!("chg-{}", c.id)).cut().tip_place(TipPlace::AboveWithin)))
						.child(div().w(px(62.)).flex_none().child(Words::new(kind_word, Role::Ui, kind_color).upright().named(PAGE, &format!("chg-kind-{}", c.id))))
						.child(h_flex().w(px(86.)).flex_none().justify_end().child(Words::new(day, Role::Count, tokens.text.two).upright().named(PAGE, &format!("chg-day-{}", c.id))))
						.on_click(move |_, _, cx| p_jump.update(cx, |p, cx| p.jump_to_file(fid.clone(), cx)))
						.into_any_element()
				}
			})
			.collect()
	};
	let more_btn = (more > 0).then(|| {
		let p = page.clone();
		h_flex()
			.w_full()
			.justify_end()
			.pt(px(4.))
			.child(keys::quiet(PAGE, "recent-more", format!("Show {more} more"), cx).on_click(move |_, _, cx| p.update(cx, FilesPage::show_all_recent_changes)))
	});
	let body = v_flex().w_full().children(rows).children(more_btn);
	let p_toggle = page.clone();
	let fold_el = fold::fold(
		FoldSpec {
			page: PAGE,
			thing: "recent-changes".into(),
			motion_key: "files:recent-changes".into(),
			title: "Recent changes".into(),
			count: Some("last 14 days".into()),
			open: !collapsed,
			card: true,
		},
		body,
		move |_, _, cx| p_toggle.update(cx, |p, cx| p.toggle_group("recent-changes".into(), cx)),
		window,
		cx,
	);
	sheet(None, cx).id(reg("files:recent")).flex().flex_col().w_full().px(px(24.)).pt(px(20.)).pb(px(24.)).child(fold_el).test_support().into_any_element()
}

/// Results card for "Search inside files" (`gs_services` hybrid passage search).
pub(crate) fn search_inside_card(page: &Entity<FilesPage>, result: &Read<SearchFilesResult>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let body: AnyElement = match result {
		Read::Waiting { .. } => Words::new("Searching inside files...", Role::Ui, tokens.text.two).named(PAGE, "search-inside-loading").into_any_element(),
		Read::Failed(why) => Words::new(why.clone(), Role::Ui, tokens.status.wrong).named(PAGE, "search-inside-error").wraps().into_any_element(),
		Read::Ready(found) if found.hits.is_empty() => Words::new(found.summary.clone(), Role::Ui, tokens.text.two).named(PAGE, "search-inside-empty").wraps().into_any_element(),
		Read::Ready(found) => {
			let disabled = page.read(cx).busy;
			let rows: Vec<AnyElement> = found
				.hits
				.iter()
				.enumerate()
				.map(|(i, hit)| {
					let p = page.clone();
					let fid = hit.file_id.clone();
					let pick = page.read(cx).pick_state(&fid);
					let is_picked = pick == super::model::RowPick::Picked;
					let is_held = pick == super::model::RowPick::Held;
					let label = if is_picked { "Picked to study" } else { "Pick to study" };
					let mut pick_btn = keys::quiet(PAGE, &format!("hit-pick-{i}"), label, cx).h(tokens.size.bar_key).selected(is_picked);
					if !disabled {
						pick_btn = pick_btn.on_click(move |_, _, cx| p.update(cx, |p, cx| p.toggle_file_pick(fid.clone(), is_held, cx)));
					}
					v_flex()
						.w_full()
						.p(px(10.))
						.gap(px(4.))
						.rounded(tokens.radius.field)
						.bg(tokens.surface.well)
						.child(
							h_flex()
								.w_full()
								.gap(px(8.))
								.items_center()
								.child(div().flex_1().min_w_0().child(Words::new(format!("{}, {}", hit.file_name, hit.range), Role::Key, tokens.text.one).named(PAGE, &format!("hit-head-{i}")).cut().tip_place(TipPlace::AboveWithin)))
								.child(pick_btn),
						)
						.child(Words::new(hit.excerpt.clone(), Role::Ui, tokens.text.two).named(PAGE, &format!("hit-body-{i}")).wraps())
						.into_any_element()
				})
				.collect();
			v_flex()
				.w_full()
				.gap(px(8.))
				.child(Words::new(format!("Matches inside files for \"{}\"", found.query), Role::Section, tokens.text.one).named(PAGE, "search-inside-title"))
				.children(rows)
				.into_any_element()
		}
	};
	sheet(None, cx).id(reg("files:search-inside")).flex().flex_col().w_full().px(px(24.)).pt(px(20.)).pb(px(24.)).child(body).test_support().into_any_element()
}

/// Sticky bottom bar while picking files to study together: picked file names, Clear/Cancel, and
/// the bright Study key calling `Frame::start_files_lesson`. Slides and fades cleanly on enter/leave.
pub(crate) fn picked_bar(page: &Entity<FilesPage>, files: &[SpaceFile], window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let open = page.read(cx).boxes_shown();
	let pop = cx.look().moves.pop;
	let mv = if open { pop.enter } else { pop.leave };
	let target = if open { 1.0_f32 } else { 0.0_f32 };
	let tone = motion::to("files:picked-bar-tone", target, mv, Travel::Tone, window, cx);
	let place = motion::to("files:picked-bar-place", target, mv, Travel::Place, window, cx);
	let reduced = cx.reduce_motion();
	if !open && tone <= 0.001 && (reduced || place <= 0.001) {
		return None;
	}
	let full_h = window.use_keyed_state("files:picked-bar-h", cx, |_, _| Rc::new(Cell::new(None::<Pixels>))).read(cx).clone();
	let state = page.read(cx);
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let line = if state.picked.is_empty() { "No files picked yet".to_owned() } else { picked_names(&state.picked, files) };
	let clear_label = if state.picked.is_empty() { "Cancel" } else { "Clear" };
	let can_study = !state.picked.is_empty();
	let error = state.study_error.clone();
	let (p_clear, p_study) = (page.clone(), page.clone());
	let mut clear = Key::new(ctl(PAGE, "picked-clear"), KeyKind::Bar)
		.h(tokens.size.key)
		.px(px(12.))
		.child(Words::new(clear_label, Role::Key, bar.muted).named(PAGE, "picked-clear"));
	if open {
		clear = clear.on_click(move |_, _, cx| p_clear.update(cx, FilesPage::clear_picks));
	}
	let mut study = dialog::main_key(PAGE, "picked-study", "Study", cx);
	if open && can_study {
		study = study.on_click(move |_, _, cx| p_study.update(cx, FilesPage::study_picked));
	} else {
		study = study.opacity(0.45);
	}
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, bar.wrong).named(PAGE, "picked-error").wraps());
	let inner = v_flex()
		.id(reg("files:picked-bar"))
		.w_full()
		.flex_none()
		.px(px(24.))
		.py(px(12.))
		.gap(px(6.))
		.bg(bar.fill)
		.border_t_2()
		.border_color(bar.rim)
		.children(err_el)
		.child(
			h_flex()
				.w_full()
				.min_w_0()
				.items_center()
				.gap(px(10.))
				.child(div().flex_1().min_w_0().child(Words::new(line, Role::Ui, bar.ink).named(PAGE, "picked-names").cut().tip_place(TipPlace::AboveWithin)))
				.child(clear)
				.child(study),
		)
		.when(open, |el| {
			let measure = full_h.clone();
			el.on_prepaint(move |bounds, _, _| measure.set(Some(bounds.size.height)))
		})
		.test_support();
	let settled_open = open && tone >= 0.999 && (reduced || place >= 0.999);
	if settled_open {
		return Some(inner.into_any_element());
	}
	let wrap = div().w_full().flex_none().opacity(tone).child(inner);
	if reduced {
		Some(wrap.into_any_element())
	} else {
		let h = full_h.get().unwrap_or(px(64.)) * place;
		Some(wrap.h(h).overflow_hidden().into_any_element())
	}
}

/// Modal confirmation dialog for Unlink, Remove, Move to Space info, and Move to Trash.
pub(crate) fn files_confirm_dialog(page: &Entity<FilesPage>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let gone = page.read(cx).browse.confirm.as_ref().is_some_and(|m| m.open.gone(window, cx));
	if gone {
		page.update(cx, |p, _| p.browse.confirm = None);
		return None;
	}
	let modal = page.update(cx, |p, _| p.browse.confirm.take())?;
	let copy = {
		let state = page.read(cx);
		let record = state.record.ready();
		let space_name = record.map_or("this space", |r| r.space_name.as_ref());
		let files = record.map_or(&[][..], |r| r.files.as_slice());
		let empty = std::collections::HashMap::new();
		let cov = record.map_or(&empty, |r| &r.coverage);
		confirm_copy(&modal.change, space_name, files, cov)
	};
	let (p_cancel, p_confirm) = (page.clone(), page.clone());
	let rendered = dialog::ask_first(
		&modal.open,
		AskFirst { name: "files-confirm", title: copy.title, body: copy.body, action: copy.action, danger: copy.danger, busy: modal.busy, error: modal.error.clone() },
		move |window, cx| {
			p_cancel.update(cx, |p, cx| {
				p.browse.close_confirm(window, cx);
				cx.notify();
			});
		},
		move |window, cx| p_confirm.update(cx, |p, cx| p.finish_confirm(window, cx)),
		window,
		cx,
	);
	page.update(cx, |p, _| p.browse.confirm = Some(modal));
	Some(rendered)
}
