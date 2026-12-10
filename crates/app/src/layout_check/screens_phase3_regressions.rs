//! Headless regression tests for workspace chat edge cases:
//! Activity-narrowed citation/Document routing, unspaced Home PDF dock routing, 0-space learner
//! left-rail toggle, synchronous draft persistence on rapid chat switch, Space-switch filter
//! clearing + whitespace Clear button, + New chat / Cmd+N composer focus, optimistic Skipped check
//! glide continuity, single BrightKey with inline Quick check, and FilesPage cleanup on leave.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::Focusable as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{px, size};
use gs_base::clock;

use super::lesson_fixture::{CHAT_ID, PAGE_BYTES, choice_question, plain_chat_record, typed_question};
use super::screens_chat_first_shots::{SLIDE_FILE, bounds_of, has_ancestor, open_space_chat, region_bounds};
use super::screens_one_window::{OS, PROB, one_window_snapshot, shows};
use super::{click_and_settle, open_in, settle};
use crate::derive::lesson::Verdict;
use crate::derive::lesson_dock::{DockPanelKind, LessonDocument};
use crate::derive::search::LessonSummary;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::pages::lesson::Block;
use crate::pages::{Place, SpacePage};
use crate::reading::SourceOpened;
use crate::records::Read;
use crate::records::lesson::{ChoiceOption, PendingQuestion, QuestionKind};
use crate::records::lesson_questions::ChoiceSpec;

fn quick_check_question(multi: bool) -> PendingQuestion {
	PendingQuestion {
		tool_call_id: if multi { "qc_multi" } else { "qc_single" }.into(),
		opener_call_id: None,
		question: "Which statement about Bayes' rule holds?".into(),
		kind: QuestionKind::MultiChoice(Box::new(ChoiceSpec {
			choices: vec![
				ChoiceOption { label: "Base rate matters".into(), value: "a".into() },
				ChoiceOption { label: "Likelihood alone suffices".into(), value: "b".into() },
			],
			descriptions: vec![None, None],
			right: vec![0],
			multi,
			allow_other: false,
			show_confidence: false,
			details: None,
			tag: "Review",
			tool: "review",
			question_type: None,
			explanation: Some("Posterior depends on both prior and likelihood.".into()),
			review_of: None,
			review_topic: Some("Bayes' rule".into()),
			review_raw: None,
		})),
	}
}

/// How much lighter than the window beside it a control's face is, in levels: the lit tile of a
/// view's bright key is lighter than a plain tile.
fn button_lift(cx: &mut gpui_kit::HeadlessAppContext, window: gpui_kit::AnyWindowHandle, id: gpui_kit::ElementId, tag: &str) -> i32 {
	let bounds = bounds_of(cx, window, id).expect("expected control bounds");
	let pic = headless::picture(cx, window, tag);
	let level = |x: f32, y: f32| {
		let [r, g, b, _] = pic.image.get_pixel(((x * pic.scale).round() as u32).min(pic.image.width() - 1), ((y * pic.scale).round() as u32).min(pic.image.height() - 1)).0;
		(i32::from(r) + i32::from(g) + i32::from(b)) / 3
	};
	let y = f32::from(bounds.center().y);
	level(f32::from(bounds.left()) + 6., y) - level(f32::from(bounds.left()) - 8., y)
}

#[test]
fn activity_narrowed_window_routes_citations_and_document_to_dock() {
	let now = clock::now_ms();
	// Viewport 1200 >= 960, but opening 360 pt Activity shrinks room.size.width to ~812 < 960.
	let (mut cx, window, frame) = open_space_chat(1200., 900., now, None);
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| {
		lesson.update(cx, |p, cx| {
			p.panels.doc_pages.insert((SLIDE_FILE.into(), 2), Arc::from(PAGE_BYTES));
			cx.notify();
		});
	});
	click_and_settle(&mut cx, window, ctl("nav", "teacher"));
	assert!(shows(&mut cx, window, reg("activity:list")), "Activity panel should open");
	assert!(!cx.update(|cx| lesson.read(cx).in_wide_workspace.get()), "Activity-narrowed room must set in_wide_workspace = false");
	assert!(shows(&mut cx, window, ctl("head", "document")), "Activity-narrowed Space chat must show top-bar Document button");

	// Citation click opens the chat's docked Document panel at page 2 (not a hidden right column).
	cx.update(|cx| {
		let passage = lesson.read(cx).blocks.iter().find_map(|b| if let Block::Passage { text, .. } = b { Some(text.clone()) } else { None });
		if let Some(passage) = passage {
			passage.update(cx, |_, cx| cx.emit(SourceOpened("Lecture 04 Slides.pdf, p. 2".to_owned())));
		}
	});
	settle(&mut cx, window);
	let (dock, page) = cx.update(|cx| {
		let p = lesson.read(cx);
		(p.panels.active_dock(), p.panels.doc_page)
	});
	assert_eq!(dock, Some(DockPanelKind::Document), "Activity-narrowed citation must open Document dock");
	assert_eq!(page, 2, "Activity-narrowed citation must jump to page 2");
}

