//! Space constants, id checks and file-type rules.

use std::cmp::Ordering;
use std::sync::LazyLock;

use gs_base::re::{Re, collapse_spaces};
use gs_base::{locale, text};
use gs_json::{Json, json};

use super::oklch::oklch_of;

pub const SPEECH_TOOL_INSTALL: &str = "brew install whisper-cpp ffmpeg";
/// The most files a linked folder may hold before the scan stops.
pub const MAX_LINKED_FILES: usize = 500;
/// The most problems one file's list holds.
pub const MAX_FILE_PROBLEMS: usize = 60;
/// Longest signature, in characters.
pub const SIGNATURE_MAX: usize = 60;
/// Longest space note, in characters.
pub const NOTE_MAX: usize = 280;
/// v9: the record file is space.json (class.json before). v10: adds `prep`. v11: the "interview"
/// kind, a deadline's `aboutFileId` and the space's `waitingDeadline`; `prep` is upgraded away.
/// v12: the space's `path`. v13: a homework's problem list lives on its assignment file.
pub const CURRENT_SPACE_VERSION: i64 = 13;
/// The most topics a path holds.
pub const MAX_PATH_TOPICS: usize = 40;
/// Longest path goal, in characters (it follows "Path to").
pub const PATH_GOAL_MAX: usize = 40;
pub const FILE_NOT_FOUND: &str = "The file could not be found";
/// Kept as the error of a file whose reading the learner stopped: it did not fail.
pub const READ_STOPPED: &str = "You stopped the reading. Retry reads this file again.";
/// What is in no space, the chats and facts from before every chat had one, as the window and the
/// teacher name it.
pub const UNSORTED: &str = "Unsorted";
pub const FILE_KIND_PROBLEM: &str = "kind must be \"study\" or \"info\"";
pub const DEADLINE_KINDS: [&str; 5] = ["exam", "homework", "quiz", "project", "interview"];

/// The subject icons a space can wear (lucide names) and what each stands for, in source order.
pub const SPACE_ICONS: [(&str, &str); 16] = [
	("cpu", "Computer science"),
	("code", "Programming"),
	("sigma", "Math"),
	("chart-line", "Statistics"),
	("atom", "Physics"),
	("flask-conical", "Chemistry"),
	("dna", "Biology"),
	("brain", "Psychology"),
	("landmark", "History"),
	("scale", "Law and politics"),
	("trending-up", "Economics"),
	("globe", "Geography"),
	("languages", "Languages"),
	("book-open", "Literature"),
	("palette", "Art"),
	("music", "Music"),
];

pub fn is_space_icon(name: &Json) -> bool {
	name.as_str().is_some_and(|n| SPACE_ICONS.iter().any(|(icon, _)| *icon == n))
}

/// How many space colors there are (--lh-space-1 to --lh-space-8).
const SPACE_COLOR_COUNT: i64 = 8;

/// A space's color: a whole number from 1 to SPACE_COLOR_COUNT.
pub fn is_space_color(color: &Json) -> bool {
	matches!(color, Json::Num(n) if n.fract() == 0.0 && *n >= 1.0 && *n <= SPACE_COLOR_COUNT as f64)
}

/// The color a new space takes: the one the fewest spaces wear, lowest number first.
pub fn next_space_color(taken: &[i64]) -> i64 {
	(1..=SPACE_COLOR_COUNT).min_by_key(|color| taken.iter().filter(|t| *t == color).count()).unwrap_or(1)
}

/// The eight space colors as drawn ("Vivid"), by stored color 1 to 8: one Oklch hue each, at
/// Blue's lightness and chroma. A free color is drawn at Blue's lightness too.
pub const SPACE_VIVID: [u32; 8] = [0x5aa9ff, 0xd682d5, 0x44c07d, 0xf47d6f, 0xc6a200, 0x00bdba, 0xa4af2c, 0xeb893e];
/// The most chroma a free space color keeps (about the most sRGB shows).
const TINT_CHROMA_MAX: f64 = 0.37;

