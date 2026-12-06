//! Headless Mac layout checks for the Space Files tab (empty, Groups view with linked folder,
//! Recent changes, Find + Search inside files, Pick files + PickedBar -> Study, Folders split view
//! with live folder tree + inline Markdown & PDF preview) and the global Quick File Tree drawer
//! (`⌘B` / `toggle-file-tree`) across all four widths.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, MouseButton, MouseDownEvent, MouseMoveEvent, PlatformInput, SharedString, point, px, size};
use gs_base::clock;
use gs_core::spaces::file_state::{FileKind, FileStatus};
use gs_json::json;

use super::lesson_fixture::PAGE_BYTES;
use super::reach::click_in_sight;
use super::{HEIGHT, WIDTHS, check_frame_rules, frames_asked_at_rest, open_in, rules, settle, tab_order, tab_to, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::files_tab::drawer::DRAWER_BOUNDS;
use crate::kit::files_tab::model::{DRAWER_WIDTH_KEY, FilesViewMode};
use crate::kit::{ctl, reg};
use crate::layout_check::Found;
use crate::look::compose::Width;
use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX};
use crate::pages::files_state::{PreviewFixture, SelectedNode};
use crate::pages::{Place, SpacePage};
use crate::records::files::{
	FileCoverage, FilePreviewData, FileTopicLink, FileWork, FolderStatus, PreviewTarget, RelatedFileLink, RemovedFile, SpaceFilesData, SpaceTreeData, TreeDirNode, TreeFileNode, TreeNode, parse_space_file,
};
use crate::records::progress::Count;
use crate::records::settings_page::AppearanceSettingsRecord;

const SPACE_ID: &str = "spc_prob";

fn sample_files_data(now_ms: i64) -> SpaceFilesData {
	let recent = gs_base::time::iso(now_ms - 86_400_000);
	let older = gs_base::time::iso(now_ms - 10 * 86_400_000);
	let files = vec![
		parse_space_file(&json!({
			"id": "f_lec1",
			"name": "Lecture 1 - Bayes Rule.pdf",
			"path": "Lectures/Lecture 1 - Bayes Rule.pdf",
			"origin": "linked",
			"kind": "study",
			"status": "ready",
			"addedAt": recent,
			"foundByScan": true
		})),
		parse_space_file(&json!({
			"id": "f_lec2",
			"name": "Lecture 2 - Conditional Independence.md",
			"path": "Lectures/Lecture 2 - Conditional Independence.md",
			"origin": "linked",
			"kind": "study",
			"status": "waiting-approval",
			"addedAt": recent,
			"foundByScan": true
		})),
		parse_space_file(&json!({
			"id": "f_hw1",
			"name": "Homework 1.pdf",
			"path": "Assignments/Homework 1.pdf",
			"origin": "copied",
			"kind": "study",
			"status": "ready",
			"addedAt": older
		})),
		parse_space_file(&json!({
			"id": "f_syl",
			"name": "Syllabus.pdf",
			"path": "Syllabus.pdf",
			"origin": "copied",
			"kind": "info",
			"status": "ready",
			"addedAt": older
		})),
		parse_space_file(&json!({
			"id": "f_rec",
			"name": "Review Session.mp3",
			"path": "Review Session.mp3",
			"origin": "copied",
			"kind": "study",
			"status": "failed",
			"error": "Audio decoding failed.",
			"addedAt": older
		})),
	];
	let removed_files = vec![RemovedFile { id: "f_old".into(), name: "Draft Schedule.txt".into(), at: recent }];
	let coverage = HashMap::from([
		(SharedString::from("f_lec1"), FileCoverage { facts: 12, in_lessons: 8 }),
	]);
	let work = HashMap::from([(SharedString::from("f_hw1"), FileWork { problems: Count { done: 3, total: 5 }, lesson_id: Some("chat_hw".into()) })]);
	let file_topics = HashMap::from([
		(SharedString::from("f_lec1"), vec![FileTopicLink { topic_id: "t_bayes".into(), topic_name: "Conditional & Bayes".into() }]),
		(
			SharedString::from("f_lec2"),
			vec![
				FileTopicLink { topic_id: "t_bayes".into(), topic_name: "Conditional & Bayes".into() },
				FileTopicLink { topic_id: "t_basics".into(), topic_name: "Probability Basics".into() },
			],
		),
	]);
	let related_files = HashMap::from([
		(SharedString::from("f_lec1"), vec![RelatedFileLink { file_id: "f_lec2".into(), file_name: "Lecture 2 - Conditional Independence.md".into() }]),
		(
			SharedString::from("f_lec2"),
			vec![
				RelatedFileLink { file_id: "f_lec1".into(), file_name: "Lecture 1 - Bayes Rule.pdf".into() },
				RelatedFileLink { file_id: "f_hw1".into(), file_name: "Homework 1.pdf".into() },
			],
		),
	]);
	SpaceFilesData {
		space_id: SPACE_ID.into(),
		space_name: "Probability".into(),
		closed: false,
		linked_folder: Some("/Users/learner/Courses/MATH180".into()),
		folder_status: FolderStatus { problem: None, checked_at: Some(gs_base::time::iso(now_ms - 120_000)), settling: 0, skipped: None },
		shortcuts_dir: Some("/Users/learner/godspeed/spaces/Probability".into()),
		files,
		removed_files,
		coverage,
		work,
		file_topics,
		related_files,
	}
}