#[test]
fn unspaced_home_chat_with_pdfs_opens_document_dock_not_broken_right_file() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 2, false, false), Place::SavedLesson("chat_loose".into()));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| {
		lesson.update(cx, |p, cx| {
			p.apply_record(plain_chat_record("chat_loose", "PDF study chat", None, true), false, cx);
			p.panels.documents = vec![LessonDocument {
				id: "doc_home".into(),
				name: "Reading notes.pdf".into(),
				path: None,
				pdf: true,
				pages: Some(4),
				aspect: Some(0.77),
			}];
			p.panels.doc_pages.insert(("doc_home".into(), 2), Arc::from(PAGE_BYTES));
			cx.notify();
		});
	});
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("head", "document")), "unspaced Home chat with PDFs must keep Document top-bar button");

	cx.update(|cx| lesson.update(cx, |p, cx| p.open_source("Reading notes.pdf, p. 2", cx)));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| lesson.read(cx).panels.active_dock()), Some(DockPanelKind::Document), "Home chat citation must open Document dock");
	assert_eq!(cx.update(|cx| lesson.read(cx).panels.doc_page), 2);
	assert!(!shows(&mut cx, window, reg("ow-file:view")), "Home chat must never open a broken right File tab");
}

#[test]
fn zero_space_learner_with_unspaced_chat_toggles_inline_left_rail() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open_in(
		size(px(1440.), px(900.)),
		|_| {
			let mut snap = one_window_snapshot(now, 0, false, false);
			snap.spaces = Read::Ready(Vec::new());
			snap.deadlines = Read::Ready(crate::records::deadlines::Deadlines::from_lists(&[], &[], &[]));
			snap.progress = HashMap::new();
			snap.lessons = Read::Ready(vec![LessonSummary {
				id: "chat_solo".into(),
				title: "First question".into(),
				space_id: None,
				updated_at: gs_base::time::iso(now - 60_000).into(),
			}]);
			snap
		},
		Place::Home,
	);
	settle(&mut cx, window);
	assert!(region_bounds(&mut cx, window, "home:left-rail").is_some(), "0-space learner with 1 chat mounts inline left rail");
	assert!(shows(&mut cx, window, ctl("head", "file-tree")), "0-space learner with 1 chat shows left toggle");

	// Cmd+B toggles the inline left rail instead of opening the overlay drawer beside it.
	cx.update_window(window, |_, window, cx| window.press("secondary-b", cx)).unwrap();
	settle(&mut cx, window);
	assert!(region_bounds(&mut cx, window, "home:left-rail").is_none(), "Cmd+B must collapse inline Home left rail");
	assert!(!shows(&mut cx, window, reg("file-tree:drawer")), "Cmd+B must not open overlay drawer when toggling inline rail");
}

#[test]
fn rapid_chat_switch_preserves_written_question_draft_synchronously() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, Some(typed_question()));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update_window(window, |_, window, cx| {
		let input = lesson.read(cx).written_input.clone();
		input.update(cx, |field, cx| field.set_value("Bayes posterior draft", window, cx));
	})
	.unwrap();
	settle(&mut cx, window);

	// Switch A -> B -> A synchronously in the same update turn before deferred tasks run.
	cx.update(|cx| {
		frame.update(cx, |f, cx| f.go(Place::SavedLesson("chat_cond".into()), cx));
		let saved = frame.read(cx).lesson_draft(CHAT_ID).and_then(|d| d.questions.values().next().and_then(|q| q.written.clone()));
		assert_eq!(saved.as_deref(), Some("Bayes posterior draft"), "leaving Chat A must save QuestionDraft.written synchronously");
		frame.update(cx, |f, cx| f.go(Place::SavedLesson(CHAT_ID.into()), cx));
	});
	cx.update(|cx| {
		lesson.update(cx, |p, cx| p.apply_record(super::screens_chat_first_shots::space_chat_record(Some(typed_question()), None), false, cx));
	});
	settle(&mut cx, window);
	let restored = cx.update(|cx| lesson.read(cx).written_text(cx));
	assert_eq!(restored, "Bayes posterior draft", "returning to Chat A must restore its saved written draft");
}