/// A space's free color, `{ hue, chroma, lightness }` in Oklch, cleaned: the hue wrapped into 0 to
/// under 360, each part rounded (1, 3 and 3 decimals). None for a part missing, not a number, or
/// out of range. The app draws every free color at Blue's lightness; the stored lightness is kept
/// on purpose, as part of the agreed `tint` shape, so a later control for a color's lightness can
/// use it.
pub fn clean_space_tint(raw: &Json) -> Option<Json> {
	let part = |key: &str| raw[key].as_f64().filter(|n| n.is_finite());
	let round = |n: f64, places: i32| (n * 10f64.powi(places)).round() / 10f64.powi(places);
	let hue = round(part("hue")?.rem_euclid(360.0), 1).rem_euclid(360.0);
	let chroma = part("chroma").filter(|c| (0.0..=TINT_CHROMA_MAX).contains(c))?;
	let lightness = part("lightness").filter(|l| (0.0..=1.0).contains(l))?;
	Some(json!({ "hue": hue, "chroma": round(chroma, 3), "lightness": round(lightness, 3) }))
}

/// The stored color (1 to 8) whose Vivid color is nearest `hue` around the color wheel, so an
/// older build and the space's tags still show a close color.
pub(crate) fn nearest_space_color(hue: f64) -> i64 {
	let distance = |vivid: u32| {
		let apart = (oklch_of(vivid).hue - hue).rem_euclid(360.0);
		apart.min(360.0 - apart)
	};
	(1..=SPACE_COLOR_COUNT).zip(SPACE_VIVID).min_by(|a, b| distance(a.1).total_cmp(&distance(b.1))).map_or(1, |(color, _)| color)
}

/// A signature as given, cleaned to one trimmed line: `{ kind, value }`, or None when the kind is
/// unknown or the value empty or longer than SIGNATURE_MAX.
pub fn clean_signature(raw: &Json) -> Option<Json> {
	let kind = raw["kind"].as_str().filter(|k| ["math", "code", "text"].contains(k))?;
	let value = collapse_spaces(raw["value"].as_str()?);
	let value = text::trim(&value);
	(!value.is_empty() && text::len16(value) <= SIGNATURE_MAX).then(|| json!({ "kind": kind, "value": value }))
}

/// How long the teacher's replies are in a space. Longer leaves out every turn's four-line shape
/// and the wall note on long replies. Saved as `replies` only when Longer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Replies {
	#[default]
	Short,
	Longer,
}

impl Replies {
	pub const ALL: [Replies; 2] = [Replies::Short, Replies::Longer];

	pub fn as_str(self) -> &'static str {
		match self {
			Replies::Short => "short",
			Replies::Longer => "longer",
		}
	}

	pub(crate) fn parse(raw: &Json) -> Option<Replies> {
		Replies::ALL.into_iter().find(|replies| raw.as_str() == Some(replies.as_str()))
	}

	/// A space record's reply length: Short when it has none.
	pub fn of(space: &Json) -> Replies {
		Replies::parse(&space["replies"]).unwrap_or_default()
	}
}

/// The error a deadline edit is refused with: `code` is what the routes answer.
#[derive(Debug, Clone, PartialEq)]
pub struct SpaceDeadlineError {
	pub code: &'static str,
	pub message: String,
}

/// A real `YYYY-MM-DD` date.
pub fn is_calendar_date(date: &Json) -> bool {
	static SHAPE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\d{4}-\d{2}-\d{2}$", ""));
	let Some(d) = date.as_str().filter(|d| SHAPE.test(d)) else { return false };
	let n = |r: std::ops::Range<usize>| d[r].parse::<i64>().unwrap_or(0);
	let (y, m, day) = (n(0..4), n(5..7), n(8..10));
	(1..=12).contains(&m) && day >= 1 && gs_base::time::civil_from_days(gs_base::time::days_from_civil(y, m, 1) + day - 1) == (y, m, day)
}

/// `HH:mm`, 00:00 to 23:59.
pub(crate) fn is_clock_time(time: &Json) -> bool {
	static SHAPE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^([01]\d|2[0-3]):[0-5]\d$", ""));
	time.as_str().is_some_and(|t| SHAPE.test(t))
}

pub(crate) fn is_deadline_kind(kind: &Json) -> bool {
	kind.as_str().is_some_and(|k| DEADLINE_KINDS.contains(&k))
}

