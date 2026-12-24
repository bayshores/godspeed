//! Glob matching for find and grep, with fd's rules: a pattern without a slash matches the
//! file's name at any depth; one with a slash matches the path from the search folder. A name
//! matches however it and the pattern store their accents.

use std::path::Path;

use gs_base::config::resolve;
use gs_base::re::{self, Re};
use gs_base::text::composed;

/// Expands the first `{a,b}` and then what is left: `*.{ts,tsx}` gives `*.ts`, `*.tsx`.
fn expand_braces(pattern: &str) -> Vec<String> {
	let Some(open) = pattern.find('{') else { return vec![pattern.to_owned()] };
	let Some(close) = pattern[open..].find('}').map(|i| open + i) else { return vec![pattern.to_owned()] };
	let (before, after) = (&pattern[..open], &pattern[close + 1..]);
	pattern[open + 1..close].split(',').flat_map(|alt| expand_braces(&format!("{before}{alt}{after}"))).collect()
}

/// Parses a glob character class `[...]` (with `[!...]` or `[^...]` negation) starting at `start`.
/// Returns the regex fragment and the index of the closing `]`, or `None` when unclosed or invalid
/// so the caller falls back cleanly to a literal `[`.
fn parse_char_class(chars: &[char], start: usize) -> Option<(String, usize)> {
	let mut j = start + 1;
	if j >= chars.len() {
		return None;
	}
	let negated = matches!(chars[j], '!' | '^');
	if negated {
		j += 1;
	}
	if j >= chars.len() {
		return None;
	}
	let mut body = String::new();
	// A literal `]` right at the start of a class is part of the class only when a later `]` closes it.
	if chars[j] == ']' {
		body.push_str("\\]");
		j += 1;
	}
	while j < chars.len() && chars[j] != ']' {
		match chars[j] {
			'\\' => body.push_str("\\\\"),
			'[' => body.push_str("\\["),
			c => body.push(c),
		}
		j += 1;
	}
	if j >= chars.len() || body.is_empty() {
		return None;
	}
	// A negated glob class never crosses a directory separator.
	let fragment = if negated { format!("(?:(?!/)[^{body}])") } else { format!("[{body}]") };
	Re::try_new(&fragment, "i").ok()?;
	Some((fragment, j))
}

/// A glob as a case-insensitive anchored regex: `*` stays within a segment, `**` crosses `/` (and
/// eats the `/` after it), `?` is one unit, `[...]` is a character class, and everything else is
/// literal. Invalid or unclosed classes fall back to literal characters instead of panicking.
fn glob_to_regex(glob: &str) -> Re {
	let chars: Vec<char> = glob.chars().collect();
	let mut pattern = String::new();
	let mut i = 0;
	while i < chars.len() {
		match chars[i] {
			'*' if chars.get(i + 1) == Some(&'*') => {
				pattern.push_str("[\\s\\S]*");
				i += 1;
				if chars.get(i + 1) == Some(&'/') {
					i += 1;
				}
			}
			'*' => pattern.push_str("[^/]*"),
			'?' => pattern.push_str("[^/]"),
			'[' => match parse_char_class(&chars, i) {
				Some((fragment, close)) => {
					pattern.push_str(&fragment);
					i = close;
				}
				None => pattern.push_str("\\["),
			},
			c => pattern.push_str(&re::escape(&c.to_string())),
		}
		i += 1;
	}
	Re::try_new(&format!("^{pattern}$"), "i").unwrap_or_else(|_| Re::new(&format!("^{}$", re::escape(glob)), "i"))
}

/// How long the full path of `folder` is at the start of `glob`, which has `/` separators. A drive or
/// `/` itself is no such folder: a leading `/` stands for the top of the search folder.
fn folder_length(glob: &str, folder: &Path) -> Option<usize> {
	let folder = resolve(folder);
	folder.parent()?;
	let text = with_slashes(&folder.to_string_lossy());
	let named = glob.get(..text.len()).is_some_and(|start| start.eq_ignore_ascii_case(&text));
	(named && matches!(glob[text.len()..].chars().next(), None | Some('/'))).then_some(text.len())
}

