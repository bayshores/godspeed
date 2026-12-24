//! The teacher's figures as text: the colors one may name, its root tag, and a copy in the colors
//! of white paper.

/// The colors a figure may name. The window swaps in its own values, so a figure reads on the glass.
pub const FIGURE_COLORS: [&str; 4] = ["var(--ink)", "var(--soft)", "var(--accent)", "var(--paper)"];

/// What the names are on white paper.
const ON_WHITE: [&str; 4] = ["#24231f", "#6d6b62", "#3f6787", "#ffffff"];

/// The figure with `colors` for the names; none when it names none of them and so brings its own
/// colors for a white sheet.
pub fn recolored(svg: &str, colors: [&str; 4]) -> Option<String> {
	let names_one = FIGURE_COLORS.iter().any(|name| svg.contains(name));
	names_one.then(|| FIGURE_COLORS.iter().zip(colors).fold(svg.to_owned(), |svg, (name, color)| svg.replace(name, color)))
}

/// The figure in dark ink, for white paper: what the teacher looks at.
pub fn on_white(svg: &str) -> String {
	recolored(svg, ON_WHITE).unwrap_or_else(|| svg.to_owned())
}

/// The figure as a file of its own: in dark ink on a white sheet, so it reads in any app. One that
/// brings its own colors stays as it is.
pub fn on_a_sheet(svg: &str) -> String {
	let Some(mut shown) = recolored(svg, ON_WHITE) else { return svg.to_owned() };
	let Some(root) = shown.strip_prefix("<svg") else { return shown };
	let end = tag_end(root);
	if let Some([left, top, width, height]) = view_box(&attributes(&root[..end])).filter(|_| end < root.len()) {
		// Written as a style, which wins over the rules the figure may set for its shapes.
		let sheet = format!("<rect x=\"{left}\" y=\"{top}\" width=\"{width}\" height=\"{height}\" style=\"fill:#ffffff;stroke:none;opacity:1;fill-opacity:1\"/>");
		shown.insert_str("<svg".len() + end + 1, &sheet);
	}
	shown
}

/// Where a tag that opens at `tag`'s start ends: the index of its `>`, quoted values skipped.
pub fn tag_end(tag: &str) -> usize {
	let mut quote = None;
	for (i, c) in tag.char_indices() {
		match (quote, c) {
			(None, '"' | '\'') => quote = Some(c),
			(Some(q), _) if q == c => quote = None,
			(None, '>') => return i,
			_ => {}
		}
	}
	tag.len()
}

/// A start tag's attributes after its name, as (name, value).
pub fn attributes(mut rest: &str) -> Vec<(&str, &str)> {
	let mut out = Vec::new();
	loop {
		rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
		let name_len = rest.find(|c: char| c.is_whitespace() || c == '=' || c == '/').unwrap_or(rest.len());
		if name_len == 0 {
			return out;
		}
		let name = &rest[..name_len];
		rest = rest[name_len..].trim_start();
		let Some(after) = rest.strip_prefix('=') else {
			out.push((name, ""));
			continue;
		};
		let after = after.trim_start();
		let (value, left) = match after.chars().next() {
			Some(q @ ('"' | '\'')) => after[1..].split_once(q).unwrap_or((&after[1..], "")),
			_ => after.split_at(after.find(char::is_whitespace).unwrap_or(after.len())),
		};
		out.push((name, value));
		rest = left;
	}
}

/// The view box as left, top, width and height, when the root names four numbers with a real size.
pub fn view_box(root: &[(&str, &str)]) -> Option<[f64; 4]> {
	let value = root.iter().find(|(name, _)| *name == "viewBox")?.1;
	let numbers: Vec<f64> = value.split(|c: char| c.is_whitespace() || c == ',').filter(|n| !n.is_empty()).map(str::parse).collect::<Result<_, _>>().ok()?;
	match numbers[..] {
		[left, top, width, height] if width > 0.0 && height > 0.0 => Some([left, top, width, height]),
		_ => None,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_figures_file_is_dark_on_a_white_sheet_the_size_of_its_view_box() {
		let svg = r#"<svg width="40" height="20" aria-label="a > b" viewBox="-3 7 40 20"><path stroke="var(--ink)" fill="var(--paper)"/></svg>"#;
		let sheet = r##"<rect x="-3" y="7" width="40" height="20" style="fill:#ffffff;stroke:none;opacity:1;fill-opacity:1"/>"##;
		assert_eq!(on_a_sheet(svg), format!(r##"<svg width="40" height="20" aria-label="a > b" viewBox="-3 7 40 20">{sheet}<path stroke="#24231f" fill="#ffffff"/></svg>"##));
	}

	#[test]
	fn a_figure_with_its_own_colors_keeps_them() {
		let svg = r#"<svg viewBox="0 0 100 50"><rect fill="blue"/></svg>"#;
		assert_eq!(recolored(svg, ["#000", "#666", "#f00", "#fff"]), None);
		assert_eq!(on_a_sheet(svg), svg);
	}
}
