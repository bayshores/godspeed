//! Layout gate and interactive checks for the Knowledge Graph page (`SpacePage::Graph` and
//! `Place::Graph`): constellation canvas, Find highlight, Topic & Fact panels,
//! All-facts chain table, Delete fact confirmation, and No-space notes import empty state.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, px, size};
use gs_base::clock;
use gs_core::study::progress::TopicStatus;

use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, tab_order, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::ctl;
use crate::look::derive_theme::{AppearanceSpec, PAPER_HEX};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::graph::{GraphAnswer, GraphChainRecord, GraphData, GraphFactRecord, GraphProposition, GraphSnapshotView, GraphTopicFile, GraphTopicLink, GraphTopicRecord};
use crate::records::space_study::Outcome;

const SPACE_ID: &str = "spc_prob";

fn ans(outcome: Outcome, at: Option<i64>, level: Option<u8>) -> GraphAnswer {
	GraphAnswer { outcome, answered_at: at, level }
}

fn fact(id: &str, topic: &str, name: &str, stmt: &str, born: &str, in_lessons: bool, answers: Vec<GraphAnswer>) -> GraphFactRecord {
	let right = answers.iter().filter(|a| a.outcome == Outcome::Right).count();
	let hinted = answers.iter().filter(|a| a.outcome == Outcome::Hinted).count();
	let answered = answers.len();
	let rate = (answered > 0).then(|| (right as f64 + 0.5 * hinted as f64) / answered as f64);
	let latest = answers.last().map(|a| a.outcome);
	let tail = &answers[answers.len().saturating_sub(4)..];
	let moon_phase = tail.iter().filter(|a| a.outcome == Outcome::Right).count() as u8;
	GraphFactRecord {
		id: id.to_owned().into(),
		name: name.to_owned().into(),
		statement: stmt.to_owned().into(),
		topic_id: Some(topic.to_owned().into()),
		born: Some(born.to_owned().into()),
		in_lessons,
		answers,
		right,
		hinted,
		answered,
		rate,
		latest,
		moon_phase,
	}
}

fn prop(f: &GraphFactRecord, created_at: &str) -> GraphProposition {
	GraphProposition {
		id: f.id.clone(),
		name: f.name.clone(),
		statement: f.statement.clone(),
		aliases: Vec::new(),
		created_at: created_at.to_owned().into(),
		born: f.born.clone(),
	}
}