fn sample_tree_data() -> SpaceTreeData {
	SpaceTreeData {
		linked_root: Some("/Users/learner/Courses/MATH180".into()),
		tree: vec![
			TreeNode::Dir(TreeDirNode {
				name: "Lectures".into(),
				rel_path: "Lectures".into(),
				children: vec![
					TreeNode::File(TreeFileNode {
						name: "Lecture 1 - Bayes Rule.pdf".into(),
						rel_path: "Lectures/Lecture 1 - Bayes Rule.pdf".into(),
						full_path: None,
						size: 482_300,
						supported: true,
						copied: false,
						file_id: Some("f_lec1".into()),
						space_kind: Some(FileKind::Study),
						status: Some(FileStatus::Ready),
					}),
					TreeNode::File(TreeFileNode {
						name: "Lecture 2 - Conditional Independence.md".into(),
						rel_path: "Lectures/Lecture 2 - Conditional Independence.md".into(),
						full_path: None,
						size: 6_420,
						supported: true,
						copied: false,
						file_id: Some("f_lec2".into()),
						space_kind: Some(FileKind::Study),
						status: Some(FileStatus::Ready),
					}),
				],
			}),
			TreeNode::Dir(TreeDirNode {
				name: "Assignments".into(),
				rel_path: "Assignments".into(),
				children: vec![TreeNode::File(TreeFileNode {
					name: "Homework 1.pdf".into(),
					rel_path: "Assignments/Homework 1.pdf".into(),
					full_path: None,
					size: 194_000,
					supported: true,
					copied: false,
					file_id: Some("f_hw1".into()),
					space_kind: Some(FileKind::Study),
					status: Some(FileStatus::Ready),
				})],
			}),
		],
		copied_files: vec![TreeNode::File(TreeFileNode {
			name: "Syllabus.pdf".into(),
			rel_path: "Syllabus.pdf".into(),
			full_path: Some("/tmp/Syllabus.pdf".into()),
			size: 88_120,
			supported: true,
			copied: true,
			file_id: Some("f_syl".into()),
			space_kind: Some(FileKind::Info),
			status: Some(FileStatus::Ready),
		})],
		truncated: false,
		max_entries: 1500,
		read_error: None,
	}
}

fn sample_markdown_preview() -> PreviewFixture {
	let rel: SharedString = "Lectures/Lecture 2 - Conditional Independence.md".into();
	let target = PreviewTarget::RelPath(rel.clone());
	let text = "# Conditional Independence\n\nEvents $A$ and $B$ are conditionally independent given $C$ when:\n\n$$P(A \\cap B \\mid C) = P(A \\mid C) \\cdot P(B \\mid C)$$\n\n- Check the base rate before inverting conditionals.\n- Draw a probability tree when two tests run in sequence.\n".to_owned();
	PreviewFixture {
		selected: SelectedNode::File { rel_path: rel, copied_id: None },
		target,
		data: FilePreviewData::Markdown { name: "Lecture 2 - Conditional Independence.md".into(), text },
		pdf_pages: HashMap::new(),
	}
}

fn sample_pdf_preview() -> PreviewFixture {
	let rel: SharedString = "Lectures/Lecture 1 - Bayes Rule.pdf".into();
	let target = PreviewTarget::RelPath(rel.clone());
	let bytes: Arc<[u8]> = Arc::from(PAGE_BYTES);
	let pdf_pages = HashMap::from([((target.clone(), 1), bytes.clone()), ((target.clone(), 2), bytes)]);
	PreviewFixture {
		selected: SelectedNode::File { rel_path: rel, copied_id: None },
		target,
		data: FilePreviewData::Pdf { name: "Lecture 1 - Bayes Rule.pdf".into(), page_count: 2, aspect: 1200. / 640. },
		pdf_pages,
	}
}

/// Prepares the `space-files` screen in `screens::all()` with populated fixture data.
pub(super) fn prepare_space_files(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let now_ms = clock::now_ms();
	cx.update(|cx| {
		let page = frame.read(cx).files().clone();
		page.update(cx, |p, cx| {
			p.set_fixture(SPACE_ID.into(), sample_files_data(now_ms), sample_tree_data(), None, cx);
		});
	});
	settle(cx, window);
}

#[test]
pub(super) fn files_tab_and_quick_drawer_pass_at_all_four_widths() {
	check_groups_pick_and_search_across_widths();
	check_folders_split_preview_across_widths();
	check_quick_file_tree_drawer_across_widths();
}

