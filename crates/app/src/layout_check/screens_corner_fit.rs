//! How a corner card sits on the page and how it is made, in the owner's short window and four more
//! sizes, with short and long names: the card stands in the window's bottom right corner, whole or as
//! its title, the page beside it runs on whole under it to the page's foot, and every card's title,
//! rows and keys start at one left edge inside equal sides, its keys whole with the longest teacher's
//! name.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, px, size};
use gs_base::clock;
use gs_base::time::{DAY_MS, HOUR_MS, iso};
use gs_core::spaces::space_gaps::Gap;
use gs_core::spaces::work_weight::WeightTier;
use gs_json::json;

use super::reach::{every_key_clears_the_corner, open_the_corner_card};
use super::rules::{self, Found};
use super::{open_in, settle, views};
use crate::derive::search::LessonSummary;
use crate::derive::space_dialog::{SpaceCheckCard, SpaceCheckOffer};
use crate::frame::Frame;
use crate::headless;
use crate::kit::reg;
use crate::look::ActiveLook as _;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::files::parse_space_file;
use crate::records::progress::{SpaceProgress, SpaceProgressExtras};
use crate::records::spaces::Space;
use crate::updater::{UpdateSnapshot, UpdateStatus};

/// The owner's short window, then short to very wide.
const SIZES: [(f32, f32); 6] = [(760., 560.), (900., 600.), (1280., 720.), (1440., 900.), (1720., 1000.), (2200., 1200.)];
const CSE21: &str = "spc_cse21";
/// The space's name and the teacher's: as the owner has them, and long.
const NAMES: [(&str, &str); 2] = [("CSE 21", "Claude"), ("CSE 21 Mathematics for Algorithms and Systems Analysis", "Quigley")];
/// A teacher's name as long as Settings lets it be, 40 characters.
const LONGEST_TEACHER: &str = "Professor Bartholomew Montgomery Quigley";

fn space(id: &str) -> Place {
	Place::Space { id: id.into(), page: SpacePage::Progress }
}

/// The shared feed with a space named `name` whose last deadline, its Final, was 4 days ago, so its
/// page names no deadline and its corner says "Nothing coming up in <name>". The teacher is
/// `teacher`. The space has a lesson to go on with, reviews due, a chat and a file, so its panel
/// holds every part. Late deadlines elsewhere wait in the corner of other pages while `late`.
fn nothing_coming_up(name: &str, teacher: &str, late: bool) -> Snapshot {
	let now = clock::now_ms();
	let mut data = views::with_data(now);
	if let Read::Ready(spaces) = &mut data.spaces {
		spaces.push(Space::from_summary(&json!({ "id": CSE21, "name": name, "color": 4 })));
	}
	if let Read::Ready(lists) = &mut data.deadlines {
		lists.gaps = vec![Gap {
			space_id: CSE21.to_owned(),
			key: format!("{CSE21}:dl_final:recent"),
			title: format!("Nothing coming up in {name}"),
			line: "Final was the last, 4 days ago.".to_owned(),
			kind: None,
			day: None,
			name: None,
			label: None,
			answer: "Nothing new".to_owned(),
			close: false,
			agent_line: String::new(),
		}];
	}
	if !late {
		views::nothing_overdue(&mut data);
	}
	let title = "Strong induction on recurrences";
	let lesson = json!({ "chatId": "chat_induction", "title": title, "kind": "study", "updatedAt": iso(now - 2 * HOUR_MS), "unfinished": true, "step": { "done": 2, "total": 5 }, "answers": [] });
	let payload = json!({ "overall": { "counts": { "strong": 6, "shaky": 3, "weak": 1 } }, "files": [{}], "lessons": [lesson] });
	let file = parse_space_file(&json!({
		"id": "f_hw7", "name": "Homework 7: recurrences.pdf", "relPath": "Homework 7: recurrences.pdf",
		"kind": "homework", "origin": "folder", "status": "ready", "addedAt": iso(now - DAY_MS)
	}));
	let progress = SpaceProgress::from_payload(&payload).with_record(None, None, SpaceProgressExtras { due_reviews: 3, space_files: vec![file], ..Default::default() });
	data.progress.insert(CSE21.into(), Read::Ready(progress));
	if let Read::Ready(chats) = &mut data.lessons {
		chats.push(LessonSummary { id: "chat_induction".into(), title: title.into(), space_id: Some(CSE21.into()), updated_at: iso(now - 2 * HOUR_MS).into(), folder: None });
	}
	data.teacher = Read::Ready(teacher.into());
	data
}

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