pub(super) fn populated_graph_fixture() -> GraphData {
	let now = clock::now_ms();
	let facts = vec![
		fact("f_sample", "t_basics", "Sample space", "The set $\\Omega$ of all possible outcomes of an experiment.", "src_notes", true, vec![ans(Outcome::Right, Some(now), Some(4)), ans(Outcome::Right, Some(now), Some(5))]),
		fact("f_axioms", "t_basics", "Kolmogorov axioms", "Probability is non-negative, normalized to 1, and countably additive.", "src_notes", true, vec![ans(Outcome::Right, Some(now), Some(4)), ans(Outcome::Right, Some(now), Some(4))]),
		fact("f_union", "t_basics", "Inclusion-exclusion", "For two events, $P(A \\cup B) = P(A) + P(B) - P(A \\cap B)$.", "src_notes", true, vec![ans(Outcome::Right, Some(now), Some(3))]),
		fact("f_indep", "t_basics", "Independence", "Events $A$ and $B$ are independent when $P(A \\cap B) = P(A)P(B)$.", "src_notes", false, vec![]),
		fact("f_cond", "t_bayes", "Conditional probability", "Defined as $P(A \\mid B) = \\frac{P(A \\cap B)}{P(B)}$ for $P(B) > 0$.", "chat_bayes", true, vec![ans(Outcome::Right, Some(now), Some(4)), ans(Outcome::Right, Some(now), Some(5)), ans(Outcome::Right, Some(now), Some(5))]),
		fact("f_total", "t_bayes", "Law of total probability", "Partitions $P(A) = \\sum_i P(A \\mid B_i) P(B_i)$ across disjoint $B_i$.", "chat_bayes", true, vec![ans(Outcome::Hinted, Some(now), Some(3)), ans(Outcome::Right, Some(now), Some(4))]),
		fact("f_bayes", "t_bayes", "Bayes' theorem", "Inverts conditioning: $P(A \\mid B) = \\frac{P(B \\mid A)P(A)}{P(B)}$.", "chat_bayes", true, vec![ans(Outcome::Wrong, Some(now), Some(5)), ans(Outcome::Right, Some(now), Some(4)), ans(Outcome::Right, Some(now), Some(4))]),
		fact("f_prior", "t_bayes", "Prior and posterior", "The prior $P(H)$ updates to posterior $P(H \\mid E)$ after observing evidence $E$.", "chat_bayes", true, vec![ans(Outcome::Wrong, Some(now), Some(4))]),
		fact("f_pmf", "t_rv", "Probability mass function", "Assigns $p_X(x) = P(X = x)$ for discrete random variables.", "src_notes", true, vec![ans(Outcome::Right, Some(now), Some(4))]),
		fact("f_cdf", "t_rv", "Cumulative distribution", "Defined as $F_X(x) = P(X \\le x)$, non-decreasing and right-continuous.", "src_notes", true, vec![ans(Outcome::Hinted, Some(now), Some(3))]),
		fact("f_pdf", "t_rv", "Probability density", "Integrates over intervals to give $P(a \\le X \\le b) = \\int_a^b f_X(x)\\,dx$.", "src_notes", false, vec![]),
		fact("f_exp", "t_exp", "Linearity of expectation", "$E[aX + bY] = aE[X] + bE[Y]$ holds even without independence.", "chat_exp", true, vec![ans(Outcome::Right, Some(now), Some(5)), ans(Outcome::Right, Some(now), Some(5))]),
		fact("f_var", "t_exp", "Variance identity", "$\\mathrm{Var}(X) = E[X^2] - (E[X])^2$.", "chat_exp", true, vec![ans(Outcome::Right, Some(now), Some(4)), ans(Outcome::Wrong, Some(now), Some(4))]),
		fact("f_cov", "t_exp", "Covariance", "Measures joint variability: $\\mathrm{Cov}(X, Y) = E[(X - \\mu_X)(Y - \\mu_Y)]$.", "chat_exp", true, vec![]),
		fact("f_lln", "t_clt", "Law of large numbers", "Sample averages converge to the expected value as $n \\to \\infty$.", "src_ch4", false, vec![]),
		fact("f_clt", "t_clt", "Central limit theorem", "Normalized sums of i.i.d. finite-variance variables converge to $\\mathcal{N}(0, 1)$.", "src_ch4", false, vec![]),
	];
	let topics = vec![
		GraphTopicRecord { id: "t_basics".into(), name: "Probability Basics".into(), members: vec!["f_sample".into(), "f_axioms".into(), "f_union".into(), "f_indep".into()], ungrouped: false, column: 0, status: TopicStatus::Strong, rate: Some(0.95), right: 5, hinted: 0, answered: 5, sure_misses: 0 },
		GraphTopicRecord { id: "t_bayes".into(), name: "Conditional & Bayes".into(), members: vec!["f_cond".into(), "f_total".into(), "f_bayes".into(), "f_prior".into()], ungrouped: false, column: 1, status: TopicStatus::Shaky, rate: Some(0.67), right: 6, hinted: 1, answered: 9, sure_misses: 2 },
		GraphTopicRecord { id: "t_rv".into(), name: "Random Variables".into(), members: vec!["f_pmf".into(), "f_cdf".into(), "f_pdf".into()], ungrouped: false, column: 1, status: TopicStatus::Shaky, rate: Some(0.75), right: 1, hinted: 1, answered: 2, sure_misses: 0 },
		GraphTopicRecord { id: "t_exp".into(), name: "Expectation & Variance".into(), members: vec!["f_exp".into(), "f_var".into(), "f_cov".into()], ungrouped: false, column: 2, status: TopicStatus::Shaky, rate: Some(0.75), right: 3, hinted: 0, answered: 4, sure_misses: 1 },
		GraphTopicRecord { id: "t_clt".into(), name: "Limit Theorems".into(), members: vec!["f_lln".into(), "f_clt".into()], ungrouped: false, column: 3, status: TopicStatus::Untested, rate: None, right: 0, hinted: 0, answered: 0, sure_misses: 0 },
	];
	let topic_links = vec![
		GraphTopicLink { from: "t_basics".into(), to: "t_bayes".into(), weight: 3 },
		GraphTopicLink { from: "t_basics".into(), to: "t_rv".into(), weight: 2 },
		GraphTopicLink { from: "t_rv".into(), to: "t_exp".into(), weight: 3 },
		GraphTopicLink { from: "t_bayes".into(), to: "t_exp".into(), weight: 1 },
		GraphTopicLink { from: "t_exp".into(), to: "t_clt".into(), weight: 2 },
	];
	let propositions: Vec<GraphProposition> = facts.iter().enumerate().map(|(i, f)| prop(f, &format!("2026-11-{:02}T10:00:00Z", 10 + (i % 15)))).collect();
	let chains = vec![
		GraphChainRecord { id: "arg_1".into(), premises: vec!["f_cond".into(), "f_total".into()], conclusion: "f_bayes".into() },
		GraphChainRecord { id: "arg_2".into(), premises: vec!["f_bayes".into()], conclusion: "f_prior".into() },
		GraphChainRecord { id: "arg_3".into(), premises: vec!["f_sample".into(), "f_axioms".into()], conclusion: "f_union".into() },
		GraphChainRecord { id: "arg_4".into(), premises: vec!["f_exp".into()], conclusion: "f_var".into() },
		GraphChainRecord { id: "arg_5".into(), premises: vec!["f_var".into(), "f_lln".into()], conclusion: "f_clt".into() },
	];
	let sessions = HashMap::from([
		("chat_bayes".to_owned(), "Conditional probability & Bayes".to_owned()),
		("chat_exp".to_owned(), "Expectation and variance drills".to_owned()),
	]);
	let file_sources = HashMap::from([
		("src_notes".to_owned(), "/notes/lecture-01-probability.pdf".to_owned()),
		("src_ch4".to_owned(), "/notes/chapter-04-limits.md".to_owned()),
	]);
	let topic_notes = HashMap::from([("t_bayes".into(), "/notes/Probability/Bayes' theorem.md".into())]);
	let topic_files = HashMap::from([(
		"t_bayes".into(),
		vec![
			GraphTopicFile { file_id: "f_lec1".into(), file_name: "Lecture 1 - Bayes Rule.pdf".into(), from_facts: true, can_build_facts: false },
			GraphTopicFile { file_id: "f_lec2".into(), file_name: "Lecture 2 - Conditional Independence.md".into(), from_facts: false, can_build_facts: true },
		],
	)]);
	GraphData {
		scope: Some(SPACE_ID.into()),
		grouping: false,
		min_facts_for_topics: 10,
		topics,
		topic_links,
		facts,
		snapshot: Some(GraphSnapshotView { propositions, chains, sessions, file_sources }),
		topic_notes,
		topic_files,
		vault_obsidian: true,
	}
}