fn check_groups_pick_and_search_across_widths() {
	let now_ms = clock::now_ms();
	for (window_width, expected_width) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(window_width), px(HEIGHT)), |_| views::with_data(now_ms), Place::Space { id: SPACE_ID.into(), page: SpacePage::Files });
		let page = cx.update(|cx| frame.read(cx).files().clone());
		cx.update(|cx| {
			page.update(cx, |p, cx| {
				p.set_fixture(SPACE_ID.into(), sample_files_data(now_ms), sample_tree_data(), None, cx);
			});
		});
		settle(&mut cx, window);

		let breaches = check_frame_rules(&mut cx, window, expected_width, false);
		assert!(breaches.is_empty(), "Files Groups view breaches at {window_width}:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Files Groups asks frames at rest at {window_width}");
		let tab_breaches = tab_order::check_reach(&mut cx, window, &frame);
		assert!(tab_breaches.is_empty(), "Files Groups tab reach at {window_width}:\n{}", tab_breaches.join("\n"));

		// Pinned New files card renders at the top with action keys, and Recent changes Added rows are clickable.
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("files:waiting-card")).is_some()).unwrap(), "New files card missing at {window_width}");
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("files", "chg-open-f_lec1")).is_some()).unwrap(), "clickable Recent changes row missing at {window_width}");
		if window_width == 1500. {
			headless::picture(&mut cx, window, "files-groups-new-1500");
			// Click a Recent changes Added row -> highlights that file smoothly and settles at 0 frames at rest.
			click_in_sight(&mut cx, window, ctl("files", "chg-open-f_lec1"));
			cx.background_executor.advance_clock(Duration::from_millis(80));
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
			assert_eq!(cx.update(|cx| page.read(cx).highlighted_file.clone()).as_deref(), Some("f_lec1"));
			headless::picture(&mut cx, window, "files-recent-jump-highlight-1500");
			cx.background_executor.advance_clock(Duration::from_secs(3));
			cx.run_until_parked();
			settle(&mut cx, window);
			assert_eq!(cx.update(|cx| page.read(cx).highlighted_file.clone()), None);
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Files jump highlight asks frames at rest");
		}
		if window_width == 720. {
			headless::picture(&mut cx, window, "files-groups-narrow-720");
		}

		// A file's menu floats off its row; the linked folder card hangs from its word in the bar.
		if window_width == 1500. {
			for (popup, region, picture) in [("file-row:f_lec1", "menu:file-row:f_lec1", "files-row-menu-1500"), ("files-linked-folder", "card:files-linked-folder", "linked-folder-card-1500")] {
				assert!(cx.update_window(window, |_, window, cx| crate::kit::popup::open(popup, window, cx)).unwrap(), "{popup} did not open");
				settle(&mut cx, window);
				assert!(cx.update_window(window, |_, window, _| window.try_find(reg(region)).is_some()).unwrap(), "{region} missing");
				let hanging = cx.update_window(window, |_, window, _| {
					let found = rules::Found::all(&window.elements());
					[rules::hanging(&found, window.viewport_size()), rules::key_in_sight(&found)].concat()
				})
				.unwrap();
				assert!(hanging.is_empty(), "{popup}:\n{}", hanging.join("\n"));
				headless::picture(&mut cx, window, picture);
				cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
				settle(&mut cx, window);
			}
		}

		// Pick two files -> PickedBar appears with names and bright Study key.
		click_in_sight(&mut cx, window, ctl("files", "pick-f_lec1"));
		settle(&mut cx, window);
		click_in_sight(&mut cx, window, ctl("files", "pick-f_lec2"));
		settle(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("files:picked-bar")).is_some()).unwrap(), "PickedBar missing at {window_width}");
		let pick_breaches = check_frame_rules(&mut cx, window, expected_width, false);
		assert!(pick_breaches.is_empty(), "Files PickedBar breaches at {window_width}:\n{}", pick_breaches.join("\n"));
		if window_width == 1500. {
			headless::picture(&mut cx, window, "files-picked-bar-1500");
		}

		// Clicking Study starts a files lesson (opening SavedLesson in fixed frame).
		click_in_sight(&mut cx, window, ctl("files", "picked-study"));
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson("chat_new".into()), "Study from PickedBar did not start files lesson");
	}

	// Capture Paper light theme screenshot of Files Groups view at 1500px to verify contrast and alignment.
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(now_ms), Place::Space { id: SPACE_ID.into(), page: SpacePage::Files });
	cx.update(|cx| crate::look::apply_appearance(&AppearanceSpec { background: Some(PAPER_HEX.into()), ..Default::default() }, cx));
	let page = cx.update(|cx| frame.read(cx).files().clone());
	cx.update(|cx| {
		page.update(cx, |p, cx| p.set_fixture(SPACE_ID.into(), sample_files_data(now_ms), sample_tree_data(), None, cx));
	});
	settle(&mut cx, window);
	let paper_breaches = check_frame_rules(&mut cx, window, Width::Wide, false);
	assert!(paper_breaches.is_empty(), "Files Groups Paper theme breaches:\n{}", paper_breaches.join("\n"));
	headless::picture(&mut cx, window, "files-groups-paper-1500");
}

fn check_folders_split_preview_across_widths() {
	let now_ms = clock::now_ms();
	for (window_width, expected_width) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(window_width), px(HEIGHT)), |_| views::with_data(now_ms), Place::Space { id: SPACE_ID.into(), page: SpacePage::Files });
		let page = cx.update(|cx| frame.read(cx).files().clone());
		cx.update(|cx| {
			page.update(cx, |p, cx| {
				p.set_fixture(SPACE_ID.into(), sample_files_data(now_ms), sample_tree_data(), Some(sample_markdown_preview()), cx);
				p.browse.expanded.insert("Lectures".into());
				p.browse.expanded.insert("Assignments".into());
				p.set_view_mode(FilesViewMode::Folders, cx);
			});
		});
		settle(&mut cx, window);

		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("files:tree-pane")).is_some()).unwrap(), "Tree pane missing at {window_width}");
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("files:preview-md")).is_some()).unwrap(), "Markdown preview missing at {window_width}");
		let breaches = check_frame_rules(&mut cx, window, expected_width, false);
		assert!(breaches.is_empty(), "Files Folders split view breaches at {window_width}:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Files Folders split view asks frames at rest at {window_width}");
		if window_width == 1500. {
			headless::picture(&mut cx, window, "files-tree-preview-1500");
		}

		// Verify PDF preview renders cleanly as well.
		cx.update(|cx| {
			page.update(cx, |p, cx| {
				p.set_fixture(SPACE_ID.into(), sample_files_data(now_ms), sample_tree_data(), Some(sample_pdf_preview()), cx);
			});
		});
		settle(&mut cx, window);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("files:preview-pdf")).is_some()).unwrap(), "PDF preview missing at {window_width}");
		let pdf_breaches = check_frame_rules(&mut cx, window, expected_width, false);
		assert!(pdf_breaches.is_empty(), "Files PDF preview breaches at {window_width}:\n{}", pdf_breaches.join("\n"));
	}
}

