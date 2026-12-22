//! Red words on glass take `Tokens::error_ink` and keep their floor at the start and the least
//! darkness: the panel's, and on a tile the floor of words on a tile. One case stands for each kind
//! of surface they sit on: a mock's results, the teacher's sheet, the top bar's field pill, a
//! settings card, a field's error line, a dialog, a corner notice, a well on a panel, a tile and a
//! mock's page.

use gs_core::records::settings_look::DARKNESS_LEAST;

use super::super::{screens_deadlines, screens_sync};
use super::*;

/// Judges each of the red words `ids` against what is just left of them, at the start darkness and
/// the least, held to `floor`.
fn check_red_words(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &gpui_kit::Entity<crate::frame::Frame>, floor: f64, ids: &[&str]) {
	let least = AppearanceSettingsRecord { darkness: DARKNESS_LEAST as f32, ..AppearanceSettingsRecord::default() };
	for (layer, appearance) in [("start", AppearanceSettingsRecord::default()), ("least", least)] {
		cx.update(|cx| frame.update(cx, |f, cx| f.apply_appearance(appearance, cx)));
		settle(cx, window);
		unhover(cx, window);
		let pic = headless::picture(cx, window, &format!("red-words-{layer}"));
		for id in ids {
			let words = bounds_of(cx, window, ElementId::Name((*id).to_owned().into()));
			let panel = sample_pixel(&pic, words.left() - px(6.), words.center().y);
			assert_rendered_fg(&pic, words, panel, 0.0, floor, &format!("{id} at the {layer} darkness"));
		}
	}
}

/// An error's red words keep the panel's floor where they show: a mock's Partly verdict and its
/// go-over error on its results, a failed chat's line on the teacher's sheet, and the top bar's
/// field error pill.
#[test]
fn an_errors_red_words_keep_the_panels_floor_on_a_mocks_results_the_teachers_sheet_and_a_field_pill() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Mock { space: "spc_prob".into(), mock: "mock_11223344".into() });
	screens_mock::prepare_results(&mut cx, window, &frame);
	cx.update(|cx| frame.update(cx, |f, cx| f.fail_lesson_start_fixture("Couldn't start the lesson.", cx)));
	check_red_words(&mut cx, window, &frame, PANEL_WORDS_FLOOR, &["txt:mock:verdict-q2", "txt:mock:go-over-error"]);

	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	let failed = TalkSummary { id: "talk_failed".into(), title: "Summarize lecture 9".into(), running: false, answered: false, failed: true, in_terminal: false };
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(ActivitySnapshot { talks: vec![failed], ..ActivitySnapshot::default() }, Vec::new(), Vec::new(), Vec::new(), cx)));
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, teacher_key());
	check_red_words(&mut cx, window, &frame, PANEL_WORDS_FLOOR, &["txt:teacher:failed-chat-talk_failed-says"]);

	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::SavedLesson(CHAT_ID.into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| page.update(cx, |p, cx| p.apply_record(lesson_fixture::arrival_record(), false, cx)));
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("head", "title"));
	cx.update(|cx| page.update(cx, |p, cx| p.set_fixture_rename_error("Couldn't rename this lesson.", cx)));
	check_red_words(&mut cx, window, &frame, PANEL_WORDS_FLOOR, &["txt:head:rename-field-error"]);
}