/// Prepares the populated space Graph screen for `screens.rs`.
pub(super) fn prepare_space_graph(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), Read::Ready(populated_graph_fixture()), cx));
	});
	settle(cx, window);
}

/// Prepares the No-space Graph empty screen (showing Add files) for `screens.rs`.
pub(super) fn prepare_no_space_graph(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		let empty = GraphData {
			scope: None,
			grouping: false,
			min_facts_for_topics: 10,
			topics: Vec::new(),
			topic_links: Vec::new(),
			facts: Vec::new(),
			snapshot: Some(GraphSnapshotView::default()),
			topic_notes: HashMap::new(),
			topic_files: HashMap::new(),
			vault_obsidian: false,
		};
		graph.update(cx, |g, cx| g.set_fixture(None, Read::Ready(empty), cx));
	});
	settle(cx, window);
}

fn check_settled(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, class: crate::look::compose::Width, label: &str) {
	cx.background_executor.advance_clock(Duration::from_secs(2));
	cx.run_until_parked();
	settle(cx, window);
	let mut breaches = check_frame_rules(cx, window, class, false);
	breaches.extend(tab_order::check_reach(cx, window, frame));
	cx.background_executor.advance_clock(Duration::from_secs(2));
	cx.run_until_parked();
	settle(cx, window);
	let asked = frames_asked_at_rest(cx, window);
	if asked > 0 {
		breaches.push(format!("motion at rest: asked for {asked} frames after settling"));
	}
	assert!(breaches.is_empty(), "{label} ({class:?}):\n{}", breaches.join("\n"));
	// `frames_asked_at_rest` clears the drawn frame; render once so hitboxes stay ready for clicks.
	settle(cx, window);
}