fn check_quick_file_tree_drawer_across_widths() {
	let now_ms = clock::now_ms();
	for (window_width, _) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(window_width), px(HEIGHT)), |_| views::with_data(now_ms), Place::Space { id: SPACE_ID.into(), page: SpacePage::Progress });
		let drawer = cx.update(|cx| frame.read(cx).file_tree().clone());
		cx.update(|cx| {
			drawer.update(cx, |d, cx| {
				d.set_fixture(SPACE_ID.into(), sample_tree_data(), Some(SelectedNode::File { rel_path: "Lectures/Lecture 1 - Bayes Rule.pdf".into(), copied_id: None }), cx);
				d.browse.expanded.insert("Lectures".into());
				d.browse.expanded.insert("Assignments".into());
			});
		});
		settle(&mut cx, window);

		// Press ⌘B (`secondary-b`) to open the global Quick File Tree drawer.
		cx.update_window(window, |_, window, cx| window.press("secondary-b", cx)).unwrap();
		settle(&mut cx, window);
		assert!(cx.update(|cx| drawer.read(cx).open), "⌘B did not open Quick File Tree drawer at {window_width}");
		assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("file-drawer", "close")).is_some()).unwrap(), "Quick File Tree drawer did not draw at {window_width}");

		let breaches = check_drawer_rules(&mut cx, window);
		assert!(breaches.is_empty(), "Quick File Tree drawer breaches at {window_width}:\n{}", breaches.join("\n"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Quick File Tree drawer asks frames at rest at {window_width}");

		if window_width == 1500. {
			headless::picture(&mut cx, window, "files-quick-drawer-1500");
			// Resize drawer handle with Left arrow -> persists in view_state["file-tree"].
			cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.take_keys(window, cx))).unwrap();
			tab_to(&mut cx, window, &ctl("file-drawer", "resize"));
			cx.update_window(window, |_, window, cx| window.press("left", cx)).unwrap();
			settle(&mut cx, window);
			let saved = cx.update(|cx| frame.read(cx).view_state().pane_width(DRAWER_WIDTH_KEY, DRAWER_BOUNDS.min, DRAWER_BOUNDS.max));
			assert!(saved.is_some(), "resizing Quick File Tree drawer did not persist width in view_state");
		}

		// Press Esc to close the Quick File Tree drawer cleanly.
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		settle(&mut cx, window);
		assert!(!cx.update(|cx| drawer.read(cx).open), "Esc did not close Quick File Tree drawer at {window_width}");
	}
}

/// Runs all geometric rules while the Quick File Tree drawer is open (either taking the page at
/// narrow widths or docked beside it at wider widths, where `reg:page` composes for its docked
/// width).
fn check_drawer_rules(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<String> {
	let (found, viewport, page_width) = cx
		.update_window(window, |_, window, _| {
			let page_width = window.try_find(reg("page")).map(|el| el.bounds().size.width);
			(Found::all(&window.elements()), window.viewport_size(), page_width)
		})
		.unwrap();
	let mut breaches = [
		rules::inside_the_window(&found, viewport),
		rules::not_covered(&found),
		rules::no_text_cut_off(&found),
		rules::choice_tiles_level(&found),
		rules::hollow_boxes(&found),
	]
	.concat();
	if let Some(drawn) = page_width {
		breaches.extend(rules::room(&found, drawn, Width::of(drawn)));
	}
	breaches
}

#[test]
fn the_tree_takes_the_keys_and_a_dragged_row_opens_a_shut_folder() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(now_ms), Place::Space { id: SPACE_ID.into(), page: SpacePage::Files });
	let page = cx.update(|cx| frame.read(cx).files().clone());
	cx.update(|cx| {
		page.update(cx, |p, cx| {
			p.set_fixture(SPACE_ID.into(), sample_files_data(now_ms), sample_tree_data(), None, cx);
			p.set_view_mode(FilesViewMode::Folders, cx);
		})
	});
	settle(&mut cx, window);
	let press = |cx: &mut HeadlessAppContext, key: &str| {
		cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(cx, window);
	};
	click_in_sight(&mut cx, window, ctl("files", "tree-row-linked-Lectures"));
	settle(&mut cx, window);
	press(&mut cx, "right");
	let picked = cx.update(|cx| page.read(cx).browse.selected.clone());
	assert_eq!(picked, Some(SelectedNode::File { rel_path: "Lectures/Lecture 1 - Bayes Rule.pdf".into(), copied_id: None }), "right did not enter the open folder");
	press(&mut cx, "left");
	press(&mut cx, "left");
	assert!(!cx.update(|cx| page.read(cx).browse.expanded.contains("Lectures")), "left on the folder did not shut it");
	press(&mut cx, "cmd-c");
	let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
	assert_eq!(copied.as_deref(), Some("/Users/learner/Courses/MATH180/Lectures"), "⌘C did not copy the full path");

	// A row dragged over a shut folder opens it after a short hover.
	let center = |cx: &mut HeadlessAppContext, thing: &str| cx.update_window(window, |_, window, _| window.find(ctl("files", thing)).bounds().center()).unwrap();
	let (from, over) = (center(&mut cx, "tree-row-linked-Lectures"), center(&mut cx, "tree-row-linked-Assignments"));
	cx.update_window(window, |_, window, cx| {
		for event in [
			PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: from, click_count: 1, ..Default::default() }),
			PlatformInput::MouseMove(MouseMoveEvent { position: point(from.x + px(12.), from.y), pressed_button: Some(MouseButton::Left), ..Default::default() }),
			PlatformInput::MouseMove(MouseMoveEvent { position: over, pressed_button: Some(MouseButton::Left), ..Default::default() }),
		] {
			window.dispatch_event(event, cx);
			window.render_frame(cx);
		}
	})
	.unwrap();
	cx.background_executor.advance_clock(Duration::from_millis(600));
	cx.run_until_parked();
	assert!(cx.update(|cx| page.read(cx).browse.expanded.contains("Assignments")), "hovering a dragged row did not open the shut folder");
}