fn found(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<Found> {
	cx.update_window(window, |_, window, _| Found::all(&window.elements())).unwrap()
}

/// The page beside a corner card is never cut at the card's top edge. The rule
/// (`rules::cut_at_the_cards`): a part of the page laid out across the card's top edge and drawn is
/// shown below that edge too, so no clip of the page ends at the card. Asked on the space's page
/// under its teacher's card, with both names and with a file open beside it, and under the overdue
/// card on every other page that keeps room at its foot for the card (Settings, a deadline, a plugin
/// tab, another space's page), at every size; at the end of each page's scroll every key of it still
/// clears the card.
#[test]
fn the_page_beside_a_corner_card_is_never_cut_at_its_top_edge() {
	let mut breaches = Vec::new();
	for (w, h) in SIZES {
		let mut pages: Vec<(String, Snapshot, Place, &str)> = NAMES
			.iter()
			.enumerate()
			.map(|(at, (name, teacher))| (format!("{}-space", ["short", "long"][at]), nothing_coming_up(name, teacher, false), space(CSE21), "gap-notice"))
			.collect();
		for (what, place) in [("settings", Place::Settings), ("deadline", Place::Deadline("dl_mid".into())), ("other-space", space("spc_span"))] {
			pages.push((format!("late-{what}"), nothing_coming_up(NAMES[0].0, NAMES[0].1, true), place, "overdue-notice"));
		}
		pages.push(("plugin".to_owned(), nothing_coming_up(NAMES[0].0, NAMES[0].1, false), Place::Plugin { space: CSE21.into(), plugin: "probe".into() }, "gap-notice"));
		pages.push(("file".to_owned(), nothing_coming_up(NAMES[0].0, NAMES[0].1, false), space(CSE21), "gap-notice"));
		for (what, data, place, card) in pages {
			let (mut cx, window, frame) = open_in(size(px(w), px(h)), move |_| data, place);
			if what == "file" {
				cx.update(|cx| frame.update(cx, |frame, cx| frame.open_right_file(CSE21.into(), "f_hw7".into(), 1, false, cx)));
			}
			settle(&mut cx, window);
			headless::save_picture(&mut cx, window, &format!("corner-fit-{what}-{w}x{h}"));
			if what == "file" {
				assert!(shows(&mut cx, window, reg("corner-title")), "file at {w}x{h}: an open file must keep the corner card in its title row");
			} else {
				assert!(shows(&mut cx, window, reg(card)) || shows(&mut cx, window, reg("corner-title")), "{what} at {w}x{h}: the {card} card is not up, whole or as its title");
			}
			breaches.extend(rules::cut_at_the_cards(&found(&mut cx, window)).into_iter().map(|breach| format!("{what} at {w}x{h}: {breach}")));
			every_key_clears_the_corner(&mut cx, window);
		}
	}
	assert!(breaches.is_empty(), "the page is cut at a corner card's top edge:\n{}", breaches.join("\n"));
}

/// Where the teacher's card stands in a window `w` by `h`, `when`: a breach unless it is as far in
/// from the right edge as from the foot.
fn off_the_corner(cx: &mut HeadlessAppContext, window: AnyWindowHandle, (w, h): (f32, f32), when: &str) -> Option<String> {
	let card = cx.update_window(window, |_, window, _| window.find(reg("corner-card")).bounds()).unwrap();
	let (right, bottom) = (w - f32::from(card.right()), h - f32::from(card.bottom()));
	((right - bottom).abs() > 0.5 || right <= 0.).then(|| format!("{w}x{h} {when}: the card stands {right:.1} in from the right edge and {bottom:.1} up from the foot"))
}

/// The corner card stands in the window's bottom right corner, as far in from the right edge as up
/// from the foot, at every size, and holds to the corner in the first frame after the window takes
/// a new size, with no lag behind it.
#[test]
fn the_corner_card_stands_in_the_bottom_right_corner_as_the_window_is_resized() {
	let (mut cx, window, _) = open_in(size(px(SIZES[0].0), px(SIZES[0].1)), |_| nothing_coming_up(NAMES[0].0, NAMES[0].1, false), space(CSE21));
	settle(&mut cx, window);
	let mut breaches = Vec::new();
	for (at, (w, h)) in SIZES.into_iter().enumerate() {
		if at > 0 {
			super::resize(&mut cx, window, size(px(w), px(h)));
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
			breaches.extend(off_the_corner(&mut cx, window, (w, h), "in the first frame at its new size"));
			settle(&mut cx, window);
		}
		headless::save_picture(&mut cx, window, &format!("corner-card-in-the-corner-{w}x{h}"));
		breaches.extend(off_the_corner(&mut cx, window, (w, h), "at rest"));
	}
	assert!(breaches.is_empty(), "the corner card is not in the window's bottom right corner:\n{}", breaches.join("\n"));
}

/// Raises the other kinds of corner card on `frame`: the update banner or the old setup's card on a
/// page no upkeep card wants, or a space check's offer or its result in place of the teacher's card.
fn raise(kind: &str, frame: &Entity<Frame>, cx: &mut HeadlessAppContext) {
	cx.update(|cx| {
		frame.update(cx, |frame, cx| match kind {
			"update" => frame.set_update_snapshot_fixture(Some(UpdateSnapshot { status: UpdateStatus::Downloaded, version: Some("0.6.87".to_owned()), percent: None, revision: 1 }), cx),
			"old-setup" => frame.set_old_setup_fixture(true, false, cx),
			"check" => frame.push_space_check(
				SpaceCheckCard { run: "chk_1".into(), space_id: CSE21.into(), lines: vec!["Added Homework 8".into(), "Moved the Final review to Friday".into()], said: Some("Read the new syllabus.".into()) },
				cx,
			),
			"offer" => frame.set_check_offers(
				vec![SpaceCheckOffer { space_id: CSE21.into(), title: "Check CSE 21".into(), tier: WeightTier::Medium, scope: "3 items, ~14k tokens".into(), reasons: vec!["New slides since the last check".into()] }],
				cx,
			),
			_ => {}
		});
	});
}

/// Every corner card is made one way (`rules::cards_made_one_way`): its title is at the section
/// size, the left edge of its keys' row and what its rows hold start at its title's left edge within
/// half a point, its rows reach out past its sides by the same reach, its sides are equal within
/// half a point, its keys stay on one row, and no key reaches past a side; no text of it runs out of
/// its key or its card (rule 3). Asked of each kind of card at every size, as it rests (whole, or as
/// its title row, whose title stands the card's padding in from its left edge and clear of its
/// trailing expand chevron) and opened: the teacher's card with each name, with a long teacher's
/// name and with the longest 40-character name Settings takes (whose variable-name key truncates on
/// one line via `corner_card::fit_key` so both keys stay on one row), and asking whether the space
/// is over; the overdue card for one deadline and for two; a space check's offer, and its result
/// with the longest name; and the update banner and the old setup's card.
#[test]
fn every_corner_cards_keys_and_rows_start_at_its_titles_left_edge_inside_equal_sides() {
	assert_eq!(LONGEST_TEACHER.chars().count(), 40, "the longest teacher's name is not 40 characters");
	let mut breaches = Vec::new();
	for (w, h) in SIZES {
		let mut cases: Vec<(String, Snapshot, Place, &str, &str)> = NAMES
			.iter()
			.chain(&[("CSE 21", "Professor Quigley"), ("CSE 21", LONGEST_TEACHER)])
			.map(|(name, teacher)| (format!("gap-{teacher}"), nothing_coming_up(name, teacher, false), space(CSE21), "", "gap-notice"))
			.collect();
		let mut over = nothing_coming_up(NAMES[0].0, NAMES[0].1, false);
		if let Read::Ready(lists) = &mut over.deadlines {
			lists.gaps[0].title = "Is CSE 21 over?".to_owned();
			lists.gaps[0].answer = "Still going".to_owned();
			lists.gaps[0].close = true;
		}
		cases.push(("gap-over".to_owned(), over, space(CSE21), "", "gap-notice"));
		cases.push(("overdue-one".to_owned(), nothing_coming_up(NAMES[0].0, NAMES[0].1, true), Place::Settings, "", "overdue-notice"));
		let mut two = nothing_coming_up(NAMES[0].0, NAMES[0].1, true);
		if let Read::Ready(lists) = &mut two.deadlines {
			let lab = json!({ "id": "dl_lab3", "spaceId": "spc_span", "spaceName": "Spanish", "name": "Oral presentation", "kind": "project", "date": gs_core::spaces::today_note::local_day(clock::now_ms() - DAY_MS) });
			lists.open.push(crate::records::deadlines::Deadline::from_record(&lab));
		}
		cases.push(("overdue-two".to_owned(), two, Place::Settings, "", "overdue-notice"));
		for (kind, place, card) in [("update", Place::Settings, "update-banner"), ("old-setup", Place::Settings, "old-setup-notice"), ("check", space(CSE21), "space-notice"), ("offer", space(CSE21), "space-notice")] {
			cases.push((kind.to_owned(), nothing_coming_up(NAMES[0].0, NAMES[0].1, false), place, kind, card));
		}
		cases.push(("check-longest-name".to_owned(), nothing_coming_up(NAMES[0].0, LONGEST_TEACHER, false), space(CSE21), "check", "space-notice"));
		for (what, data, place, kind, card) in cases {
			let (mut cx, window, frame) = open_in(size(px(w), px(h)), move |_| data, place);
			raise(kind, &frame, &mut cx);
			settle(&mut cx, window);
			let (title_line, body_line, padding, title_row_h) = cx.update(|cx| {
				let tokens = &cx.look().tokens;
				(f32::from(tokens.type_.section.line), f32::from(tokens.type_.body.line), f32::from(tokens.card.padding), f32::from(tokens.size.title_row))
			});
			// As it rests, whole or as its title, and then opened whole.
			for form in ["at rest", "opened"] {
				if form == "opened" {
					open_the_corner_card(&mut cx, window);
				}
				headless::save_picture(&mut cx, window, &format!("corner-card-{what}-{}{w}x{h}", if form == "opened" { "opened-" } else { "" }));
				let found = found(&mut cx, window);
				breaches.extend(rules::cards_made_one_way(&found, title_line, body_line, padding, title_row_h).into_iter().map(|breach| format!("{what} {form} at {w}x{h}: {breach}")));
				breaches.extend(rules::no_text_cut_off(&rules::within(found, "reg:corner-card")).into_iter().map(|breach| format!("{what} {form} at {w}x{h}: {breach}")));
			}
			assert!(shows(&mut cx, window, reg(card)), "{what} at {w}x{h}: the {card} card is not up once opened");
		}
	}
	assert!(breaches.is_empty(), "a corner card is not made the one way:\n{}", breaches.join("\n"));
}

/// At 150% text zoom, opened two-key corner cards keep both keys on one row inside the card's
/// sides via `corner_card::fit_key`, and a space check offer's long scope wraps cleanly instead of
/// overflowing its card.
#[test]
fn zoomed_opened_corner_cards_keep_single_row_keys_and_wrapped_scope() {
	let mut breaches = Vec::new();
	let mut over = nothing_coming_up(NAMES[0].0, NAMES[0].1, false);
	if let Read::Ready(lists) = &mut over.deadlines {
		lists.gaps[0].title = "Is CSE 21 over?".to_owned();
		lists.gaps[0].answer = "Still going".to_owned();
		lists.gaps[0].close = true;
	}
	let cases = [
		("old-setup", nothing_coming_up(NAMES[0].0, NAMES[0].1, false), Place::Settings, "old-setup", "old-setup-notice"),
		("update", nothing_coming_up(NAMES[0].0, NAMES[0].1, false), Place::Settings, "update", "update-banner"),
		("gap-short", nothing_coming_up(NAMES[0].0, NAMES[0].1, false), space(CSE21), "", "gap-notice"),
		("gap-longest", nothing_coming_up(NAMES[0].0, LONGEST_TEACHER, false), space(CSE21), "", "gap-notice"),
		("gap-over", over, space(CSE21), "", "gap-notice"),
		("overdue", nothing_coming_up(NAMES[0].0, NAMES[0].1, true), Place::Settings, "", "overdue-notice"),
		("offer-long-scope", nothing_coming_up(NAMES[0].0, NAMES[0].1, false), space(CSE21), "offer-long", "space-notice"),
	];
	for (what, data, place, kind, card) in cases {
		let (mut cx, window, frame) = open_in(size(px(900.), px(600.)), move |_| data, place);
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_text_size(1.5, cx)));
		if kind == "offer-long" {
			cx.update(|cx| {
				frame.update(cx, |frame, cx| {
					frame.set_check_offers(
						vec![SpaceCheckOffer {
							space_id: CSE21.into(),
							title: "Check CSE 21".into(),
							tier: WeightTier::Medium,
							scope: "12 items across 4 lectures and 3 problem sets, ~48k tokens".into(),
							reasons: vec!["New slides since the last check".into()],
						}],
						cx,
					);
				});
			});
		} else {
			raise(kind, &frame, &mut cx);
		}
		settle(&mut cx, window);
		let (title_line, body_line, padding, title_row_h) = cx.update(|cx| {
			let tokens = &cx.look().tokens;
			(f32::from(tokens.type_.section.line), f32::from(tokens.type_.body.line), f32::from(tokens.card.padding), f32::from(tokens.size.title_row))
		});
		open_the_corner_card(&mut cx, window);
		headless::save_picture(&mut cx, window, &format!("corner-card-zoom-150-{what}-900x600"));
		let found = found(&mut cx, window);
		assert!(shows(&mut cx, window, reg(card)), "{what} at 150% zoom: {card} is not up once opened");
		breaches.extend(rules::cards_made_one_way(&found, title_line, body_line, padding, title_row_h).into_iter().map(|breach| format!("{what} at 150% zoom: {breach}")));
		breaches.extend(rules::no_text_cut_off(&rules::within(found, "reg:corner-card")).into_iter().map(|breach| format!("{what} at 150% zoom: {breach}")));
	}
	assert!(breaches.is_empty(), "a zoomed corner card overflowed:\n{}", breaches.join("\n"));
}

/// A space check's offer names its weight beside its title, level with the title's first line.
#[test]
fn a_check_offers_weight_stands_level_with_its_title() {
	let data = nothing_coming_up(NAMES[0].0, NAMES[0].1, false);
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), move |_| data, space(CSE21));
	raise("offer", &frame, &mut cx);
	settle(&mut cx, window);
	let (title, weight, line) = cx
		.update_window(window, |_, window, cx| {
			let words = |thing: &str| window.find(ElementId::Name(format!("txt:space-notice:{thing}").into())).bounds();
			(words("title"), words("weight"), cx.look().tokens.type_.section.line)
		})
		.unwrap();
	let off = f32::from(weight.center().y - (title.top() + line / 2.));
	assert!(off.abs() <= 1., "the offer's weight stands {off} points off the title's first line");
}