/// When a deadline is due: its time, or 23:59.
pub(crate) fn deadline_due_at(deadline: &Json) -> (String, String) {
	(deadline["date"].str_or_empty().to_owned(), deadline["time"].as_str().filter(|t| !t.is_empty()).unwrap_or("23:59").to_owned())
}

/// The local moment a deadline is due: its time, or 23:59.
pub fn due_at(deadline: &Json) -> Option<i64> {
	let (date, at) = deadline_due_at(deadline);
	gs_base::time::parse_date(&format!("{date}T{at}"))
}

/// Not done and not yet due at `now_ms`.
pub fn is_upcoming(deadline: &Json, now_ms: i64) -> bool {
	!deadline["done"].truthy() && due_at(deadline).is_some_and(|due| due > now_ms)
}

/// Soonest first, then by time, then by name.
pub fn compare_deadlines(a: &Json, b: &Json) -> Ordering {
	let (da, ta) = deadline_due_at(a);
	let (db, tb) = deadline_due_at(b);
	locale::compare(&da, &db)
		.then_with(|| locale::compare(&ta, &tb))
		.then_with(|| locale::compare(a["name"].str_or_empty(), b["name"].str_or_empty()))
}

pub fn is_space_id(id: &str) -> bool {
	static SHAPE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^(spc|cls)_[A-Za-z0-9_-]+$", ""));
	SHAPE.test(id)
}

/// A space scope from a query or body: Some(None) is "No space" (absent, "" or "none"),
/// Some(Some(id)) a space, None a bad value.
pub fn parse_space_scope(raw: Option<&str>) -> Option<Option<String>> {
	match raw {
		None | Some("" | "none") => Some(None),
		Some(id) if is_space_id(id) => Some(Some(id.to_owned())),
		Some(_) => None,
	}
}

const TEXT_EXTENSIONS: [&str; 4] = [".md", ".markdown", ".txt", ".tex"];
const CODE_EXTENSIONS: [&str; 24] = [
	".c", ".h", ".cpp", ".cc", ".hpp", ".py", ".java", ".js", ".jsx", ".ts", ".tsx", ".go", ".rs", ".rb", ".swift", ".kt", ".cs", ".sql", ".sh", ".r", ".scala", ".hs", ".lua", ".php",
];
const OFFICE_EXTENSIONS: [&str; 2] = [".docx", ".pptx"];
pub const DOCUMENT_EXTENSIONS: [&str; 4] = [".pdf", ".docx", ".pptx", ".epub"];
const TRANSCRIPT_EXTENSIONS: [&str; 2] = [".vtt", ".srt"];
const RECORDING_EXTENSIONS: [&str; 5] = [".mp3", ".m4a", ".wav", ".mp4", ".mov"];

/// Plain text and code, in source order.
pub fn plain_text_extensions() -> impl Iterator<Item = &'static str> {
	TEXT_EXTENSIONS.into_iter().chain(CODE_EXTENSIONS)
}

/// Said where a Google Docs link can't be read.
pub const GOOGLE_DOCS_HINT: &str = "Google Docs need saving as PDF or Word first.";

/// Every extension a space file may have, in source order.
pub fn supported_space_file_extensions() -> impl Iterator<Item = &'static str> {
	plain_text_extensions().chain(DOCUMENT_EXTENSIONS).chain(TRANSCRIPT_EXTENSIONS).chain(RECORDING_EXTENSIONS)
}

/// A space file record's name, or "" when it has none.
pub fn name_of(file: &Json) -> &str {
	file["name"].str_or_empty()
}

/// A path's last part ("Week 7.md"), on any computer's separators.
pub fn base_name(path: &str) -> &str {
	path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().filter(|n| !n.is_empty()).unwrap_or(path)
}

/// The lowercase extension with its dot, or "" (none, after the last slash, or not 1-10 letters
/// and digits).
pub fn extension_of(name: &str) -> String {
	let (Some(dot), slash) = (text::last_index_of16(name, "."), text::last_index_of16(name, "/").max(text::last_index_of16(name, "\\"))) else {
		return String::new();
	};
	if slash.is_some_and(|s| dot <= s) {
		return String::new();
	}
	let ext = text::slice16(name, dot as i64, None).to_lowercase();
	static SHAPE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\.[a-z0-9]{1,10}$", ""));
	if SHAPE.test(&ext) { ext } else { String::new() }
}

