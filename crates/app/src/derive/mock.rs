//! Pure mock exam formatting and working-answer logic.
//! Reuses `MockLanguage` and `MockState` directly from `gs_core::mocks::mock`.

use gs_core::mocks::mock::MockLanguage;
use gs_json::{Json, Obj, json, parse};

/// The function signature of a code question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CodeFn {
	pub(crate) name: String,
	pub(crate) params: Vec<String>,
}

/// One example call of a code question's function, stored as JSON text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MockExample {
	pub(crate) args: String,
	pub(crate) expected: String,
}

/// How one graded question went, including blank (unanswered) questions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResultVerdict {
	Right,
	Partly,
	Wrong,
	Blank,
}

impl ResultVerdict {
	pub(crate) fn from_str(raw: &str) -> ResultVerdict {
		match raw {
			"right" => ResultVerdict::Right,
			"partly" => ResultVerdict::Partly,
			"wrong" => ResultVerdict::Wrong,
			_ => ResultVerdict::Blank,
		}
	}

	pub(crate) fn word(self) -> &'static str {
		match self {
			ResultVerdict::Right => "Right",
			ResultVerdict::Partly => "Partly right",
			ResultVerdict::Wrong => "Wrong",
			ResultVerdict::Blank => "Left blank",
		}
	}
}

/// Saved answer fields parsed from a mock record.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SavedAnswer {
	pub(crate) text: String,
	pub(crate) language: Option<MockLanguage>,
	pub(crate) js_code: Option<String>,
	pub(crate) py_code: Option<String>,
	pub(crate) seconds: f64,
}

/// What the mock page keeps for one question while it runs: text answers use `text`, and code
/// questions keep one buffer per language so switching languages never loses code.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Work {
	pub(crate) text: String,
	pub(crate) language: MockLanguage,
	pub(crate) js_code: String,
	pub(crate) py_code: String,
	pub(crate) seconds: f64,
}

impl Work {
	pub(crate) fn code_for(&self, language: MockLanguage) -> &str {
		match language {
			MockLanguage::Javascript => &self.js_code,
			MockLanguage::Python => &self.py_code,
		}
	}

	pub(crate) fn set_code(&mut self, language: MockLanguage, code: String) {
		match language {
			MockLanguage::Javascript => self.js_code = code,
			MockLanguage::Python => self.py_code = code,
		}
	}
}

/// Starter code shown in an untouched code question editor. JavaScript is indented with the two
/// spaces the editor's Tab key inserts, so an answer never mixes tabs and spaces.
pub(crate) fn starter_code(fn_spec: &CodeFn, language: MockLanguage) -> String {
	let params = fn_spec.params.join(", ");
	match language {
		MockLanguage::Python => format!("def {}({params}):\n    pass\n", fn_spec.name),
		MockLanguage::Javascript => format!("function {}({params}) {{\n  \n}}\n", fn_spec.name),
	}
}

/// Remaining seconds formatted as `MM:SS`, or `H:MM:SS` at an hour or more.
pub(crate) fn clock_text(seconds: u64) -> String {
	let hours = seconds / 3600;
	let mins = (seconds % 3600) / 60;
	let secs = seconds % 60;
	if hours > 0 {
		format!("{hours}:{mins:02}:{secs:02}")
	} else {
		format!("{mins:02}:{secs:02}")
	}
}

/// Whole seconds spent on a question as plain words.
pub(crate) fn spent_text(seconds: f64) -> String {
	if !seconds.is_finite() || seconds < 60.0 {
		return "under a minute".to_owned();
	}
	let mins = (seconds / 60.0).round() as u64;
	if mins <= 1 { "1 minute".to_owned() } else { format!("{mins} minutes") }
}

/// A mock's format in plain words ("5 questions, 45 minutes" or "5 questions, no time limit").
pub(crate) fn format_line(questions: usize, minutes: Option<u64>) -> String {
	let qs = if questions == 1 { "1 question".to_owned() } else { format!("{questions} questions") };
	match minutes {
		Some(m) => format!("{qs}, {m} minutes"),
		None => format!("{qs}, no time limit"),
	}
}

