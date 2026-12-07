//! Headless Mac layout checks for the global Quick File Tree drawer (`⌘B` / `toggle-file-tree`),
//! long-filename truncation, drag-resizing, top-bar `Files ⌘B` hover tooltip and click hits, and
//! zoomed Home layout across widths and themes.

use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, MouseButton, MouseDownEvent, MouseMoveEvent, PlatformInput, point, px, size};
use gs_base::clock;
use gs_core::spaces::file_state::{FileKind, FileStatus};

use super::{HEIGHT, WIDTHS, frames_asked_at_rest, open_in, rules, settle, tab_to, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::files_tab::drawer::DRAWER_BOUNDS;
use crate::kit::files_tab::model::DRAWER_WIDTH_KEY;
use crate::kit::{ctl, reg};
use crate::layout_check::Found;
use crate::look::compose::Width;
use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX};
use crate::pages::files_state::SelectedNode;
use crate::pages::{Place, SpacePage};
use crate::records::files::{SpaceTreeData, TreeDirNode, TreeFileNode, TreeNode};
use crate::records::settings_page::AppearanceSettingsRecord;

const SPACE_ID: &str = "spc_prob";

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

#[test]
pub(super) fn files_tab_and_quick_drawer_pass_at_all_four_widths() {
	check_quick_file_tree_drawer_across_widths();
}

fn check_quick_file_tree_drawer_across_widths() {
	let now_ms = clock::now_ms();
	for (window_width, _) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(window_width), px(HEIGHT)), |_| views::with_data(now_ms), Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph });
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
		// Open on Graph where the left column is not inline, so the Quick File Tree drawer mounts at 1440.
		let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(now_ms), Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph });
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
}

#[test]
fn files_drawer_resize_handle_drags_smoothly_both_ways_and_resets_on_double_click() {
	use gpui_kit::MouseUpEvent;

	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(now_ms), Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph });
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
	let graph_place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), |_| views::with_data(now_ms), graph_place);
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
		ctl("home", "continue"),
		ctl("home", "add-deadline"),
		ctl("home", "featured-deadline"),
		ctl("home", "space"),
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