#[test]
fn switching_spaces_clears_find_chats_input_and_whitespace_shows_clear_button() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(
		size(px(1440.), px(900.)),
		|_| one_window_snapshot(now, 4, false, false),
		Place::Space { id: PROB.into(), page: SpacePage::Progress },
	);
	settle(&mut cx, window);
	let progress = cx.update(|cx| frame.read(cx).progress().clone());
	cx.update_window(window, |_, window, cx| {
		let input = progress.read(cx).chat_filter.clone();
		input.update(cx, |field, cx| field.focus(window, cx));
		window.input("bayes", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| progress.read(cx).chat_filter.read(cx).value().to_string()), "bayes");

	// Switch to OS space: Find chats InputState must clear on arrival (no stale "bayes" text).
	cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::Space { id: OS.into(), page: SpacePage::Progress }, cx)));
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| progress.read(cx).chat_filter.read(cx).value().to_string()), "", "switching Spaces must clear Find chats InputState");
	assert_eq!(cx.update(|cx| progress.read(cx).chat_filter_query.clone()), "");

	// Whitespace-only query must still show Clear × so the learner can reset it.
	cx.update_window(window, |_, window, cx| {
		let input = progress.read(cx).chat_filter.clone();
		input.update(cx, |field, cx| field.focus(window, cx));
		window.input("   ", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("ow-files", "chat-filter-clear")), "whitespace-only Find chats query must show Clear button");
	click_and_settle(&mut cx, window, ctl("ow-files", "chat-filter-clear"));
	assert_eq!(cx.update(|cx| progress.read(cx).chat_filter.read(cx).value().to_string()), "");
}

#[test]
fn new_chat_button_and_cmd_n_focus_overview_composer() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, None);

	// Click "+ New chat" from an open Space chat -> lands on Space overview with composer focused.
	click_and_settle(&mut cx, window, ctl("ow-files", "new-chat"));
	assert_eq!(cx.update(|cx| frame.read(cx).place().clone()), Place::Space { id: PROB.into(), page: SpacePage::Progress });
	let focused = cx
		.update_window(window, |_, window, cx| {
			let input = frame.read(cx).ask_page().read(cx).writing().read(cx).input().clone();
			input.focus_handle(cx).is_focused(window)
		})
		.unwrap();
	assert!(focused, "+ New chat must leave focus inside the overview composer");

	// Return to the chat and press Cmd+N -> also focuses composer cleanly.
	cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::SavedLesson(CHAT_ID.into()), cx)));
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.press("secondary-n", cx)).unwrap();
	settle(&mut cx, window);
	let focused_cmd_n = cx
		.update_window(window, |_, window, cx| {
			let input = frame.read(cx).ask_page().read(cx).writing().read(cx).input().clone();
			input.focus_handle(cx).is_focused(window)
		})
		.unwrap();
	assert!(focused_cmd_n, "Cmd+N must leave focus inside the overview composer");

	// On Home overview, "+ New chat" stays enabled and focuses the composer.
	cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::Home, cx)));
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("home", "new-chat"));
	let focused_home = cx
		.update_window(window, |_, window, cx| {
			let input = frame.read(cx).ask_page().read(cx).writing().read(cx).input().clone();
			input.focus_handle(cx).is_focused(window)
		})
		.unwrap();
	assert!(focused_home, "Home + New chat must stay enabled and focus the composer");
}

#[test]
fn skip_and_ignorable_check_typing_keep_check_glide_mounted() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, Some(choice_question()));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());

	// Clicking Skip immediately pushes optimistic Block::Answered(Skipped) so glide stays mounted.
	cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "skip"), cx)).unwrap();
	let has_skipped = cx.update(|cx| {
		lesson.read(cx).blocks.iter().any(|b| matches!(b, Block::Answered(a) if a.tool_call_id == "q_choice" && a.verdict == Some(Verdict::Skipped)))
	});
	assert!(has_skipped, "Skip must push optimistic Block::Answered(Skipped) immediately");
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	assert!(
		bounds_of(&mut cx, window, gpui_kit::ElementId::Name("glide:check:q_choice".into())).is_some(),
		"glide:check:q_choice must remain mounted on the frame after Skip"
	);

	// Typing past an ignorable plain-chat check also pushes optimistic Skipped BEFORE Block::Plate.
	let (mut cx2, window2, frame2) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 0, false, false), Place::SavedLesson("chat_plain".into()));
	let lesson2 = cx2.update(|cx| frame2.read(cx).lesson().clone());
	let mut plain = plain_chat_record("chat_plain", "Plain chat", Some(PROB), false);
	plain.pending = Some(choice_question());
	cx2.update(|cx| lesson2.update(cx, |p, cx| p.apply_record(plain, false, cx)));
	settle(&mut cx2, window2);
	cx2.update_window(window2, |_, window, cx| {
		let input = lesson2.read(cx).writing.read(cx).input().clone();
		input.update(cx, |f, cx| f.focus(window, cx));
		window.input("Can we try another example instead?", cx);
	})
	.unwrap();
	settle(&mut cx2, window2);
	cx2.update_window(window2, |_, window, cx| window.click(ctl("lesson", "send"), cx)).unwrap();
	let order_ok = cx2.update(|cx| {
		let blocks = &lesson2.read(cx).blocks;
		let skip_pos = blocks.iter().position(|b| matches!(b, Block::Answered(a) if a.tool_call_id == "q_choice" && a.verdict == Some(Verdict::Skipped)));
		let plate_pos = blocks.iter().rposition(|b| matches!(b, Block::Plate(..)));
		matches!((skip_pos, plate_pos), (Some(s), Some(p)) if s < p)
	});
	assert!(order_ok, "typing past an ignorable check must push optimistic Skipped before learner Plate");
}