#[test]
pub(super) fn graph_screens_and_interactions_pass_at_all_four_widths() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };

	// 1. Populated constellation + Topic panel + Fact panel across all 4 widths.
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place.clone());
		prepare_space_graph(&mut cx, window, &frame);
		check_settled(&mut cx, window, &frame, class, "graph-constellation");

		// Pick topic -> docked Topic pane (or full-room pane at narrow) with vault note button.
		cx.update(|cx| {
			let graph = frame.read(cx).graph().clone();
			graph.update(cx, |g, cx| g.pick_topic(Some("t_bayes".into()), cx));
		});
		check_settled(&mut cx, window, &frame, class, "graph-topic-pane");
		let note_id = ctl("graph", "topic-note-open");
		let has_note_btn = cx.update_window(window, |_, window, _| window.elements().iter().any(|el| el.path().last() == Some(&note_id))).unwrap();
		assert!(has_note_btn, "topic pane with a vault note must render the topic-note-open button ({class:?})");
		let file_chip_id = ctl("graph", "topic-file-chip-0");
		let build_btn_id = ctl("graph", "topic-build-facts");
		let (has_file_chip, has_build_btn) = cx
			.update_window(window, |_, window, _| {
				let els = window.elements();
				(els.iter().any(|el| el.path().last() == Some(&file_chip_id)), els.iter().any(|el| el.path().last() == Some(&build_btn_id)))
			})
			.unwrap();
		assert!(has_file_chip, "topic pane with linked files must render topic-file-chip-0 ({class:?})");
		assert!(has_build_btn, "topic pane with searchable linked files must render topic-build-facts ({class:?})");
		if (width - 1500.).abs() < 1. {
			let _ = headless::picture(&mut cx, window, "graph-topic-pane-1500");
			assert_picked_topic_framed(&mut cx, &frame, "t_bayes", "small-graph-1500");
		}
		if (width - 720.).abs() < 1. {
			let _ = headless::picture(&mut cx, window, "graph-topic-pane-narrow-720");
		}

		// Open Fact pane from topic moon.
		cx.update(|cx| {
			let graph = frame.read(cx).graph().clone();
			graph.update(cx, |g, cx| g.pick_fact("f_bayes".into(), cx));
		});
		check_settled(&mut cx, window, &frame, class, "graph-fact-pane");

		if (width - 1500.).abs() < 1. {
			let _ = headless::picture(&mut cx, window, "graph-constellation-detail-1500");
		}
	}

	// 2. Find highlight + All-facts chain table + Delete confirmation + Esc cascade at 1500x900.
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);

	// Open Find via ⌘F, type "Bayes", capture screenshot, verify Esc closes Find.
	cx.update_window(window, |_, window, cx| window.press("secondary-f", cx)).unwrap();
	settle(&mut cx, window);
	assert!(cx.update(|cx| frame.read(cx).graph().read(cx).find_open), "⌘F did not open Find on Graph");
	cx.update_window(window, |_, window, cx| window.input("Bayes", cx)).unwrap();
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-find-bayes");
	let find_query = cx.update(|cx| frame.read(cx).graph().read(cx).find_query.clone());
	assert_eq!(find_query, "Bayes", "typing in Find did not update find_query");
	let _ = headless::picture(&mut cx, window, "graph-find-1500");

	// Close Find via Esc and open All-facts chain table.
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert!(!cx.update(|cx| frame.read(cx).graph().read(cx).find_open), "Esc did not close Find on Graph");
	click_and_settle(&mut cx, window, ctl("graph", "all-facts"));
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| {
			g.toggle_cluster("chat_bayes".to_owned(), cx);
			g.toggle_chain("arg_1".to_owned(), cx);
			g.toggle_chain_nodes(vec!["f_cond".to_owned(), "f_total".to_owned(), "f_bayes".to_owned()], true, cx);
		});
	});
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-all-facts");
	let _ = headless::picture(&mut cx, window, "graph-all-facts-1500");

	// Open Delete confirmation dialog and confirm deletion of selected facts.
	click_and_settle(&mut cx, window, ctl("graph", "chains-delete"));
	settle(&mut cx, window);
	let remaining_before = cx.update(|cx| frame.read(cx).graph().read(cx).data.ready().map_or(0, |d| d.facts.len()));
	assert_eq!(remaining_before, 16);
	click_and_settle(&mut cx, window, ctl("graph-delete", "confirm"));
	cx.background_executor.advance_clock(Duration::from_secs(1));
	cx.run_until_parked();
	settle(&mut cx, window);
	let remaining_after = cx.update(|cx| frame.read(cx).graph().read(cx).data.ready().map_or(0, |d| d.facts.len()));
	assert_eq!(remaining_after, 13);

	// Closing chains while selection is populated leaves chains_open false and caches scene cleanly.
	cx.update_window(window, |_, window, cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| {
			g.chain_selection.insert("f_bayes".to_owned());
			g.close_chains(window, cx);
		});
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		!g.chains_open && g.scene_cache.borrow().is_some()
	}));

	// 3. No-space Graph empty state with Add files across narrow + wide.
	for (width, class) in [WIDTHS[0], WIDTHS[2]] {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::Graph);
		prepare_no_space_graph(&mut cx, window, &frame);
		check_settled(&mut cx, window, &frame, class, "graph-no-space-empty");
	}

	// 4. Paper light theme screenshot of Graph topic pane with locally linked files.
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph });
	cx.update(|cx| crate::look::apply_appearance(&AppearanceSpec { background: Some(PAPER_HEX.into()), ..Default::default() }, cx));
	prepare_space_graph(&mut cx, window, &frame);
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.pick_topic(Some("t_bayes".into()), cx));
	});
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-topic-pane-paper");
	let _ = headless::picture(&mut cx, window, "graph-topic-pane-paper-1500");
}