/// Minutes an ended mock took ("38 of 45 minutes" when timed, or "38 minutes").
pub(crate) fn used_line(used_minutes: u64, limit_minutes: Option<u64>) -> String {
	match limit_minutes {
		Some(limit) => format!("{used_minutes} of {limit} minutes"),
		None if used_minutes == 1 => "1 minute".to_owned(),
		None => format!("{used_minutes} minutes"),
	}
}

/// True when a timed mock ended because its clock ran out (pauses excluded).
pub(crate) fn ended_by_time(started_ms: Option<i64>, ended_ms: Option<i64>, limit_minutes: Option<u64>, paused_ms: f64) -> bool {
	let (Some(started), Some(ended), Some(limit)) = (started_ms, ended_ms, limit_minutes) else {
		return false;
	};
	let elapsed_ms = (ended - started) as f64 - paused_ms;
	elapsed_ms >= (limit as f64) * 60_000.0 - 2_000.0
}

/// How often and how long an ended mock was paused, or `None` when never paused.
pub(crate) fn pause_line(times: usize, seconds: u64) -> Option<String> {
	if times == 0 {
		return None;
	}
	let count = match times {
		1 => "once".to_owned(),
		2 => "twice".to_owned(),
		n => format!("{n} times"),
	};
	Some(format!("Paused {count}, for {}", spent_text(seconds as f64)))
}

/// Formats one example call as `name(arg1, arg2)`.
pub(crate) fn example_call(fn_spec: &CodeFn, args_json: &str) -> String {
	let args = match parse(args_json) {
		Ok(Json::Arr(items)) => items.iter().map(gs_json::stringify).collect::<Vec<_>>().join(", "),
		_ => args_json.to_owned(),
	};
	format!("{}({args})", fn_spec.name)
}

/// One example run's summary line: its error, what it returned, or what it returned vs expected.
pub(crate) fn example_line(returned: Option<&str>, error: Option<&str>, passed: bool, expected: &str) -> String {
	if let Some(err) = error.filter(|e| !e.is_empty()) {
		return err.to_owned();
	}
	let returned = returned.unwrap_or("");
	if passed {
		format!("returned {returned}")
	} else {
		format!("returned {returned}, expected {expected}")
	}
}

/// The next question after `after` (wrapping around) with nothing written, else the one right
/// after it. `answered` holds at least one question.
pub(crate) fn next_question(answered: &[bool], after: usize) -> usize {
	let len = answered.len();
	(1..len).map(|step| (after + step) % len).find(|idx| !answered[*idx]).unwrap_or((after + 1) % len)
}

/// The code written in `language`, or `None` for untouched starter code or nothing.
fn written_code<'a>(fn_spec: &CodeFn, work: &'a Work, language: MockLanguage) -> Option<&'a str> {
	let written = work.code_for(language).trim();
	(!written.is_empty() && written != starter_code(fn_spec, language).trim()).then_some(written)
}

/// Whether something is written for the question: untouched starter code is not an answer.
pub(crate) fn is_answered(fn_spec: Option<&CodeFn>, work: &Work) -> bool {
	match fn_spec {
		None => !work.text.trim().is_empty(),
		Some(fn_spec) => MockLanguage::ALL.iter().any(|lang| written_code(fn_spec, work, *lang).is_some()),
	}
}

/// Whether the saved answer holds everything written on the page for the question. The time
/// spent on it does not count.
pub(crate) fn is_saved(fn_spec: Option<&CodeFn>, work: &Work, saved: Option<&SavedAnswer>) -> bool {
	let kept = work_of(fn_spec, saved, work.language);
	match fn_spec {
		None => work.text.trim() == kept.text.trim(),
		Some(fn_spec) => MockLanguage::ALL.iter().all(|lang| written_code(fn_spec, work, *lang) == written_code(fn_spec, &kept, *lang)),
	}
}

/// The sentence in the End mock dialog: how many of the questions have nothing written. Only
/// shown when at least one has none.
pub(crate) fn empty_line(total: usize, empty: usize) -> String {
	if empty == total {
		"You haven't answered any question yet.".to_owned()
	} else if empty == 1 {
		"1 question is still empty.".to_owned()
	} else {
		format!("{empty} questions are still empty.")
	}
}