/// A file's name as lessons and suggestions show it, without its extension ("Lecture 3.pdf" →
/// "Lecture 3"). The Files page shows the whole name.
pub fn display_name(name: &str) -> String {
	match text::last_index_of16(name, ".") {
		Some(dot) if dot > 0 => text::slice16(name, 0, Some(dot as i64)),
		_ => name.to_owned(),
	}
}

/// A file name of at most `max` UTF-16 units. A longer one loses the end of its words and keeps
/// its extension as typed, since that says what kind of file it is.
pub(crate) fn cut_file_name(name: &str, max: usize) -> String {
	let len = text::len16(name);
	if len <= max {
		return name.to_owned();
	}
	let ext_len = text::len16(&extension_of(name));
	format!("{}{}", text::slice16(name, 0, Some((max - ext_len) as i64)), text::slice16(name, (len - ext_len) as i64, None))
}

/// The base name of an upload, control characters dropped, at most 200 UTF-16 units; "file" when
/// nothing is left.
pub fn safe_name(name: &str) -> String {
	static TRAIL: LazyLock<Re> = LazyLock::new(|| Re::new(r"/+$", ""));
	static CONTROL: LazyLock<Re> = LazyLock::new(|| Re::new(r"[\u0000-\u001f]", "g"));
	let slashed = TRAIL.replace(&name.replace('\\', "/"), "");
	let last = slashed.rsplit('/').next().unwrap_or("");
	let base = CONTROL.replace(last, "");
	let base = text::trim(&base);
	if !base.is_empty() && base != "." && base != ".." { cut_file_name(base, 200) } else { "file".to_owned() }
}

fn has_extension(name: &str, list: &[&str]) -> bool {
	let ext = extension_of(name);
	list.contains(&ext.as_str())
}

pub fn is_supported_space_file(name: &str) -> bool {
	let ext = extension_of(name);
	supported_space_file_extensions().any(|e| e == ext)
}

pub fn is_recording_file(name: &str) -> bool {
	has_extension(name, &RECORDING_EXTENSIONS)
}

pub fn is_transcript_file(name: &str) -> bool {
	has_extension(name, &TRANSCRIPT_EXTENSIONS)
}

pub fn is_code_file(name: &str) -> bool {
	has_extension(name, &CODE_EXTENSIONS)
}

pub fn is_office_file(name: &str) -> bool {
	has_extension(name, &OFFICE_EXTENSIONS)
}