#[test]
fn tab_reaches_the_picture_the_arrows_move_between_topics_and_enter_opens_one() {
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	let graph = cx.update(|cx| frame.read(cx).graph().clone());
	let keys = cx.update(|cx| graph.read(cx).keys.clone());
	let press = |cx: &mut HeadlessAppContext, key: &str| {
		cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(cx, window);
	};
	for _ in 0..60 {
		if cx.update_window(window, |_, window, _| keys.is_focused(window)).unwrap() {
			break;
		}
		press(&mut cx, "tab");
	}
	assert!(cx.update_window(window, |_, window, _| keys.is_focused(window)).unwrap(), "Tab did not reach the picture");
	let lit = cx.update(|cx| graph.read(cx).keyed_topic.clone());
	let moved = ["right", "down", "left", "up"].into_iter().find_map(|key| {
		press(&mut cx, key);
		cx.update(|cx| graph.read(cx).keyed_topic.clone()).filter(|now| Some(now) != lit.as_ref())
	});
	assert!(moved.is_some(), "no arrow moved to another topic");
	press(&mut cx, "enter");
	assert_eq!(cx.update(|cx| graph.read(cx).selected_topic.clone()), moved, "Enter did not open the lit topic");
}

const LARGE_TOPIC_NAMES: [&str; 45] = [
	"C Fundamentals", "Pointers & Addresses", "Arrays & Strings", "Memory Layout", "Dynamic Allocation",
	"Structs & Unions", "Linked Lists", "Binary Trees", "Hash Tables", "Stack Frames",
	"x86-64 Assembly", "CPU Caching", "Virtual Memory", "Processes & Fork", "Signals & Handlers",
	"Pipes & Redirection", "Network Sockets", "Concurrency & Locks", "Binary Representation", "Two's Complement",
	"Bitwise Operations", "Floating Point", "Endianness", "ASCII & Unicode", "UTF-8 Encoding",
	"Shell & Bash", "Makefiles", "Preprocessing", "Compilation Stages", "Static & Dynamic Linking",
	"GDB Debugging", "Valgrind & Leaks", "File Descriptors", "Buffered I/O", "HTTP Basics",
	"DNS Resolution", "Heap Allocators", "Fragmentation", "Signal Safety", "Git Workflows",
	"POSIX Permissions", "Regular Expressions", "Unit Testing", "Profiling Tools", "C Preprocessor Macros",
];
const LARGE_TOPIC_COUNTS: [usize; 45] = [
	16, 14, 18, 12, 11, 15, 13, 9, 10, 14, 17, 12, 8, 11, 15, 13, 10, 9, 12, 16, 11, 8, 14, 10, 12,
	13, 9, 11, 15, 12, 10, 8, 13, 14, 11, 9, 12, 10, 11, 8, 14, 10, 12, 9, 17,
];