/// Builds a question's working state from any saved server answer and the preferred language.
pub(crate) fn work_of(fn_spec: Option<&CodeFn>, saved: Option<&SavedAnswer>, preferred: MockLanguage) -> Work {
	let seconds = saved.map_or(0.0, |a| a.seconds);
	let Some(fn_spec) = fn_spec else {
		return Work {
			text: saved.map_or_else(String::new, |a| a.text.clone()),
			language: preferred,
			js_code: String::new(),
			py_code: String::new(),
			seconds,
		};
	};
	let language = saved.and_then(|a| a.language).unwrap_or(preferred);
	let js_code = saved
		.and_then(|a| a.js_code.as_ref().filter(|c| !c.is_empty()).cloned())
		.or_else(|| saved.filter(|a| a.language == Some(MockLanguage::Javascript) && !a.text.is_empty()).map(|a| a.text.clone()))
		.unwrap_or_else(|| starter_code(fn_spec, MockLanguage::Javascript));
	let py_code = saved
		.and_then(|a| a.py_code.as_ref().filter(|c| !c.is_empty()).cloned())
		.or_else(|| saved.filter(|a| a.language == Some(MockLanguage::Python) && !a.text.is_empty()).map(|a| a.text.clone()))
		.unwrap_or_else(|| starter_code(fn_spec, MockLanguage::Python));
	Work { text: String::new(), language, js_code, py_code, seconds }
}

