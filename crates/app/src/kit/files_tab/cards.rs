//! Cards, bars, popovers, and confirmation dialog for the Space Files tab:
//! linked-folder status and popover, inline link-folder form, waiting-files approval card,
//! Recent changes fold, Search-inside-files results card, PickedBar, and confirmation dialog.

use gpui_kit::base::Selectable as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::model::{
	FIRST_RECENT_SHOWN, FileConfirm, RecentChange, confirm_copy, file_browser_name, folder_status_line, picked_names, problem_line, skipped_lines,
};
use super::rows::PAGE;
use crate::kit::dialog::{self, AskFirst};
use crate::kit::field::field;
use crate::kit::fold::{self, FoldSpec};
use crate::kit::keys;
use crate::kit::popup;
use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::files::FilesPage;
use crate::records::Read;
use crate::records::files::{FolderProblem, FolderStatus, SearchFilesResult, SpaceFile, WaitingFilesProposal};

/// Status line under the Files summary with a green/red indicator dot.
pub(crate) fn folder_status_row(path: &str, status: &FolderStatus, now_ms: i64, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (text, warn) = folder_status_line(path, status, now_ms);
	let dot_color = if warn { tokens.status.wrong } else { tokens.status.right };
	let text_color = if warn { tokens.status.wrong } else { tokens.text.two };
	h_flex()
		.w_full()
		.min_w_0()
		.items_center()
		.gap(px(8.))
		.child(div().size(px(8.)).flex_none().rounded(px(2.)).bg(dot_color))
		.child(div().flex_1().min_w_0().child(Words::new(text, Role::Ui, text_color).named(PAGE, "folder-status").wraps()))
		.into_any_element()
}

/// Anchored Linked folder popover button with full path, problem/skipped lines, Pick folder again,
/// Show in Finder, and Unlink.
pub(crate) fn linked_folder_button(page: &Entity<FilesPage>, path: SharedString, status: &FolderStatus, disabled: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let trigger = keys::plain(PAGE, "linked-folder", "Linked folder", cx).h(cx.look().tokens.size.bar_key);
	let problem = status.problem;
	let unreadable = matches!(problem, Some(FolderProblem::Missing | FolderProblem::NotResponding));
	let skipped = skipped_lines(status.skipped.as_ref());
	let (p_pick, p_open, p_unlink, open_path) = (page.clone(), page.clone(), page.clone(), path.clone());
	popup::card(
		"files-linked-folder",
		trigger,
		Anchor::TopRight,
		move |control, _, cx| {
			let tokens = &cx.look().tokens;
			let (c_pick, c_open, c_unlink) = (control.clone(), control.clone(), control);
			let (p_pick, p_open, p_unlink, open_path) = (p_pick.clone(), p_open.clone(), p_unlink.clone(), open_path.clone());
			let mut pick_again = keys::plain("folder-card", "pick-again", "Pick folder again", cx);
			if !disabled {
				pick_again = pick_again.on_click(move |_, window, cx| {
					c_pick.close(window, cx);
					p_pick.update(cx, |p, cx| p.pick_folder_to_link(cx));
				});
			}
			let show_btn = (!unreadable).then(|| {
				keys::plain("folder-card", "open", format!("Show in {}", file_browser_name()), cx).on_click(move |_, window, cx| {
					c_open.close(window, cx);
					p_open.update(cx, |p, cx| {
						if crate::pages::files_state::launch_or_report(&open_path, false, &mut p.error) {
							cx.notify();
						}
					});
				})
			});
			let mut unlink = keys::quiet("folder-card", "unlink", "Unlink", cx);
			if !disabled {
				unlink = unlink.on_click(move |_, window, cx| {
					c_unlink.close(window, cx);
					p_unlink.update(cx, |p, cx| p.ask_confirm(FileConfirm::Unlink, window, cx));
				});
			}
			let problem_el = problem.map(|p| Words::new(problem_line(p), Role::Ui, tokens.status.wrong).named("folder-card", "problem").wraps());
			let skipped_el = (!skipped.is_empty()).then(|| Words::new(skipped.join(" "), Role::Ui, tokens.text.two).named("folder-card", "skipped").wraps());
			v_flex()
				.w_full()
				.gap(px(10.))
				.child(Words::new("Linked folder", Role::Section, tokens.text.one).named("folder-card", "title"))
				.child(Words::new(path.clone(), Role::Ui, tokens.text.two).named("folder-card", "path").wraps())
				.children(problem_el)
				.children(skipped_el)
				.child(h_flex().w_full().flex_wrap().gap(px(8.)).pt(px(4.)).child(pick_again).children(show_btn).child(div().flex_1()).child(unlink))
				.into_any_element()
		},
		window,
		cx,
	)
}