/// A path or glob with `/` separators. Only Windows takes a `\` for one.
fn with_slashes(text: &str) -> String {
	if cfg!(windows) { text.replace('\\', "/") } else { text.to_owned() }
}

/// A glob that starts with `~/` or with the full path of `dir` or `home`, as the folder it names and
/// the glob from there. The folder ends before the first wildcard.
fn split_full_path(glob: &str, dir: &Path, home: &Path) -> Option<(String, String)> {
	let glob = with_slashes(glob);
	let start = if glob.starts_with("~/") { 1 } else { [dir, home].into_iter().find_map(|folder| folder_length(&glob, folder))? };
	let below = &glob[start..];
	let wildcard = below.find(['*', '?', '[', '{']).unwrap_or(below.len());
	let (folder, rest) = glob.split_at(start + below[..wildcard].rfind('/').unwrap_or(0));
	let rest = rest.trim_start_matches('/');
	Some((folder.to_owned(), if rest.is_empty() { "*" } else { rest }.to_owned()))
}

enum Alternative {
	/// A pattern without a slash, tested against the file's name.
	Name(Re),
	/// A pattern with a slash, tested against the path from the search folder.
	Path(Re),
}

pub(crate) struct GlobMatcher(Vec<Alternative>);

impl GlobMatcher {
	/// The matcher for the glob a call gave as `argument` for a search in `dir`. Paths are matched
	/// from `dir`, so a glob with a full path finds nothing, which reads as if the files were not
	/// there: it is refused with the call to make.
	pub fn in_folder(glob: &str, argument: &str, dir: &Path, home: &Path) -> Result<GlobMatcher, String> {
		match split_full_path(glob, dir, home) {
			Some((folder, rest)) => {
				Err(format!("The {argument} is matched from the search folder, so it cannot start with a full path. Make the same call with path \"{folder}\" and {argument} \"{rest}\"."))
			}
			None => Ok(GlobMatcher::new(glob.strip_prefix("./").unwrap_or(glob))),
		}
	}

	fn new(pattern: &str) -> GlobMatcher {
		GlobMatcher(
			expand_braces(&composed(pattern))
				.into_iter()
				.map(|alt| {
					if !alt.contains('/') {
						return Alternative::Name(glob_to_regex(&alt));
					}
					let anchored = alt.starts_with('/') || alt.starts_with("**/") || alt == "**";
					let effective = if anchored { alt } else { format!("**/{alt}") };
					Alternative::Path(glob_to_regex(effective.strip_prefix('/').unwrap_or(&effective)))
				})
				.collect(),
		)
	}

	/// `relative` is the path from the search folder, with `/` separators. It is tried as the disk
	/// gives it first, so "*Cafe*" finds a "Café" that stores its accent apart.
	pub fn matches(&self, relative: &str) -> bool {
		self.fits(relative) || (!relative.is_ascii() && self.fits(&composed(relative)))
	}