pub(crate) fn is_recording_or_captions(name: &str) -> bool {
	is_recording_file(name) || is_transcript_file(name)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn checks_match_the_typescript() {
		assert!(is_calendar_date(&json!("2024-02-29")));
		assert!(!is_calendar_date(&json!("2026-02-29")));
		assert!(!is_calendar_date(&json!("2026-1-01")));
		assert!(is_clock_time(&json!("23:59")));
		assert!(!is_clock_time(&json!("24:00")));
		assert!(is_space_id("cls_abc-1_x") && is_space_id("spc_abc-1_x") && !is_space_id("spcx_a"));
		assert_eq!(parse_space_scope(Some("none")), Some(None));
		assert_eq!(parse_space_scope(Some("bad")), None);
		assert_eq!(extension_of("Notes.TXT"), ".txt");
		assert_eq!(extension_of("a.b/c"), "");
		assert_eq!(extension_of(".env"), ".env");
		assert_eq!(extension_of("x.tar-gz"), "");
		assert_eq!((display_name("Lecture 3 \u{2014} Expectation.pdf").as_str(), display_name(".env").as_str(), display_name("notes").as_str()), ("Lecture 3 \u{2014} Expectation", ".env", "notes"));
		assert_eq!(safe_name("dir\\sub/..//"), "file");
		assert_eq!(safe_name(" a\u{1}b.pdf "), "ab.pdf");
		assert!(is_supported_space_file("lec.pptx") && is_supported_space_file("Book.EPUB") && is_recording_or_captions("a.srt") && !is_supported_space_file("a.zip"));
		assert_eq!(clean_signature(&json!({ "kind": "math", "value": "  e^{i\\pi}\n + 1 " })), Some(json!({ "kind": "math", "value": "e^{i\\pi} + 1" })));
		assert_eq!(clean_signature(&json!({ "kind": "tex", "value": "x" })), None);
		let a = json!({ "date": "2026-11-09", "name": "B" });
		let b = json!({ "date": "2026-11-09", "time": "10:00", "name": "A" });
		assert_eq!(compare_deadlines(&a, &b), Ordering::Greater);
	}

	#[test]
	fn a_long_file_name_is_cut_before_its_extension() {
		let long = safe_name(&format!("{}.PDF", "a".repeat(230)));
		assert_eq!(long, format!("{}.PDF", "a".repeat(196)));
		assert_eq!(safe_name(&long), long);
		assert_eq!(safe_name(&"a".repeat(230)), "a".repeat(200));
		// An emoji is two units, so 98 of them and the extension are 200.
		assert_eq!(safe_name(&format!("{}.pdf", "\u{1f600}".repeat(110))), format!("{}.pdf", "\u{1f600}".repeat(98)));
	}

	#[test]
	fn a_space_without_replies_reads_as_short() {
		assert_eq!(Replies::of(&json!({ "name": "Spanish" })), Replies::Short);
		assert_eq!(Replies::of(&json!({ "replies": "longer" })), Replies::Longer);
		assert_eq!(Replies::of(&json!({ "replies": "Longer" })), Replies::Short);
		assert_eq!(Replies::of(&json!({ "replies": true })), Replies::Short);
	}

	#[test]
	fn a_free_color_is_cleaned_and_rounded() {
		let clean = |raw: Json| clean_space_tint(&raw).map(|t| gs_json::stringify(&t));
		assert_eq!(clean(json!({ "hue": 250.04, "chroma": 0.12345, "lightness": 0.7224, "x": 1 })), Some(r#"{"hue":250,"chroma":0.123,"lightness":0.722}"#.to_owned()));
		assert_eq!(clean(json!({ "hue": -30, "chroma": 0, "lightness": 1 })), Some(r#"{"hue":330,"chroma":0,"lightness":1}"#.to_owned()));
		assert_eq!(clean(json!({ "hue": 359.97, "chroma": 0.37, "lightness": 0 })), Some(r#"{"hue":0,"chroma":0.37,"lightness":0}"#.to_owned()));
		assert_eq!(clean(json!({ "hue": 720.5, "chroma": 0.1, "lightness": 0.5 })), Some(r#"{"hue":0.5,"chroma":0.1,"lightness":0.5}"#.to_owned()));
		for junk in [json!(null), json!(3), json!({ "hue": 10, "chroma": 0.1 }), json!({ "hue": "10", "chroma": 0.1, "lightness": 0.5 }), json!({ "hue": 10, "chroma": 0.38, "lightness": 0.5 }), json!({ "hue": 10, "chroma": -0.01, "lightness": 0.5 }), json!({ "hue": 10, "chroma": 0.1, "lightness": 1.01 })] {
			assert_eq!(clean(junk.clone()), None, "{junk:?}");
		}
	}

	#[test]
	fn a_free_color_wears_the_nearest_vivid_color() {
		for (color, vivid) in (1..=8).zip(SPACE_VIVID) {
			assert_eq!(nearest_space_color(oklch_of(vivid).hue), color);
		}
		// Pure blue (hue 264) is nearest Blue (252), pure red (29) nearest Coral (28); 359 is nearer Coral (28) across 0 than Pink (327).
		assert_eq!(nearest_space_color(oklch_of(0x0000ff).hue), 1);
		assert_eq!(nearest_space_color(oklch_of(0xff0000).hue), 4);
		assert_eq!(nearest_space_color(359.0), 4);
	}

	#[test]
	fn colors_are_whole_numbers_from_one_to_eight_and_new_ones_go_to_the_least_worn() {
		assert!(is_space_color(&json!(1)) && is_space_color(&json!(8.0)));
		assert!(!is_space_color(&json!(0)) && !is_space_color(&json!(9)) && !is_space_color(&json!(2.5)) && !is_space_color(&json!("3")));
		assert_eq!(next_space_color(&[]), 1);
		assert_eq!(next_space_color(&[1, 2, 2, 4]), 3);
		assert_eq!(next_space_color(&[1, 2, 3, 4, 5, 6, 7, 8, 1]), 2);
		assert_eq!(next_space_color(&[9, 0]), 1);
	}
}