/// Inline path field to link a folder manually when typing a path directly.
pub(crate) fn link_folder_field(page: &Entity<FilesPage>, disabled: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let input = page.read(cx).link_input.clone();
	let ready = !input.read(cx).value().trim().is_empty() && !disabled;
	let (p_cancel, p_link) = (page.clone(), page.clone());
	let mut submit = keys::main(PAGE, "link-submit", "Link", cx);
	if ready {
		submit = submit.on_click(move |_, _, cx| p_link.update(cx, FilesPage::submit_link_folder));
	} else {
		submit = submit.opacity(0.5);
	}
	let cancel = keys::quiet(PAGE, "link-cancel", "Cancel", cx).on_click(move |_, _, cx| p_cancel.update(cx, FilesPage::cancel_link_field));
	h_flex()
		.id(reg("files:link-form"))
		.w_full()
		.items_center()
		.gap(px(8.))
		.child(div().flex_1().min_w_0().child(field(PAGE, "link-path", &input, None, window, cx)))
		.child(cancel)
		.child(submit)
		.test_support()
		.into_any_element()
}

/// Zero-token approval card for new study files waiting for graph fact extraction.
pub(crate) fn waiting_files_card(page: &Entity<FilesPage>, proposal: &WaitingFilesProposal, disabled: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (p_build, p_keep) = (page.clone(), page.clone());
	let mut build = keys::plain(PAGE, "waiting-build", "Build facts", cx);
	let mut keep = keys::quiet(PAGE, "waiting-keep", "Keep searchable", cx);
	if !disabled {
		build = build.on_click(move |_, _, cx| p_build.update(cx, |p, cx| p.decide_waiting(true, cx)));
		keep = keep.on_click(move |_, _, cx| p_keep.update(cx, |p, cx| p.decide_waiting(false, cx)));
	}
	let list: Vec<AnyElement> = proposal
		.files
		.iter()
		.take(6)
		.map(|file| {
			h_flex()
				.w_full()
				.min_w_0()
				.gap(px(8.))
				.child(div().flex_1().min_w_0().child(Words::new(file.name.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("wait-{}", file.id)).cut()))
				.child(Words::new(file.size_label.clone(), Role::Ui, tokens.text.three).named(PAGE, &format!("wait-size-{}", file.id)))
				.into_any_element()
		})
		.collect();
	v_flex()
		.id(reg("files:waiting-card"))
		.w_full()
		.p(px(16.))
		.gap(px(10.))
		.rounded(tokens.radius.raised)
		.bg(tokens.surface.raised)
		.child(
			h_flex()
				.w_full()
				.flex_wrap()
				.items_center()
				.gap(px(8.))
				.child(div().flex_1().min_w_0().child(Words::new(proposal.title.clone(), Role::Section, tokens.text.one).named(PAGE, "waiting-title").wraps()))
				.child(keep)
				.child(build),
		)
		.child(v_flex().w_full().gap(px(4.)).children(list))
		.test_support()
		.into_any_element()
}