fn large_space_graph_fixture() -> GraphData {
	let now = clock::now_ms();
	let mut topics = Vec::with_capacity(LARGE_TOPIC_NAMES.len());
	let mut facts = Vec::with_capacity(538);
	for (i, (&name, &count)) in LARGE_TOPIC_NAMES.iter().zip(LARGE_TOPIC_COUNTS.iter()).enumerate() {
		let tid = format!("t_{i:02}");
		let mut members = Vec::with_capacity(count);
		let status = match i % 5 {
			0 => TopicStatus::Strong,
			1 | 2 => TopicStatus::Shaky,
			3 => TopicStatus::Weak,
			_ => TopicStatus::Untested,
		};
		for m in 0..count {
			let fid = format!("f_{i:02}_{m:02}");
			members.push(fid.clone().into());
			let answers = match status {
				TopicStatus::Strong => vec![ans(Outcome::Right, Some(now), Some(4)), ans(Outcome::Right, Some(now), Some(5))],
				TopicStatus::Shaky if m % 2 == 0 => vec![ans(Outcome::Right, Some(now), Some(4)), ans(Outcome::Wrong, Some(now), Some(4))],
				TopicStatus::Shaky => vec![ans(Outcome::Hinted, Some(now), Some(3))],
				TopicStatus::Weak => vec![ans(Outcome::Wrong, Some(now), Some(4)), ans(Outcome::Wrong, Some(now), Some(3))],
				TopicStatus::Untested => Vec::new(),
			};
			facts.push(fact(&fid, &tid, &format!("{name} fact {}", m + 1), "Core systems concept.", "src_cse29", status != TopicStatus::Untested, answers));
		}
		let (rate, right, answered) = match status {
			TopicStatus::Strong => (Some(0.92), count, count),
			TopicStatus::Shaky => (Some(0.65), count / 2, count),
			TopicStatus::Weak => (Some(0.25), count / 4, count),
			TopicStatus::Untested => (None, 0, 0),
		};
		topics.push(GraphTopicRecord {
			id: tid.into(),
			name: name.into(),
			members,
			ungrouped: false,
			column: (i % 5) as i32,
			status,
			rate,
			right,
			hinted: 0,
			answered,
			sure_misses: 0,
		});
	}
	let link = |a: usize, b: usize, w: u32| GraphTopicLink { from: format!("t_{a:02}").into(), to: format!("t_{b:02}").into(), weight: w };
	let topic_links = vec![
		// Main systems component (0..18)
		link(0, 1, 3), link(1, 2, 3), link(1, 3, 2), link(3, 4, 3), link(1, 5, 2), link(4, 6, 2), link(6, 7, 2), link(5, 8, 2),
		link(3, 9, 3), link(9, 10, 3), link(3, 11, 2), link(11, 12, 3), link(12, 13, 2), link(13, 14, 2), link(13, 15, 2), link(15, 16, 2), link(13, 17, 2),
		// Data representation component (18..25)
		link(18, 19, 3), link(18, 20, 3), link(19, 21, 2), link(18, 22, 2), link(22, 23, 2), link(23, 24, 3),
		// Build & tooling component (25..32)
		link(25, 26, 2), link(26, 27, 2), link(27, 28, 3), link(28, 29, 3), link(28, 30, 2), link(30, 31, 2),
		// Disconnected pairs (32..39)
		link(32, 33, 2), link(34, 35, 2), link(36, 37, 2), link(37, 38, 1),
	];
	GraphData {
		scope: Some(SPACE_ID.into()),
		grouping: false,
		min_facts_for_topics: 10,
		topics,
		topic_links,
		facts,
		snapshot: Some(GraphSnapshotView::default()),
		topic_notes: HashMap::new(),
		topic_files: HashMap::new(),
		vault_obsidian: false,
	}
}

fn zoom_is_disabled(cx: &mut HeadlessAppContext, window: AnyWindowHandle, thing: &str) -> bool {
	let id = ctl("graph", thing);
	cx.update_window(window, |_, window, _| window.elements().iter().find(|el| el.path().last() == Some(&id)).and_then(|el| el.disabled()) == Some(true)).unwrap()
}

fn settle_flight(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.background_executor.advance_clock(Duration::from_secs(1));
	cx.run_until_parked();
	settle(cx, window);
}