/// Red words keep the panel's floor on a settings card, under a field, in a dialog and on a corner
/// notice: the notes folder that could not be read, a refused web search key, a file whose read timed
/// out in Sync files, and an overdue deadline that could not be saved.
#[test]
fn red_words_keep_the_panels_floor_on_a_settings_card_under_a_field_in_a_dialog_and_on_a_corner_notice() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(1060.)), move |_| views::with_data(now), Place::Settings);
	let mut snap = screens_settings::sample_settings();
	snap.vault = None;
	snap.vault_read_failed = true;
	cx.update(|cx| {
		let page = frame.read(cx).settings().clone();
		page.update(cx, |p, cx| p.set_fixture(snap, SettingsSection::General, cx));
	});
	settle(&mut cx, window);
	check_red_words(&mut cx, window, &frame, PANEL_WORDS_FLOOR, &["txt:settings:vault-read-err"]);

	let (view, segs, notes, mut search) = screens_settings_agent::sample_teaching_fixture();
	search.key_end = None;
	cx.update(|cx| {
		let settings = frame.read(cx).settings().clone();
		settings.update(cx, |s, cx| {
			s.select_section(SettingsSection::Teacher, cx);
			s.teaching.update(cx, |t, cx| {
				t.set_fixture(view, segs, notes, search, cx);
				t.changing_tavily = true;
				t.tavily_error = Some("Tavily did not take that key.".into());
			});
		});
	});
	settle(&mut cx, window);
	check_red_words(&mut cx, window, &frame, PANEL_WORDS_FLOOR, &["txt:settings-teaching:tavily-input-error"]);

	let prob = Place::Space { id: "spc_prob".into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), prob.clone());
	screens_sync::seed_overview(&mut cx, window, &frame, screens_sync::mixed_sync_overview());
	screens_sync::open_sync_from_space_menu(&mut cx, window, "spc_prob");
	settle(&mut cx, window);
	check_red_words(&mut cx, window, &frame, PANEL_WORDS_FLOOR, &["txt:sync-dialog:tag-f_mid"]);

	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| space_snapshot(now, CORAL_INDEX, true), prob);
	settle(&mut cx, window);
	super::super::reach::open_the_corner_card(&mut cx, window);
	cx.update(|cx| frame.update(cx, |f, cx| f.set_overdue_error_fixture("dl_ps3", "Couldn't save that. Try again.", cx)));
	check_red_words(&mut cx, window, &frame, PANEL_WORDS_FLOOR, &["txt:overdue-notice:error"]);
}

/// Red words keep their floor in a well on a panel, on a tile and on a mock's page: a message that
/// failed to send, a typed answer found wrong, a deadline gone past, and a mock whose questions were
/// not written. The tile is held to the floor of words on a tile, as the looks sweep holds it.
#[test]
fn red_words_keep_their_floor_in_a_well_on_a_tile_and_on_a_mocks_page() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| screens_one_window::one_window_snapshot(now, 0, false, false), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let ask = cx.update(|cx| frame.read(cx).ask_page().clone());
	cx.update(|cx| ask.update(cx, |page, cx| page.set_fixture_send_error("Couldn't send that.", cx)));
	check_red_words(&mut cx, window, &frame, PANEL_WORDS_FLOOR, &["txt:study:error"]);

	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now), Place::SavedLesson(CHAT_ID.into()));
	lesson_views::prepare(lesson_views::LessonShows::TypedWrong, &mut cx, window, &frame);
	check_red_words(&mut cx, window, &frame, PANEL_WORDS_FLOOR, &["txt:lesson:typed-verdict"]);

	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now), Place::Deadline("dl_mid".into()));
	let mut late = screens_deadlines::sample_exam_detail(now);
	late.deadline.due_ms = Some(now - DAY_MS);
	cx.update(|cx| {
		let page = frame.read(cx).deadline_detail().clone();
		page.update(cx, |p, cx| p.set_fixture(late, cx));
	});
	check_red_words(&mut cx, window, &frame, WORDS_FLOOR, &["txt:deadline:status"]);

	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now), screens_mock::mock_place());
	screens_mock::prepare_failed_write(&mut cx, window, &frame);
	check_red_words(&mut cx, window, &frame, PANEL_WORDS_FLOOR, &["txt:mock:server-error"]);
}

/// A late deadline's date beside a space's chat is red, not the space's own color, which in a green
/// space would call it fine.
#[test]
fn a_late_deadlines_date_is_red_in_a_green_space() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now), Place::SavedLesson(CHAT_ID.into()));
	lesson_views::load_arrival(&mut cx, &frame);
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("ow-right", "tab-deadlines"));
	unhover(&mut cx, window);
	const DATE: &str = "txt:progress:dl-date-dl_ps4";
	let date = bounds_of(&mut cx, window, ElementId::Name(DATE.into()));
	let picture = headless::picture(&mut cx, window, "late-date-in-a-green-space");
	let (red, green) = cx.update(|cx| {
		let tokens = &cx.look().tokens;
		(headless::pixel_of(tokens.error_ink()), headless::pixel_of(tokens.spaces[GREEN_INDEX].spot))
	});
	let far_from = |ink| headless::differing(&picture, date, ink, 60);
	assert!(far_from(red) < far_from(green), "the late date is not drawn in red");
	check_red_words(&mut cx, window, &frame, PANEL_WORDS_FLOOR, &[DATE]);
}