	fn fits(&self, relative: &str) -> bool {
		let name = relative.rsplit('/').next().unwrap_or(relative);
		self.0.iter().any(|alt| match alt {
			Alternative::Name(re) => re.test(name),
			Alternative::Path(re) => re.test(relative),
		})
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn hit(pattern: &str, path: &str) -> bool {
		GlobMatcher::new(pattern).matches(path)
	}

	#[test]
	fn braces_expand_and_nest() {
		assert_eq!(expand_braces("*.{ts,tsx}"), ["*.ts", "*.tsx"]);
		assert_eq!(expand_braces("a{b,c}d{e,f}"), ["abde", "abdf", "acde", "acdf"]);
		assert_eq!(expand_braces("a{b"), ["a{b"]);
		assert_eq!(expand_braces("plain"), ["plain"]);
	}

	#[test]
	fn names_match_at_any_depth() {
		assert!(hit("*.txt", "a.txt"));
		assert!(hit("*.txt", "deep/er/a.txt"));
		assert!(!hit("*.txt", "a.txt.bak"));
		assert!(hit("?.txt", "sub/a.txt"));
		assert!(!hit("?.txt", "ab.txt"));
		assert!(hit("*.{md,ts}", "x/y.md"));
	}

	#[test]
	fn paths_get_an_implied_deep_prefix() {
		assert!(hit("deep/*.ts", "sub/deep/x.ts"));
		assert!(!hit("deep/*.ts", "sub/deep/deeper/x.ts"));
		assert!(hit("sub/deep/**", "sub/deep/deeper/z.ts"));
		assert!(hit("/sub/c.md", "sub/c.md"));
		assert!(!hit("/sub/c.md", "x/sub/c.md"));
		assert!(hit("**", "any/thing"));
		assert!(hit("**/*.ts", "a/b.ts"));
		assert!(hit("**/*.ts", "b.ts"));
	}

	#[test]
	fn a_name_matches_however_its_accent_is_stored() {
		assert!(hit("*\u{dc}bung*", "Blatt/U\u{308}bung 7.pdf"));
		assert!(hit("*U\u{308}bung*", "Blatt/\u{dc}bung 7.pdf"));
		assert!(hit("*U\u{308}bung*", "Blatt/U\u{308}bung 7.pdf"));
		assert!(hit("\u{dc}bungen/*.pdf", "Mathe/U\u{308}bungen/7.pdf"));
		assert!(hit("*Cafe*", "Cafe\u{301}.md"));
		assert!(!hit("*Ubung*", "\u{dc}bung 7.pdf"));
	}

	#[test]
	fn a_question_mark_is_one_utf16_unit() {
		assert!(!hit("?", "\u{1f600}"));
		assert!(hit("??", "\u{1f600}"));
	}

	#[test]
	fn character_classes_and_case_folding_work_without_panicking() {
		assert!(hit("*[Hh][Ww]7*", "HW7_F26.pdf"));
		assert!(hit("*hw7*", "HW7_F26.pdf"));
		assert!(hit("*[Hh][Ww]7*", "course/hw7_f26.pdf"));
		assert!(hit("file[0-9].pdf", "File4.PDF"));
		assert!(!hit("file[0-9].pdf", "fileA.pdf"));
		assert!(hit("file[!0-9].pdf", "fileA.pdf"));
		assert!(!hit("file[!0-9].pdf", "file5.pdf"));
		assert!(hit("file[^0-9].pdf", "fileA.pdf"));
		assert!(!hit("file[^0-9].pdf", "file5.pdf"));
		assert!(!hit("a[!x]b", "a/b"), "negated class does not cross /");
		// Unclosed brackets, empty brackets, nested brackets, and reversed ranges never panic and fall back cleanly.
		assert!(hit("[", "["));
		assert!(hit("[!", "[!"));
		assert!(hit("[[a]]", "[]"));
		assert!(hit("[[a]]", "a]"));
		assert!(hit("a[b", "a[b"));
		assert!(!hit("a[b", "ab"));
		assert!(hit("a[]b", "a[]b"));
		assert!(hit("a[]b]", "a]"));
		assert!(hit("a[]b]", "ab"));
		assert!(hit("a[z-a]b", "a[z-a]b"));
		// Regex metacharacters in file names are matched literally, and Unicode letters fold case.
		assert!(hit("notes (1)+$2^3.pdf", "notes (1)+$2^3.pdf"));
		assert!(!hit("notes (1)+$2^3.pdf", "notes 1+$2^3.pdf"));
		assert!(hit("*ü*", "Übung_7.pdf"));
	}
}