#[test]
fn the_files_tab_is_marked_new_until_its_page_is_seen() {
	let now_ms = clock::now_ms();
	let with_found = move |_| {
		let mut data = views::with_data(now_ms);
		if let crate::records::Read::Ready(spaces) = &mut data.spaces
			&& let Some(space) = spaces.iter_mut().find(|space| space.id.as_ref() == SPACE_ID)
		{
			space.found = vec![gs_base::time::iso(now_ms - 3_600_000)];
		}
		data
	};
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), with_found, Place::Space { id: SPACE_ID.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let new_mark = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("txt:head:tab-files-new".into())).is_some()).unwrap();
	assert!(new_mark(&mut cx), "the Files tab is not marked new for a file a scan just found");
	for page in [SpacePage::Files, SpacePage::Progress] {
		cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: SPACE_ID.into(), page }, cx)));
		settle(&mut cx, window);
		assert!(!new_mark(&mut cx), "the Files tab is still marked new on {} after its page was seen", page.name());
	}
}

#[test]
fn files_tree_hover_tooltip_does_not_cover_copy_name_or_more_buttons() {
	let now_ms = clock::now_ms();
	let mut tree = sample_tree_data();
	if let TreeNode::Dir(dir) = &mut tree.tree[0]
		&& let TreeNode::File(f) = &mut dir.children[1]
	{
		f.name = "Lecture 2 - Conditional Independence and Total Probability Proofs.md".into();
		f.rel_path = "Lectures/Lecture 2 - Conditional Independence and Total Probability Proofs.md".into();
	}
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(now_ms), Place::Space { id: SPACE_ID.into(), page: SpacePage::Files });
	let page = cx.update(|cx| frame.read(cx).files().clone());
	cx.update(|cx| {
		page.update(cx, |p, cx| {
			p.set_fixture(SPACE_ID.into(), sample_files_data(now_ms), tree, Some(sample_markdown_preview()), cx);
			p.set_view_mode(FilesViewMode::Folders, cx);
		})
	});
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("files", "tree-row-linked-Lectures"));
	settle(&mut cx, window);
	let safe_long = "linked-Lectures-Lecture-2---Conditional-Independence-and-Total-Probability-Proofs-md";
	click_in_sight(&mut cx, window, ctl("files", &format!("tree-row-{safe_long}")));
	settle(&mut cx, window);

	let (lbl_bounds, copy_bounds, more_bounds) = cx
		.update_window(window, |_, window, _| {
			let lbl = window.find(ElementId::Name(format!("cut:files:tree-lbl-{safe_long}").into())).bounds();
			let copy = window.find(ctl("files", "insp-copy-name")).bounds();
			let more = window.find(ctl("files", &format!("tree-more-{safe_long}"))).bounds();
			(lbl, copy, more)
		})
		.unwrap();
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: lbl_bounds.center(), ..Default::default() }), cx);
	})
	.unwrap();
	cx.background_executor.advance_clock(Duration::from_secs(2));
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();

	let tip = cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("cut-tip:card".into())).map(|e| e.bounds())).unwrap().expect("truncated tree filename showed no tooltip");
	let _ = headless::picture(&mut cx, window, "files-hover-tip-1500");
	assert!(!tip.intersects(&copy_bounds), "Files hover tooltip {tip:?} covered Copy name button {copy_bounds:?}");
	assert!(!tip.intersects(&more_bounds), "Files hover tooltip {tip:?} covered row More button {more_bounds:?}");
	assert!(tip.right() <= lbl_bounds.right() + px(2.), "Files hover tooltip {tip:?} spilled past label {lbl_bounds:?}");
}

struct ZoomCase {
	label: &'static str,
	bg: Option<&'static str>,
	text_size: f32,
	pic: Option<&'static str>,
}

const LONG_FILENAME_SAFE_IDS: [&str; 3] = [
	"linked-2026-10-16-canvas_summary-(summary,-COGS-108-+-CSE-21)-txt",
	"linked-2026-10-16-announcement_2026-10-17_lecture_announcements-txt",
	"linked-announcement_2026-10-17_lecture_announcements_and_schedule_overview-txt",
];

fn long_filename_tree() -> SpaceTreeData {
	SpaceTreeData {
		linked_root: Some("/Users/learner/Courses/COGS 108 + CSE 21 Materials".into()),
		tree: vec![
			TreeNode::Dir(TreeDirNode {
				name: "2026-10-16".into(),
				rel_path: "2026-10-16".into(),
				children: vec![
					TreeNode::File(TreeFileNode {
						name: "canvas_summary (summary, COGS 108 + CSE 21).txt".into(),
						rel_path: "2026-10-16/canvas_summary (summary, COGS 108 + CSE 21).txt".into(),
						full_path: None,
						size: 4096,
						supported: true,
						copied: false,
						file_id: Some("f_sum".into()),
						space_kind: Some(FileKind::Study),
						status: Some(FileStatus::Ready),
					}),
					TreeNode::File(TreeFileNode {
						name: "announcement_2026-10-17_lecture_announcements.txt".into(),
						rel_path: "2026-10-16/announcement_2026-10-17_lecture_announcements.txt".into(),
						full_path: None,
						size: 2048,
						supported: true,
						copied: false,
						file_id: Some("f_ann".into()),
						space_kind: Some(FileKind::Info),
						status: Some(FileStatus::Ready),
					}),
				],
			}),
			TreeNode::File(TreeFileNode {
				name: "announcement_2026-10-17_lecture_announcements_and_schedule_overview.txt".into(),
				rel_path: "announcement_2026-10-17_lecture_announcements_and_schedule_overview.txt".into(),
				full_path: None,
				size: 1024,
				supported: true,
				copied: false,
				file_id: Some("f_top".into()),
				space_kind: Some(FileKind::Study),
				status: Some(FileStatus::Ready),
			}),
		],
		copied_files: Vec::new(),
		truncated: false,
		max_entries: 1500,
		read_error: None,
	}
}

