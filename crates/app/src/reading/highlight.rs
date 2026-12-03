//! Completes GPUI Kit's C++ tree-sitter highlight query by prepending the C highlight query.
//!
//! GPUI Kit registers C++ with the C++ tree-sitter query alone, which omits C's base rules for
//! keywords (`if`, `for`, `return`), primitive types, strings, numbers, comments and `#include`.
//! Re-registering `"cpp"` with both queries concatenated fixes `"cpp"` and `"c++"` (via the
//! registry's alias fallback) plus `"cc"`, `"cxx"` and `"hpp"`, with no extra crate dependencies.

use std::sync::Once;

use gpui_kit::component::highlighter::{GrammarConfig, LanguageRegistry};

static INSTALLED: Once = Once::new();

/// Extra fenced-code aliases that GPUI Kit's built-in alias table does not map to `"cpp"`.
const EXTRA_CPP_NAMES: [&str; 3] = ["cc", "cxx", "hpp"];

/// Installs the combined C + C++ highlight query into GPUI Kit's language registry once.
pub(crate) fn install_cpp_highlights() {
	INSTALLED.call_once(|| {
		let registry = LanguageRegistry::singleton();
		let (Some(c), Some(cpp)) = (registry.language("c"), registry.language("cpp")) else {
			return;
		};
		let Some(language) = cpp.language else {
			return;
		};
		let combined = format!("{}\n{}", c.highlights, cpp.highlights);
		let config = GrammarConfig::new("cpp", language, cpp.injection_languages, &combined, &cpp.injections, &cpp.locals);
		registry.register("cpp", &config);
		for alias in EXTRA_CPP_NAMES {
			registry.register(alias, &config);
		}
	});
}

#[cfg(test)]
mod tests {
	use gpui_kit::component::Rope;
	use gpui_kit::component::highlighter::{HighlightTheme, SyntaxHighlighter};

	use super::*;

	#[test]
	fn cpp_highlighter_colors_c_and_cpp_tokens() {
		install_cpp_highlights();
		let source = "#include <vector>\n// comment\nstd::vector<int> v = {1, 2};\nif (auto x = v.size()) return \"ok\";\n";
		let rope = Rope::from_str(source);
		let theme = HighlightTheme::default_dark();

		for tag in ["cpp", "c++", "cc"] {
			let mut highlighter = SyntaxHighlighter::new(tag);
			assert!(highlighter.update(None, &rope, None), "{tag}: parse failed");
			let styles = highlighter.styles(&(0..source.len()), theme.as_ref());
			let has_style_on = |needle: &str| {
				let start = source.find(needle).unwrap();
				let end = start + needle.len();
				styles.iter().any(|(range, style)| range.start < end && range.end > start && style.color.is_some())
			};
			for token in ["#include", "// comment", "int", "vector", "1", "if", "auto", "return", "\"ok\""] {
				assert!(has_style_on(token), "{tag}: token {token:?} received no highlight color");
			}
		}
	}
}
