//! The app's colors, fonts and corners as a plugin's page gets them, under the MCP Apps variable
//! names that `docs/plugins/host-tools.md` lists.

use gpui_kit::Hsla;
use gs_base::base64;
use gs_json::{Json, Obj, json};

use crate::kit::lesson::figure_image::rgb;
use crate::look::fonts::UI_REGULAR;
use crate::look::tint::seen;
use crate::look::tokens::Tokens;

/// `hostContext.styles` for the handshake. The page cannot draw the window's background behind
/// itself, so its ground is the panel as seen, and every color is solid. Words are made light
/// enough to read on the ground and on a chosen row.
pub(super) fn styles(tokens: &Tokens) -> Json {
	let ground = tokens.panel();
	let chosen = tokens.surface.selected;
	let on_ground = |color: Hsla| css(seen(color, ground));
	let words = |ink: Hsla| css(tokens.panel_ink(ink, ground, chosen));
	let corner = || format!("{}px", f32::from(tokens.radius.key));
	let variables = [
		("--color-background-primary", css(ground)),
		("--color-background-secondary", on_ground(tokens.glass.card.fill)),
		("--color-background-tertiary", on_ground(chosen)),
		("--color-background-inverse", on_ground(tokens.text.max)),
		("--color-text-primary", words(tokens.text.one)),
		("--color-text-secondary", words(tokens.text.two)),
		("--color-text-tertiary", words(tokens.text.three)),
		("--color-text-inverse", css(ground)),
		("--color-text-danger", words(tokens.status.wrong)),
		("--color-text-success", words(tokens.status.right)),
		("--color-border-primary", on_ground(tokens.surface.border)),
		("--color-ring-primary", on_ground(tokens.ring.color)),
		("--font-sans", format!("\"{}\", system-ui, sans-serif", tokens.fonts.ui)),
		("--font-mono", format!("\"{}\", ui-monospace, monospace", tokens.fonts.mono)),
		("--border-radius-xs", corner()),
		("--border-radius-sm", corner()),
		("--border-radius-md", corner()),
		("--border-radius-lg", corner()),
	]
	.into_iter()
	.collect::<Obj>();
	// The page's policy lets it read a font only from its own folder or from a data address.
	let fonts = format!("@font-face {{ font-family: \"{}\"; src: url(data:font/ttf;base64,{}) format(\"truetype\"); }}", tokens.fonts.ui, base64::encode(UI_REGULAR));
	json!({ "variables": Json::Obj(variables), "css": { "fonts": fonts } })
}

/// The opaque `color` as CSS writes it.
fn css(color: Hsla) -> String {
	let [r, g, b] = rgb(color);
	format!("#{r:02x}{g:02x}{b:02x}")
}

#[cfg(test)]
mod tests {
	use gs_core::records::settings_look::{DARKNESS_LEAST, DARKNESS_START};

	use super::*;
	use crate::look::derive_theme::{AppearanceSpec, contrast_ratio, derive_quiet_tokens};
	use crate::look::ground::{Backdrop, Ground, plain};

	const HOST_TOOLS: &str = include_str!("../../../../docs/plugins/host-tools.md");

	/// Every variable the table of "The look" names; `-sm` there stands for the name before it with
	/// that ending.
	fn promised() -> Vec<String> {
		let look = HOST_TOOLS.split("## The look").nth(1).unwrap();
		let mut names: Vec<String> = Vec::new();
		for row in look.lines().filter(|line| line.starts_with("| `--")) {
			for name in row.split('|').nth(1).unwrap().split('`').filter(|part| part.starts_with('-')) {
				let full = if name.starts_with("--") { name.to_owned() } else { format!("{}{name}", names.last().unwrap().rsplit_once('-').unwrap().0) };
				names.push(full);
			}
		}
		names
	}

	fn channels(color: &Json) -> [f64; 3] {
		let hex = color.as_str().and_then(|c| c.strip_prefix('#')).filter(|c| c.len() == 6).unwrap_or_else(|| panic!("{color:?} is not a solid color"));
		[0_usize, 2, 4].map(|at| f64::from(u8::from_str_radix(&hex[at..at + 2], 16).unwrap()) / 255.)
	}

	#[test]
	fn the_page_gets_every_variable_the_docs_name_and_the_apps_font() {
		let styles = styles(&derive_quiet_tokens(&AppearanceSpec::default()));
		let names = promised();
		assert!(names.iter().any(|name| name == "--border-radius-lg"), "the reader of the table is broken: {names:?}");
		let sent: Vec<&String> = styles["variables"].as_obj().unwrap().keys().collect();
		for name in &names {
			assert!(sent.contains(&name), "{name} is in the docs and is not sent");
		}
		for name in sent {
			assert!(names.contains(name), "{name} is sent and is not in the docs");
		}
		assert!(styles["variables"]["--font-sans"].str_or_empty().starts_with("\"Geist\""));
		assert!(styles["css"]["fonts"].str_or_empty().starts_with("@font-face { font-family: \"Geist\"; src: url(data:font/ttf;base64,"));
	}

	#[test]
	fn the_colors_are_solid_and_the_words_read_on_the_pages_ground() {
		let backgrounds = [
			(Backdrop::fog_start(), DARKNESS_START),
			(Backdrop::fog_start(), DARKNESS_LEAST),
			(Backdrop::SeeThrough, DARKNESS_LEAST),
			(Backdrop::Color(plain(0xf0f0f0)), DARKNESS_LEAST),
		];
		for (backdrop, darkness) in backgrounds {
			let mut tokens = derive_quiet_tokens(&AppearanceSpec::default());
			tokens.ground = Ground::of(&backdrop, darkness as f32);
			tokens.follow_tint(tokens.tint);
			let styles = styles(&tokens);
			let color = |name: &str| channels(&styles["variables"][format!("--color-{name}").as_str()]);
			let ground = color("background-primary");
			for ink in ["text-primary", "text-secondary", "text-tertiary", "text-danger", "text-success"] {
				let ratio = contrast_ratio(color(ink), ground);
				assert!(ratio >= 4.5, "{ink} has a contrast of {ratio:.2} on the ground at darkness {darkness}");
			}
			assert!(contrast_ratio(color("text-inverse"), color("background-inverse")) >= 4.5);
			for part in ["background-secondary", "background-tertiary", "border-primary", "ring-primary"] {
				assert_ne!(color(part), ground, "{part} is told apart from the ground");
			}
		}
	}
}