fn apply_zoom_view(frame: &Entity<Frame>, bg: Option<&str>, text_size: f32, cx: &mut gpui_kit::App) {
	frame.update(cx, |f, cx| {
		f.apply_appearance(AppearanceSettingsRecord { background: bg.map(str::to_owned), ..Default::default() }, cx);
		f.set_text_size(text_size, cx);
	});
	// `set_text_size` snaps to `TEXT_SIZES` rungs (1.1, 1.25, ...); apply exact `text_size` to Quiet
	// tokens when testing an in-between zoom such as 1.18x without activating pinch-to-zoom.
	crate::look::apply_appearance(&AppearanceSpec { background: bg.map(str::to_owned), text_size, ..Default::default() }, cx);
}

#[test]
fn files_drawer_and_tab_truncate_long_names_and_show_root_folder_across_zooms() {
	let now_ms = clock::now_ms();
	let cases = [
		ZoomCase { label: "dark-100", bg: None, text_size: 1.0, pic: None },
		ZoomCase { label: "dark-118", bg: None, text_size: 1.18, pic: Some("drawer-fixed-dark-118") },
		ZoomCase { label: "paper-118", bg: Some(PAPER_HEX), text_size: 1.18, pic: Some("drawer-fixed-paper-118") },
		ZoomCase { label: "dark-125", bg: None, text_size: 1.25, pic: None },
	];
	for case in cases {
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(now_ms), Place::Home);
		cx.update(|cx| {
			apply_zoom_view(&frame, case.bg, case.text_size, cx);
			let drawer = frame.read(cx).file_tree().clone();
			drawer.update(cx, |d, cx| {
				d.set_fixture(SPACE_ID.into(), long_filename_tree(), None, cx);
				d.browse.expanded.insert("2026-10-16".into());
				d.open = true;
				cx.notify();
			});
		});
		settle(&mut cx, window);

		let breaches = check_drawer_rules(&mut cx, window);
		assert!(breaches.is_empty(), "{}: drawer layout breaches:\n{}", case.label, breaches.join("\n"));

		let (root_btn, root_lbl, resize_box) = cx
			.update_window(window, |_, window, _| {
				(
					window.find(ctl("file-drawer", "tree-root")).bounds(),
					window.find(ElementId::Name("cut:file-drawer:tree-root".into())).bounds(),
					window.find(ctl("file-drawer", "resize")).bounds(),
				)
			})
			.unwrap();
		assert!(root_lbl.size.width > px(20.), "{}: tree_root_bar folder name collapsed: {root_lbl:?}", case.label);
		assert!(root_lbl.size.height > px(10.), "{}: tree_root_bar folder name invisible height: {root_lbl:?}", case.label);
		assert!(root_lbl.right() <= root_btn.right() + px(0.5), "{}: tree_root_bar label {root_lbl:?} spilled past button {root_btn:?}", case.label);

		for safe in LONG_FILENAME_SAFE_IDS {
			let (lbl, more) = cx
				.update_window(window, |_, window, _| {
					(
						window.find(ElementId::Name(format!("cut:file-drawer:tree-lbl-{safe}").into())).bounds(),
						window.find(ctl("file-drawer", &format!("tree-more-{safe}"))).bounds(),
					)
				})
				.unwrap();
			assert!(lbl.right() <= more.left(), "{}: filename {safe} ({lbl:?}) overlapped More button ({more:?})", case.label);
			assert!(more.right() <= resize_box.left(), "{}: More button {safe} ({more:?}) collided with resize handle ({resize_box:?})", case.label);
		}
		if let Some(pic_name) = case.pic {
			let _ = headless::picture(&mut cx, window, pic_name);
		}

		let (first_lbl, first_more) = cx
			.update_window(window, |_, window, _| {
				(
					window.find(ElementId::Name(format!("cut:file-drawer:tree-lbl-{}", LONG_FILENAME_SAFE_IDS[0]).into())).bounds(),
					window.find(ctl("file-drawer", &format!("tree-more-{}", LONG_FILENAME_SAFE_IDS[0]))).bounds(),
				)
			})
			.unwrap();
		cx.update_window(window, |_, window, cx| {
			window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: first_lbl.center(), ..Default::default() }), cx);
		})
		.unwrap();
		cx.background_executor.advance_clock(Duration::from_secs(2));
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let cut_tip = cx
			.update_window(window, |_, window, _| window.try_find(ElementId::Name("cut-tip:card".into())).map(|e| e.bounds()))
			.unwrap()
			.unwrap_or_else(|| panic!("{}: truncated drawer filename showed no hover tooltip", case.label));
		assert!(!cut_tip.intersects(&first_more), "{}: drawer filename tooltip {cut_tip:?} covered More button {first_more:?}", case.label);
	}

	assert_files_tab_long_names_118(now_ms);
}