#[test]
fn graph_zoom_controls_step_and_reset_cleanly() {
	let pictures = std::env::var_os(super::GS_LAYOUT_PICTURES).is_some();
	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place);
	prepare_space_graph(&mut cx, window, &frame);
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-zoom-load");

	assert!(zoom_is_disabled(&mut cx, window, "zoom-out"), "zoom-out must be disabled at 100%");
	assert!(zoom_is_disabled(&mut cx, window, "zoom-reset"), "zoom-reset must be disabled at 100%");
	assert!(!zoom_is_disabled(&mut cx, window, "zoom-in"), "zoom-in must be enabled at 100%");
	if pictures {
		let _ = headless::picture(&mut cx, window, "graph-small-load-1500");
	}

	click_and_settle(&mut cx, window, ctl("graph", "zoom-in"));
	settle_flight(&mut cx, window);
	let z1 = cx.update(|cx| frame.read(cx).graph().read(cx).cam.map_or(1., |c| c.z));
	assert!(z1 > 1.2, "zoom-in did not zoom camera in: z={z1}");
	assert!(!zoom_is_disabled(&mut cx, window, "zoom-out"), "zoom-out must enable after zooming in");
	assert!(!zoom_is_disabled(&mut cx, window, "zoom-reset"), "zoom-reset must enable after zooming in");
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-zoom-step-1");

	click_and_settle(&mut cx, window, ctl("graph", "zoom-in"));
	settle_flight(&mut cx, window);
	let z2 = cx.update(|cx| frame.read(cx).graph().read(cx).cam.map_or(1., |c| c.z));
	assert!(z2 > z1 + 0.1, "second zoom-in did not increase zoom: z1={z1}, z2={z2}");
	if pictures {
		let _ = headless::picture(&mut cx, window, "graph-small-zoomed-1500");
	}

	click_and_settle(&mut cx, window, ctl("graph", "zoom-out"));
	settle_flight(&mut cx, window);
	let z3 = cx.update(|cx| frame.read(cx).graph().read(cx).cam.map_or(1., |c| c.z));
	assert!(z3 < z2 - 0.1 && z3 >= 1., "zoom-out did not step camera back out: z2={z2}, z3={z3}");

	click_and_settle(&mut cx, window, ctl("graph", "zoom-reset"));
	settle_flight(&mut cx, window);
	let z_reset = cx.update(|cx| frame.read(cx).graph().read(cx).cam.map_or(1., |c| c.z));
	assert!(z_reset <= 1.001, "zoom-reset did not return to 100%: z={z_reset}");
	assert!(zoom_is_disabled(&mut cx, window, "zoom-out"), "zoom-out must disable again after reset");
	assert!(zoom_is_disabled(&mut cx, window, "zoom-reset"), "zoom-reset must disable again after reset");
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-zoom-reset");

	// Bare +, =, -, 0 keys work immediately on the Graph page without Tabbing into the canvas.
	cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.take_keys(window, cx))).unwrap();
	let press_and_fly = |cx: &mut HeadlessAppContext, key: &str| {
		cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
		settle_flight(cx, window);
		cx.update(|cx| frame.read(cx).graph().read(cx).cam.map_or(1., |c| c.z))
	};
	let zk1 = press_and_fly(&mut cx, "+");
	assert!(zk1 > 1.2, "bare '+' did not zoom in without canvas focus: z={zk1}");
	let zk2 = press_and_fly(&mut cx, "=");
	assert!(zk2 > zk1 + 0.1, "bare '=' did not zoom in further: zk1={zk1}, zk2={zk2}");
	let zk3 = press_and_fly(&mut cx, "-");
	assert!(zk3 < zk2 - 0.1 && zk3 >= 1., "bare '-' did not zoom out: zk2={zk2}, zk3={zk3}");
	let zk0 = press_and_fly(&mut cx, "0");
	assert!(zk0 <= 1.001, "bare '0' did not reset to 100%: z={zk0}");

	// While Find input has focus, typing '+', '-', '0' goes to the input instead of zooming.
	cx.update_window(window, |_, window, cx| window.press("secondary-f", cx)).unwrap();
	settle(&mut cx, window);
	let z_find = press_and_fly(&mut cx, "+");
	assert!(z_find <= 1.001, "typing '+' while Find is open must not zoom the graph: z={z_find}");
}