/// Recent changes collapsible card: files added or removed in the last 14 days.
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
				let kind_color = if c.removed { tokens.status.wrong } else { tokens.text.two };
				let day = c.at.get(..10).unwrap_or(&c.at).to_owned();
				h_flex()
					.w_full()
					.min_w_0()
					.py(px(5.))
					.px(px(fold::HEAD_SIDE))
					.gap(px(10.))
					.child(div().flex_1().min_w_0().child(Words::new(c.name.clone(), Role::Ui, name_color).named(PAGE, &format!("chg-{}", c.id)).cut()))
					.child(Words::new(kind_word, Role::Ui, kind_color).named(PAGE, &format!("chg-kind-{}", c.id)))
					.child(Words::new(day, Role::Ui, tokens.text.three).named(PAGE, &format!("chg-day-{}", c.id)))
					.into_any_element()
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
		},
		body,
		move |_, _, cx| p_toggle.update(cx, |p, cx| p.toggle_group("recent-changes".into(), cx)),
		window,
		cx,
	);
	let tokens = &cx.look().tokens;
	v_flex().id(reg("files:recent")).w_full().p(px(12.)).rounded(tokens.radius.raised).bg(tokens.surface.raised).child(fold_el).test_support().into_any_element()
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
					let mut pick_btn = keys::quiet(PAGE, &format!("hit-pick-{i}"), label, cx).h(px(26.)).selected(is_picked);
					if !disabled {
						pick_btn = pick_btn.on_click(move |_, _, cx| p.update(cx, |p, cx| p.toggle_file_pick(fid.clone(), is_held, cx)));
					}
					v_flex()
						.w_full()
						.p(px(10.))
						.gap(px(4.))
						.rounded(tokens.radius.row)
						.bg(tokens.surface.hover)
						.child(
							h_flex()
								.w_full()
								.gap(px(8.))
								.items_center()
								.child(div().flex_1().min_w_0().child(Words::new(format!("{} — {}", hit.file_name, hit.range), Role::Key, tokens.text.one).named(PAGE, &format!("hit-head-{i}")).cut()))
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
	v_flex().id(reg("files:search-inside")).w_full().p(px(16.)).rounded(tokens.radius.raised).bg(tokens.surface.raised).child(body).test_support().into_any_element()
}

/// Sticky bottom bar while picking files to study together: picked file names, Clear/Cancel, and
/// the bright Study key calling `Frame::start_files_lesson`.
pub(crate) fn picked_bar(page: &Entity<FilesPage>, files: &[SpaceFile], cx: &App) -> Option<AnyElement> {
	let state = page.read(cx);
	if !state.boxes_shown() {
		return None;
	}
	let tokens = &cx.look().tokens;
	let line = if state.picked.is_empty() { "No files picked yet".to_owned() } else { picked_names(&state.picked, files) };
	let clear_label = if state.picked.is_empty() { "Cancel" } else { "Clear" };
	let can_study = !state.picked.is_empty();
	let error = state.study_error.clone();
	let (p_clear, p_study) = (page.clone(), page.clone());
	let clear = keys::quiet(PAGE, "picked-clear", clear_label, cx).on_click(move |_, _, cx| p_clear.update(cx, FilesPage::clear_picks));
	let mut study = keys::main(PAGE, "picked-study", "Study", cx);
	if can_study {
		study = study.on_click(move |_, _, cx| p_study.update(cx, FilesPage::study_picked));
	} else {
		study = study.opacity(0.45);
	}
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.status.wrong).named(PAGE, "picked-error").wraps());
	Some(
		v_flex()
			.id(reg("files:picked-bar"))
			.w_full()
			.flex_none()
			.px(px(16.))
			.py(px(12.))
			.gap(px(6.))
			.bg(tokens.surface.overlay)
			.shadow(tokens.shadow.float.clone())
			.children(err_el)
			.child(
				h_flex()
					.w_full()
					.min_w_0()
					.items_center()
					.gap(px(10.))
					.child(div().flex_1().min_w_0().child(Words::new(line, Role::Ui, tokens.text.one).named(PAGE, "picked-names").cut()))
					.child(clear)
					.child(study),
			)
			.test_support()
			.into_any_element(),
	)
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