/// Builds the JSON payload passed to `MockAction::Answer`, leaving out untouched starter code so
/// switching languages without typing never counts as an answer.
pub(crate) fn answer_json(fn_spec: Option<&CodeFn>, work: &Work) -> Json {
	let seconds = work.seconds.max(0.0).round();
	let Some(fn_spec) = fn_spec else {
		return json!({
			"text": work.text,
			"seconds": seconds,
		});
	};
	let mut code = Obj::new();
	for lang in MockLanguage::ALL {
		let written = work.code_for(lang);
		if written.trim() != starter_code(fn_spec, lang).trim() {
			code.insert(lang.as_str(), written);
		}
	}
	let text = code.get(work.language.as_str()).and_then(Json::as_str).unwrap_or("");
	let mut out = Obj::new();
	out.insert("text", text);
	out.insert("language", work.language.as_str());
	out.insert("code", Json::Obj(code));
	out.insert("seconds", seconds);
	Json::Obj(out)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn two_sum() -> CodeFn {
		CodeFn { name: "twoSum".to_owned(), params: vec!["nums".to_owned(), "target".to_owned()] }
	}

	#[test]
	fn clock_and_spent_format_cleanly() {
		assert_eq!(clock_text(0), "00:00");
		assert_eq!(clock_text(65), "01:05");
		assert_eq!(clock_text(3661), "1:01:01");
		assert_eq!(spent_text(0.0), "under a minute");
		assert_eq!(spent_text(59.9), "under a minute");
		assert_eq!(spent_text(60.0), "1 minute");
		assert_eq!(spent_text(185.0), "3 minutes");
	}

	#[test]
	fn format_used_pause_and_empty_lines_match_plain_words() {
		assert_eq!(format_line(1, None), "1 question, no time limit");
		assert_eq!(format_line(4, Some(45)), "4 questions, 45 minutes");
		assert_eq!(used_line(34, Some(45)), "34 of 45 minutes");
		assert_eq!(used_line(1, None), "1 minute");
		assert_eq!(used_line(12, None), "12 minutes");
		assert_eq!(pause_line(0, 0), None);
		assert_eq!(pause_line(1, 120).as_deref(), Some("Paused once, for 2 minutes"));
		assert_eq!(pause_line(2, 40).as_deref(), Some("Paused twice, for under a minute"));
		assert_eq!(pause_line(3, 180).as_deref(), Some("Paused 3 times, for 3 minutes"));
		assert_eq!(empty_line(3, 3), "You haven't answered any question yet.");
		assert_eq!(empty_line(3, 1), "1 question is still empty.");
		assert_eq!(empty_line(3, 2), "2 questions are still empty.");
	}

	#[test]
	fn example_call_and_line_and_next_question_behave_as_expected() {
		let f = two_sum();
		assert_eq!(example_call(&f, "[[2,7,11], 9]"), "twoSum([2,7,11], 9)");
		assert_eq!(example_line(Some("[0,1]"), None, true, "[0,1]"), "returned [0,1]");
		assert_eq!(example_line(Some("[1,0]"), None, false, "[0,1]"), "returned [1,0], expected [0,1]");
		assert_eq!(example_line(None, Some("TypeError: bad"), false, "[0,1]"), "TypeError: bad");
		assert_eq!(next_question(&[true, false, true], 0), 1);
		assert_eq!(next_question(&[false, true, true], 1), 0);
		assert_eq!(next_question(&[true, false, true], 1), 2);
		assert_eq!(next_question(&[true, true, true], 0), 1);
		assert_eq!(next_question(&[true, true, true], 2), 0);
	}

	#[test]
	fn an_answer_is_written_words_or_edited_code_never_the_starter() {
		let f = two_sum();
		let mut code = work_of(Some(&f), None, MockLanguage::Javascript);
		assert!(!is_answered(Some(&f), &code));
		code.set_code(MockLanguage::Python, "def twoSum(nums, target):\n    return [0, 1]\n".to_owned());
		assert!(is_answered(Some(&f), &code));
		let mut text = work_of(None, None, MockLanguage::Javascript);
		text.text = "  \n".to_owned();
		assert!(!is_answered(None, &text));
		text.text = "A queue.".to_owned();
		assert!(is_answered(None, &text));
	}

	#[test]
	fn an_answer_is_saved_when_its_words_or_code_are_whatever_its_time() {
		let f = two_sum();
		let mut saved = SavedAnswer { text: "A queue.".to_owned(), language: None, js_code: None, py_code: None, seconds: 5.0 };
		let mut text = work_of(None, Some(&saved), MockLanguage::Javascript);
		text.seconds = 90.0;
		assert!(is_saved(None, &text, Some(&saved)));
		text.text = "A queue, first in first out.".to_owned();
		assert!(!is_saved(None, &text, Some(&saved)));
		assert!(!is_saved(None, &text, None));

		let mut code = work_of(Some(&f), None, MockLanguage::Javascript);
		assert!(is_saved(Some(&f), &code, None), "untouched starter code is nothing to save");
		let python = "def twoSum(nums, target):\n    return [0, 1]\n";
		code.set_code(MockLanguage::Python, python.to_owned());
		assert!(!is_saved(Some(&f), &code, None));
		saved = SavedAnswer { text: python.to_owned(), language: Some(MockLanguage::Python), js_code: None, py_code: Some(python.to_owned()), seconds: 5.0 };
		assert!(is_saved(Some(&f), &code, Some(&saved)));
	}

	#[test]
	fn code_work_omits_untouched_starter_and_keeps_edited_languages() {
		let f = two_sum();
		let mut work = work_of(Some(&f), None, MockLanguage::Javascript);
		assert_eq!(work.js_code, "function twoSum(nums, target) {\n  \n}\n");
		assert!(work.py_code.starts_with("def twoSum(nums, target):"));
		let untouched = answer_json(Some(&f), &work);
		assert_eq!(untouched["text"].as_str(), Some(""));
		assert!(untouched["code"].as_obj().is_some_and(|m| m.is_empty()));

		work.set_code(MockLanguage::Python, "def twoSum(nums, target):\n    return [0, 1]\n".to_owned());
		work.language = MockLanguage::Python;
		let saved = answer_json(Some(&f), &work);
		assert_eq!(saved["language"].as_str(), Some("python"));
		assert_eq!(saved["text"].as_str(), Some("def twoSum(nums, target):\n    return [0, 1]\n"));
		assert!(saved["code"]["javascript"].is_null());
	}

	#[test]
	fn ended_by_time_excludes_paused_spans() {
		assert!(ended_by_time(Some(0), Some(60_000 * 30), Some(30), 0.0));
		assert!(!ended_by_time(Some(0), Some(60_000 * 30), Some(30), 60_000.0 * 5.0));
		assert!(ended_by_time(Some(0), Some(60_000 * 35), Some(30), 60_000.0 * 5.0));
		assert!(!ended_by_time(Some(0), Some(60_000 * 30), None, 0.0));
	}
}