#[test]
fn graph_large_space_is_compact_and_renders_cleanly() {
	let pictures = std::env::var_os(super::GS_LAYOUT_PICTURES).is_some();
	let fixture = large_space_graph_fixture();
	assert_eq!(fixture.topics.len(), 45);
	assert_eq!(fixture.facts.len(), 538);

	let place = Place::Space { id: SPACE_ID.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place.clone());
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), Read::Ready(fixture.clone()), cx));
	});
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-large-45-load");

	let (scale, avg_diam) = cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		let scene = g.last_scene.borrow();
		let s = scene.as_ref().expect("large graph rendered a cached scene");
		let avg_d = s.sky.clusters.iter().map(|k| 2. * k.r * s.frame.scale).sum::<f32>() / s.sky.clusters.len().max(1) as f32;
		(s.frame.scale, avg_d)
	});
	assert!(scale >= 0.45, "45-topic graph initial scale {scale:.3} is too small");
	assert!(avg_diam >= 22., "45-topic graph average cluster diameter {avg_diam:.1}px is too small");
	if pictures {
		let _ = headless::picture(&mut cx, window, "graph-large-45-load-1500");
	}

	click_and_settle(&mut cx, window, ctl("graph", "zoom-in"));
	settle_flight(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("graph", "zoom-in"));
	settle_flight(&mut cx, window);
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-large-45-zoomed");
	if pictures {
		let _ = headless::picture(&mut cx, window, "graph-large-45-zoomed-1500");
	}

	// Picking a topic on the 45-topic graph must frame that cluster cleanly above the bottom slip,
	// never flying off into empty void with 0 topics / 0 facts in view.
	cx.update(|cx| {
		let graph = frame.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.pick_topic(Some("t_03".into()), cx));
	});
	settle_flight(&mut cx, window);
	check_settled(&mut cx, window, &frame, crate::look::compose::Width::Wide, "graph-large-45-pick-topic");
	assert_picked_topic_framed(&mut cx, &frame, "t_03", "large-45-graph-1500");
	let _ = headless::picture(&mut cx, window, "graph-large-45-pick-topic-1500");

	// Narrow 640px check ensures foot bar counts and zoom controls never overlap or clip.
	let (mut cx_n, window_n, frame_n) = open_in(size(px(640.), px(HEIGHT)), |_| views::with_data(clock::now_ms()), place);
	cx_n.update(|cx| {
		let graph = frame_n.read(cx).graph().clone();
		graph.update(cx, |g, cx| g.set_fixture(Some(SPACE_ID.into()), Read::Ready(fixture), cx));
	});
	check_settled(&mut cx_n, window_n, &frame_n, crate::look::compose::Width::Narrow, "graph-large-45-narrow");
	if pictures {
		let _ = headless::picture(&mut cx_n, window_n, "graph-large-45-narrow-640");
	}
}

fn assert_picked_topic_framed(cx: &mut HeadlessAppContext, frame: &Entity<Frame>, topic_id: &str, label: &str) {
	cx.update(|cx| {
		let g = frame.read(cx).graph().read(cx);
		let cam = g.cam.expect("graph camera settled");
		let scene = g.last_scene.borrow();
		let s = scene.as_ref().expect("graph rendered a scene");
		let cluster = s.sky.clusters.iter().find(|c| c.topic_id.as_str() == topic_id).expect("picked cluster exists");
		let proj = crate::derive::graph::project(cam, s.frame);
		let (sx, sy) = proj.screen(cluster.cx, cluster.cy);
		assert!(
			sx > 20. && sx < s.frame.w - 20. && sy > 20. && sy < s.frame.h - 20.,
			"{label}: picked cluster {topic_id} projected outside visible canvas: ({sx:.1}, {sy:.1}) in {}x{} (cam={cam:?})",
			s.frame.w,
			s.frame.h,
		);
		let facts = g.data.ready().expect("graph data ready");
		let by_id: HashMap<&str, &GraphFactRecord> = facts.facts.iter().map(|f| (f.id.as_ref(), f)).collect();
		let fig_places = Some(&s.figures.places);
		let in_view = crate::derive::graph_figures::count_in_view(&s.sky, crate::derive::graph::view_rect(cam, s.frame, 0.), &by_id, fig_places);
		assert!(in_view.topics >= 1 && in_view.facts >= 1, "{label}: picked cluster {topic_id} had empty in_view {in_view:?}");
	});
}
