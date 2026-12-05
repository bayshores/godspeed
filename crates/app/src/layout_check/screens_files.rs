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