fn assert_files_tab_long_names_118(now_ms: i64) {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(now_ms), Place::Space { id: SPACE_ID.into(), page: SpacePage::Files });
	let page = cx.update(|cx| frame.read(cx).files().clone());
	cx.update(|cx| {
		apply_zoom_view(&frame, None, 1.18, cx);
		page.update(cx, |p, cx| {
			p.set_fixture(SPACE_ID.into(), sample_files_data(now_ms), long_filename_tree(), Some(sample_markdown_preview()), cx);
			p.set_view_mode(FilesViewMode::Folders, cx);
			p.browse.expanded.insert("2026-10-16".into());
			cx.notify();
		});
	});
	settle(&mut cx, window);
	let (root_lbl, checks) = cx
		.update_window(window, |_, window, _| {
			let root_lbl = window.find(ElementId::Name("cut:files:tree-root".into())).bounds();
			let checks: Vec<_> = LONG_FILENAME_SAFE_IDS
				.iter()
				.map(|safe| {
					(
						*safe,
						window.find(ElementId::Name(format!("cut:files:tree-lbl-{safe}").into())).bounds(),
						window.find(ctl("files", &format!("tree-more-{safe}"))).bounds(),
					)
				})
				.collect();
			(root_lbl, checks)
		})
		.unwrap();
	assert!(root_lbl.size.width > px(20.), "files-tab-118: tree_root_bar folder name collapsed: {root_lbl:?}");
	for (safe, lbl, more) in checks {
		assert!(lbl.right() <= more.left(), "files-tab-118: filename {safe} ({lbl:?}) overlapped More button ({more:?})");
	}
}

#[test]
fn files_drawer_resize_handle_drags_smoothly_both_ways_and_resets_on_double_click() {
	use gpui_kit::MouseUpEvent;

	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(now_ms), Place::Home);
	cx.update(|cx| {
		let drawer = frame.read(cx).file_tree().clone();
		drawer.update(cx, |d, cx| {
			d.set_fixture(SPACE_ID.into(), long_filename_tree(), None, cx);
			d.browse.expanded.insert("2026-10-16".into());
			d.open = true;
			cx.notify();
		});
	});
	settle(&mut cx, window);
	let saved_w = |cx: &mut HeadlessAppContext| {
		cx.update(|cx| frame.read(cx).view_state().pane_width(DRAWER_WIDTH_KEY, DRAWER_BOUNDS.min, DRAWER_BOUNDS.max).unwrap_or(DRAWER_BOUNDS.initial))
	};
	assert_eq!(saved_w(&mut cx), DRAWER_BOUNDS.initial);

	let drag_by = |cx: &mut HeadlessAppContext, step: f32, total: f32| {
		let seam_c = cx.update_window(window, |_, window, _| window.find(ctl("file-drawer", "resize")).bounds().center()).unwrap();
		cx.update_window(window, |_, window, cx| {
			window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: seam_c, click_count: 1, ..Default::default() }), cx);
			window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { pressed_button: Some(MouseButton::Left), position: point(seam_c.x + px(step), seam_c.y), ..Default::default() }), cx);
			window.render_frame(cx);
			window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { pressed_button: Some(MouseButton::Left), position: point(seam_c.x + px(total), seam_c.y), ..Default::default() }), cx);
			window.render_frame(cx);
			window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: point(seam_c.x + px(total), seam_c.y), click_count: 1, ..Default::default() }), cx);
		})
		.unwrap();
		settle(cx, window);
	};

	drag_by(&mut cx, 12., 80.);
	let widened = saved_w(&mut cx);
	assert!(widened > DRAWER_BOUNDS.initial + 40. && widened < DRAWER_BOUNDS.max - 20., "rightward drag should widen smoothly (~388-400), got {widened}");

	drag_by(&mut cx, -12., -70.);
	let narrowed = saved_w(&mut cx);
	assert!(narrowed < widened - 30. && narrowed > DRAWER_BOUNDS.min, "leftward drag should narrow smoothly, got {narrowed} from {widened}");

	let seam_c = cx.update_window(window, |_, window, _| window.find(ctl("file-drawer", "resize")).bounds().center()).unwrap();
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: seam_c, click_count: 2, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: seam_c, click_count: 2, ..Default::default() }), cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert_eq!(saved_w(&mut cx), DRAWER_BOUNDS.initial, "double-clicking drawer resize handle did not reset width");
}