#[test]
fn inline_quick_check_keeps_single_bright_key_on_home_and_space() {
	let now = clock::now_ms();
	// 1. Home overview: Resume Strip Continue + Send must BOTH quiet while Quick check is open.
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(now, 4, false, false), Place::Home);
	settle(&mut cx, window);
	let bright = button_lift(&mut cx, window, ctl("home", "continue"), "home-cont-bright");
	assert!(bright > 12, "Home Continue should start lit ({bright})");
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	cx.update(|cx| ask.update(cx, |p, cx| p.set_quick_check_fixture(vec![quick_check_question(true)], true, cx)));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("study", "quick-submit")), "multi-select Quick check should show Check key");
	let quiet = button_lift(&mut cx, window, ctl("home", "continue"), "home-cont-quiet");
	assert!(quiet + 6 < bright, "Home Continue must quiet when Quick check is open (lit {bright}, now {quiet})");
	// Typing into composer while Quick check is open must keep Send quiet (plate, not tile).
	cx.update_window(window, |_, window, cx| {
		let input = ask.read(cx).writing().read(cx).input().clone();
		input.update(cx, |f, cx| f.focus(window, cx));
		window.input("Hello", cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(has_ancestor(&mut cx, window, ctl("study", "ask"), "plate"), "composer Send must stay quiet while Quick check is open");

	// 2. Space overview: Continue hero + Send must BOTH quiet while graded Quick check shows Next/Done.
	let (mut cx2, window2, frame2) = open_in(
		size(px(1440.), px(900.)),
		|_| one_window_snapshot(now, 4, false, false),
		Place::Space { id: PROB.into(), page: SpacePage::Progress },
	);
	settle(&mut cx2, window2);
	let ask2 = cx2.update(|cx| frame2.read(cx).ask_page().clone());
	cx2.update(|cx| ask2.update(cx, |p, cx| p.set_quick_check_fixture(vec![quick_check_question(false)], true, cx)));
	settle(&mut cx2, window2);
	click_and_settle(&mut cx2, window2, ctl("study", "quick-choice-0"));
	assert!(shows(&mut cx2, window2, ctl("study", "quick-next")), "graded Quick check should show Next/Done key");
	let space_quiet = button_lift(&mut cx2, window2, ctl("progress", "continue"), "space-cont-quiet");
	assert!(space_quiet + 6 < bright, "Space Continue hero must quiet while Quick check is open (lit {bright}, now {space_quiet})");
	cx2.update_window(window2, |_, window, cx| {
		let input = ask2.read(cx).writing().read(cx).input().clone();
		input.update(cx, |f, cx| f.focus(window, cx));
		window.input("Another question", cx);
	})
	.unwrap();
	settle(&mut cx2, window2);
	assert!(has_ancestor(&mut cx2, window2, ctl("study", "ask"), "plate"), "Space composer Send must stay quiet while Quick check is open");
}

#[test]
fn leaving_saved_lesson_to_non_workspace_clears_files_page_preview() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_space_chat(1440., 900., now, None);
	let files = cx.update(|cx| frame.read(cx).files().clone());
	cx.update(|cx| {
		files.update(cx, |f, cx| {
			f.preview = Some(Read::Waiting { since: std::time::Instant::now() });
			cx.notify();
		});
	});
	settle(&mut cx, window);
	assert!(matches!(cx.update(|cx| files.read(cx).preview.clone()), Some(Read::Waiting { .. })), "in-flight preview should be waiting while on Space chat");

	cx.update(|cx| frame.update(cx, |f, cx| f.go(Place::Settings, cx)));
	settle(&mut cx, window);
	assert!(cx.update(|cx| files.read(cx).preview.is_none()), "leaving SavedLesson to Settings must call FilesPage::leave");
}