#[test]
fn top_bar_sync_and_files_tooltips_open_below_bar_and_files_clicks_toggle_drawer() {
	use gpui_kit::MouseUpEvent;
	use crate::frame::window::take_window_moves;

	let now_ms = clock::now_ms();
	let cases = [
		ZoomCase { label: "sync-tip-dark-100", bg: None, text_size: 1.0, pic: None },
		ZoomCase { label: "sync-tip-dark-118", bg: None, text_size: 1.18, pic: Some("sync-tip-fixed-dark-118") },
		ZoomCase { label: "sync-tip-paper-118", bg: Some(PAPER_HEX), text_size: 1.18, pic: Some("sync-tip-fixed-paper-118") },
	];
	for case in cases {
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(now_ms), Place::Home);
		cx.update(|cx| apply_zoom_view(&frame, case.bg, case.text_size, cx));
		settle(&mut cx, window);
		let (bar_bounds, sync_bounds, zoom_bounds) = cx
			.update_window(window, |_, window, _| {
				(
					window.find(reg("top-bar")).bounds(),
					window.find(ctl("head", "sync-files")).bounds(),
					window.try_find(ctl("head", "zoom")).map(|e| e.bounds()),
				)
			})
			.unwrap();
		cx.update_window(window, |_, window, cx| {
			window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: sync_bounds.center(), ..Default::default() }), cx);
		})
		.unwrap();
		cx.background_executor.advance_clock(Duration::from_secs(2));
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();

		let tip = cx
			.update_window(window, |_, window, _| window.try_find(ElementId::Name("bar-tip:card".into())).map(|e| e.bounds()))
			.unwrap()
			.unwrap_or_else(|| panic!("{}: hovering Sync showed no anchored bar-tip:card tooltip", case.label));
		assert!(tip.top() >= bar_bounds.bottom(), "{}: Sync tooltip {tip:?} overlapped top bar {bar_bounds:?}", case.label);
		if let Some(zoom) = zoom_bounds {
			assert!(!tip.intersects(&zoom), "{}: Sync tooltip {tip:?} overlapped zoom chip {zoom:?}", case.label);
		}
		assert!(tip.left() >= px(0.) && tip.right() <= px(1440.), "{}: Sync tooltip {tip:?} escaped viewport", case.label);
		if let Some(pic_name) = case.pic {
			let _ = headless::picture(&mut cx, window, pic_name);
		}
	}

	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(now_ms), Place::Home);
	cx.update(|cx| apply_zoom_view(&frame, None, 1.18, cx));
	settle(&mut cx, window);
	let click_at = |cx: &mut HeadlessAppContext, pos: gpui_kit::Point<gpui_kit::Pixels>| -> usize {
		let _ = take_window_moves();
		cx.update_window(window, |_, window, cx| {
			window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: pos, click_count: 1, ..Default::default() }), cx);
			window.render_frame(cx);
			window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: pos, click_count: 1, ..Default::default() }), cx);
		})
		.unwrap();
		let moves = take_window_moves();
		settle(cx, window);
		moves
	};
	let (bar_bounds, lbl_pos, cap_pos, btn_bounds) = cx
		.update_window(window, |_, window, _| {
			(
				window.find(reg("top-bar")).bounds(),
				window.find(ElementId::Name("txt:head:file-tree".into())).bounds().center(),
				window.find(ElementId::Name("txt:head:file-tree-key".into())).bounds().center(),
				window.find(ctl("head", "file-tree")).bounds(),
			)
		})
		.unwrap();
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: lbl_pos, ..Default::default() }), cx);
	})
	.unwrap();
	cx.background_executor.advance_clock(Duration::from_secs(2));
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	let files_tip = cx
		.update_window(window, |_, window, _| window.try_find(ElementId::Name("bar-tip:card".into())).map(|e| e.bounds()))
		.unwrap()
		.expect("hovering Files ⌘B showed no anchored bar-tip:card tooltip");
	assert!(files_tip.top() >= bar_bounds.bottom(), "Files ⌘B tooltip {files_tip:?} overlapped top bar {bar_bounds:?}");

	let is_open = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).file_tree().read(cx).open);
	assert!(!is_open(&mut cx));
	assert_eq!(click_at(&mut cx, lbl_pos), 0, "clicking Files label must not start a window move");
	assert!(is_open(&mut cx), "clicking Files label did not open drawer");
	assert_eq!(click_at(&mut cx, cap_pos), 0, "clicking ⌘B keycap must not start a window move");
	assert!(!is_open(&mut cx), "clicking ⌘B keycap did not close drawer");
	let top_edge = point(btn_bounds.center().x, btn_bounds.top() + px(1.));
	assert_eq!(click_at(&mut cx, top_edge), 0, "clicking top edge of Files ⌘B must not start a window move");
	assert!(is_open(&mut cx), "clicking top edge of Files ⌘B did not reopen drawer");
	let bottom_edge = point(btn_bounds.center().x, btn_bounds.bottom() - px(1.));
	assert_eq!(click_at(&mut cx, bottom_edge), 0, "clicking bottom edge of Files ⌘B must not start a window move");
	assert!(!is_open(&mut cx), "clicking bottom edge of Files ⌘B did not close drawer");
}

#[test]
fn home_layout_has_zero_clipping_at_118_and_125_zoom_with_drawer_open_and_closed() {
	let now_ms = clock::now_ms();
	let setups = [
		("1440-118-closed", 1440., 900., 1.18, false),
		("1440-118-drawer", 1440., 900., 1.18, true),
		("1280-118-closed", 1280., 800., 1.18, false),
		("1280-118-drawer", 1280., 800., 1.18, true),
		("1440-125-closed", 1440., 900., 1.25, false),
		("1440-125-drawer", 1440., 900., 1.25, true),
		("1280-125-closed", 1280., 800., 1.25, false),
		("1280-125-drawer", 1280., 800., 1.25, true),
	];
	let check_ids = [
		ctl("home", "starter-deadline"),
		ctl("home", "starter-deadline-date"),
		ctl("home", "add-deadline"),
		ctl("home", "space-spc_prob-files"),
		ctl("home", "space-spc_es-files"),
		reg("home:spaces"),
	];
	for (label, w, h, zoom, drawer_open) in setups {
		let (mut cx, window, frame) = open_in(size(px(w), px(h)), |_| views::with_data(now_ms), Place::Home);
		cx.update(|cx| {
			apply_zoom_view(&frame, None, zoom, cx);
			if drawer_open {
				let drawer = frame.read(cx).file_tree().clone();
				drawer.update(cx, |d, cx| {
					d.set_fixture(SPACE_ID.into(), long_filename_tree(), None, cx);
					d.browse.expanded.insert("2026-10-16".into());
					d.open = true;
					cx.notify();
				});
			}
		});
		settle(&mut cx, window);

		let breaches = check_drawer_rules(&mut cx, window);
		assert!(breaches.is_empty(), "{label}: Home layout breaches:\n{}", breaches.join("\n"));

		let (page_bounds, items) = cx
			.update_window(window, |_, window, _| {
				let page = window
					.elements()
					.iter()
					.find_map(|el| match el.path().last() {
						Some(ElementId::Name(name)) if name.starts_with("reg:page") => Some(el.bounds()),
						_ => None,
					})
					.expect("missing reg:page region");
				let items: Vec<_> = check_ids.iter().filter_map(|id| window.try_find(id.clone()).map(|el| (format!("{id:?}"), el.bounds()))).collect();
				(page, items)
			})
			.unwrap();
		assert!(!items.is_empty(), "{label}: expected Home controls inside page");
		for (name, bounds) in items {
			assert!(
				bounds.left() >= page_bounds.left() - px(0.5) && bounds.right() <= page_bounds.right() + px(0.5),
				"{label}: Home element {name} ({bounds:?}) overflowed page bounds ({page_bounds:?})"
			);
		}
	}
}
