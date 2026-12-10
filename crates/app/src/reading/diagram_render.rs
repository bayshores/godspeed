//! Pure Mermaid -> SVG -> `RenderImage` pipeline using `merman` (MIT/Apache-2.0, no ELK) and
//! `resvg`, themed to Quiet's live `Tokens` palette and cached across frames.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::{App, Global, Hsla, RenderImage, Rgba, SharedString, Window};
use image::{Frame, RgbaImage};
use merman::diagram_theme::{DiagramTheme, DiagramThemeCompiler, ThemeDesignTokenValueV1, ThemePreset, ThemeRecipeV1, ThemeValueV1};
use merman::svg::{CssOverridePolicy, SvgOutputPolicy, SvgPipelinePreset, SvgRenderOptions};
use merman::{OperationControl, RenderOutput, RenderRequest, Renderer, SvgRequest};
use resvg::{tiny_skia, usvg};

use crate::kit::lesson::figure_image::free;
use crate::look::tint;
use crate::look::tokens::Tokens;

/// Maximum cached rasterized diagrams kept in memory.
const MAX_CACHED_DIAGRAMS: usize = 48;
/// Deadline for `merman` layout/SVG rendering on a background thread.
const MERMAID_DEADLINE: Duration = Duration::from_secs(5);
/// Maximum raster width in device pixels for inline vs enlarged modal renders.
pub(super) const INLINE_MAX_PX: f32 = 1400.;
pub(super) const FOCUS_MAX_PX: f32 = 2200.;

/// RGB colors extracted from Quiet's active `Tokens` so diagrams harmonize with dark and light looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct DiagramPalette {
	pub(crate) page: [u8; 3],
	pub(crate) raised: [u8; 3],
	pub(crate) hover: [u8; 3],
	pub(crate) track: [u8; 3],
	pub(crate) text_one: [u8; 3],
	pub(crate) text_two: [u8; 3],
	pub(crate) text_three: [u8; 3],
	pub(crate) accent: [u8; 3],
	pub(crate) is_dark: bool,
}

/// The lightness of a diagram's page: the panel as seen over the fog, without a tint.
const DIAGRAM_PAGE_L: f32 = 0.2;

impl DiagramPalette {
	/// A diagram is a picture drawn once, so its colors are the glass's as seen on one gray page
	/// that no tint changes: a space change would otherwise draw it again on every frame of the glide.
	pub(crate) fn from_tokens(tokens: &Tokens) -> Self {
		let page = gpui_kit::hsla(0., 0., DIAGRAM_PAGE_L, 1.);
		let seen = |fill: Hsla| to_rgb(tint::seen(fill, page));
		let white = |alpha: f32| gpui_kit::white().opacity(alpha);
		Self {
			page: to_rgb(page),
			raised: seen(tokens.glass.card.fill),
			hover: seen(tokens.surface.hover),
			track: seen(tokens.surface.border),
			text_one: seen(white(0.9)),
			text_two: seen(white(0.7)),
			text_three: seen(white(0.7)),
			accent: to_rgb(tokens.spaces[0].spot),
			is_dark: true,
		}
	}
	fn page_hex(self) -> String {
		format!("#{:02x}{:02x}{:02x}", self.page[0], self.page[1], self.page[2])
	}

	fn theme_tokens(self) -> [(&'static str, String); 14] {
		let hex = |c: [u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
		[
			("canvas", hex(self.page)),
			("surface", hex(self.raised)),
			("surface-alt", hex(self.hover)),
			("text", hex(self.text_one)),
			("subtle-text", hex(self.text_two)),
			("border", hex(self.track)),
			("line", hex(self.text_three)),
			("accent", hex(self.accent)),
			("edge-label-background", hex(self.page)),
			("cluster-background", hex(self.hover)),
			("cluster-border", hex(self.track)),
			("actor-background", hex(self.raised)),
			("actor-border", hex(self.track)),
			("actor-text", hex(self.text_one)),
		]
	}
}

fn to_rgb(color: Hsla) -> [u8; 3] {
	let rgba = Rgba::from(color);
	let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
	[byte(rgba.r), byte(rgba.g), byte(rgba.b)]
}

/// Returns `true` when a fenced code block's raw Markdown source has not yet received its closing
/// fence (i.e. while the teacher is still streaming the diagram).
pub(crate) fn is_fence_incomplete(raw_source: &str) -> bool {
	let trimmed_start = raw_source.trim_start_matches([' ', '\t']);
	let marker = match trimmed_start.as_bytes().first() {
		Some(b'`') => '`',
		Some(b'~') => '~',
		_ => return false,
	};
	let open_len = trimmed_start.chars().take_while(|&ch| ch == marker).count();
	if open_len < 3 {
		return false;
	}
	let mut lines = raw_source.lines();
	let _opening = lines.next();
	let Some(last) = lines.rev().find(|line| !line.trim().is_empty()) else { return true };
	let rest = last.trim();
	!(rest.len() >= open_len && rest.chars().all(|ch| ch == marker))
}

/// Font database for every `resvg` SVG and Mermaid render: the app's bundled faces, so figure
/// text matches the page, then the system's for characters those lack. usvg takes the first face
/// in load order that has a missing character, so the signs face loads first.
static SVG_FONT_DB: LazyLock<(Arc<usvg::fontdb::Database>, String)> = LazyLock::new(|| {
	let mut db = usvg::fontdb::Database::new();
	db.load_font_data(crate::look::fonts::FIGURE_SIGNS.to_vec());
	for file in crate::look::fonts::FILES {
		db.load_font_data(file.to_vec());
	}
	db.load_system_fonts();
	let fonts = crate::look::quiet::tokens().fonts;
	let (ui, mono) = (fonts.ui.to_owned(), fonts.mono.to_owned());
	db.set_sans_serif_family(ui.clone());
	db.set_serif_family(ui.clone());
	db.set_cursive_family(ui.clone());
	db.set_fantasy_family(ui.clone());
	db.set_monospace_family(mono);
	(Arc::new(db), ui)
});

/// The shared font database and its default family for `resvg`.
pub(crate) fn shared_svg_fonts() -> &'static (Arc<usvg::fontdb::Database>, String) {
	&SVG_FONT_DB
}

fn compile_quiet_theme(palette: DiagramPalette) -> Result<DiagramTheme, String> {
	let compiler = DiagramThemeCompiler::new();
	let preset = if palette.is_dark { ThemePreset::EditorDark } else { ThemePreset::EditorLight };
	let mut recipe = compiler.export_preset(preset).map_err(|err| err.to_string())?;
	if let ThemeRecipeV1::Design { design } = &mut recipe {
		for (name, hex) in palette.theme_tokens() {
			if let Some(token) = design.tokens.get_mut(name)
				&& let ThemeDesignTokenValueV1::Color(color) = &mut token.value
			{
				*color = ThemeValueV1::Literal(hex);
			}
		}
	}
	compiler.compile_recipe(recipe).map_err(|err| err.to_string())
}

/// Renders Mermaid `source` to a `resvg`-safe SVG string styled for `palette`.
pub(crate) fn render_mermaid_svg(source: &str, palette: DiagramPalette) -> Result<String, String> {
	let trimmed = source.trim();
	if trimmed.is_empty() {
		return Err("Diagram source is empty.".to_owned());
	}
	let theme = compile_quiet_theme(palette)?;
	let policy = SvgOutputPolicy {
		preset: SvgPipelinePreset::ResvgSafe,
		css_override_policy: CssOverridePolicy::StripExistingImportant,
		root_background_color: Some(palette.page_hex()),
		..SvgOutputPolicy::default()
	};
	let request = SvgRequest {
		options: SvgRenderOptions { diagram_id: Some("gs-mermaid".to_owned()), ..SvgRenderOptions::default() },
		pipeline: Some(policy.pipeline()),
		..SvgRequest::default()
	};
	let output = Renderer::new()
		.render(RenderRequest::svg(trimmed, OperationControl::new().with_deadline(MERMAID_DEADLINE), request).with_theme(theme))
		.map_err(|err| err.to_string())?;
	match output {
		RenderOutput::Svg(Some(svg)) => Ok(svg.into_parts().0),
		_ => Err("Could not recognize a Mermaid diagram.".to_owned()),
	}
}

/// Rasterizes a `resvg`-safe SVG string into a GPUI `RenderImage` with its natural logical size.
fn rasterize_diagram(svg: &str, bg: [u8; 3], max_px: f32) -> Result<(Arc<RenderImage>, f32, f32), String> {
	let (fontdb, default_family) = shared_svg_fonts();
	let opts = usvg::Options { font_family: default_family.clone(), font_size: 16.0, languages: vec!["en".to_owned()], fontdb: fontdb.clone(), ..usvg::Options::default() };
	let tree = usvg::Tree::from_str(svg, &opts).map_err(|err| err.to_string())?;
	let natural = tree.size();
	let (w, h) = (natural.width().max(1.0), natural.height().max(1.0));
	// Keep 2x Retina sharpness for normal diagrams while scaling oversized ones uniformly to preserve aspect ratio.
	let scale = (max_px / w.max(h)).min(2.0);
	let px_w = (w * scale).round().clamp(1.0, max_px) as u32;
	let px_h = (h * scale).round().clamp(1.0, max_px) as u32;
	let mut pixmap = tiny_skia::Pixmap::new(px_w, px_h).ok_or_else(|| "Diagram has zero size.".to_owned())?;
	pixmap.fill(tiny_skia::Color::from_rgba8(bg[0], bg[1], bg[2], 255));
	let transform = tiny_skia::Transform::from_scale(px_w as f32 / w, px_h as f32 / h);
	resvg::render(&tree, transform, &mut pixmap.as_mut());
	let bgra: Vec<u8> = pixmap.data().as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
	let img = RgbaImage::from_raw(px_w, px_h, bgra).ok_or_else(|| "Diagram pixel buffer mismatch.".to_owned())?;
	Ok((Arc::new(RenderImage::new([Frame::new(img)])), w, h))
}

#[derive(Clone)]
pub(super) struct RenderedDiagram {
	pub(super) image: Arc<RenderImage>,
	pub(super) width: f32,
	pub(super) height: f32,
}

#[derive(Clone)]
pub(super) enum DiagramState {
	Pending,
	Ready(RenderedDiagram),
	Failed(SharedString),
}

#[derive(Clone, PartialEq, Eq)]
struct CacheKey {
	source: SharedString,
	palette: DiagramPalette,
	enlarged: bool,
}

struct CacheEntry {
	key: CacheKey,
	generation: u64,
	state: DiagramState,
}

#[derive(Default)]
struct DiagramCache {
	next_gen: u64,
	entries: Vec<CacheEntry>,
}

impl Global for DiagramCache {}

/// Returns the cached diagram state for `(source, palette, enlarged)`, kicking off an async
/// background `merman` + `resvg` job on cache miss so layout never blocks the UI thread.
pub(super) fn request_diagram(source: &SharedString, palette: DiagramPalette, enlarged: bool, window: &Window, cx: &mut App) -> DiagramState {
	let key = CacheKey { source: source.clone(), palette, enlarged };
	let cache = cx.default_global::<DiagramCache>();
	if let Some(entry) = cache.entries.iter().find(|entry| entry.key == key) {
		return entry.state.clone();
	}
	cache.next_gen = cache.next_gen.wrapping_add(1);
	let generation = cache.next_gen;
	let evicted = (cache.entries.len() >= MAX_CACHED_DIAGRAMS).then(|| cache.entries.remove(0));
	cache.entries.push(CacheEntry { key: key.clone(), generation, state: DiagramState::Pending });

	if let Some(CacheEntry { state: DiagramState::Ready(old), .. }) = evicted {
		free(old.image, cx);
	}
	let max_px = if enlarged { FOCUS_MAX_PX } else { INLINE_MAX_PX };
	let bg_source = source.clone();
	let window_handle = window.window_handle();
	cx.spawn(async move |cx| {
		let built = cx
			.background_executor()
			.spawn(async move {
				render_mermaid_svg(bg_source.as_ref(), palette).and_then(|svg| rasterize_diagram(&svg, palette.page, max_px))
			})
			.await;
		let state = match built {
			Ok((image, width, height)) => DiagramState::Ready(RenderedDiagram { image, width, height }),
			Err(why) => {
				eprintln!("[reading] mermaid diagram failed to render: {why}");
				DiagramState::Failed(SharedString::from(why))
			}
		};
		cx.update(|cx| {
			let cache = cx.default_global::<DiagramCache>();
			if let Some(entry) = cache.entries.iter_mut().find(|entry| entry.key == key && entry.generation == generation) {
				entry.state = state;
			}
			let _ = window_handle.update(cx, |_, window, _| window.refresh());
		});
	})
	.detach();

	DiagramState::Pending
}

/// Evicts any cached render for `source` so Retry re-evaluates it cleanly, freeing its GPU texture.
pub(super) fn evict_diagram(source: &SharedString, cx: &mut App) {
	let mut freed = Vec::new();
	let cache = cx.default_global::<DiagramCache>();
	let mut i = 0;
	while i < cache.entries.len() {
		if &cache.entries[i].key.source == source {
			let removed = cache.entries.remove(i);
			if let DiagramState::Ready(old) = removed.state {
				freed.push(old.image);
			}
		} else {
			i += 1;
		}
	}
	for image in freed {
		free(image, cx);
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn dark_palette() -> DiagramPalette {
		DiagramPalette {
			page: [16, 16, 16],
			raised: [24, 24, 24],
			hover: [32, 32, 32],
			track: [52, 52, 52],
			text_one: [238, 238, 238],
			text_two: [168, 168, 168],
			text_three: [122, 122, 122],
			accent: [120, 175, 240],
			is_dark: true,
		}
	}

	fn light_palette() -> DiagramPalette {
		DiagramPalette {
			page: [201, 199, 189],
			raised: [212, 210, 200],
			hover: [190, 188, 178],
			track: [152, 150, 140],
			text_one: [28, 25, 23],
			text_two: [87, 83, 78],
			text_three: [120, 113, 108],
			accent: [37, 99, 235],
			is_dark: false,
		}
	}

	#[test]
	fn detects_incomplete_and_closed_fences() {
		assert!(is_fence_incomplete("```mermaid\nflowchart LR\n  A --> B"));
		assert!(!is_fence_incomplete("```mermaid\nflowchart LR\n  A --> B\n```"));
		assert!(!is_fence_incomplete("```mermaid\nflowchart LR\n  A --> B\n```\n   \n\t\n"));
		assert!(!is_fence_incomplete("~~~~mermaid\nflowchart TD\n  A --> B\n~~~~"));
		assert!(is_fence_incomplete("````mermaid\nflowchart TD\n  A --> B\n```"));
	}

	#[test]
	fn renders_flowchart_and_sequence_in_dark_and_light_and_rejects_invalid_syntax() {
		let flow = "flowchart LR\n  Prior[\"Prior P(A)\"] --> Bayes[\"Bayes' Rule\"]\n  Bayes --> Post[\"Posterior P(A|B)\"]";
		let seq = "sequenceDiagram\n  Learner->>Teacher: Ask about Bayes\n  Teacher-->>Learner: Step-by-step hint";

		for palette in [dark_palette(), light_palette()] {
			let flow_svg = render_mermaid_svg(flow, palette).expect("flowchart renders");
			assert!(flow_svg.contains("<svg") && !flow_svg.contains("<foreignObject"), "resvg-safe flowchart");
			let (_, fw, fh) = rasterize_diagram(&flow_svg, palette.page, INLINE_MAX_PX).expect("flowchart rasterizes");
			assert!(fw > 50. && fh > 20.);

			let seq_svg = render_mermaid_svg(seq, palette).expect("sequence renders");
			assert!(seq_svg.contains("<svg") && !seq_svg.contains("<foreignObject"), "resvg-safe sequence");
			let (_, sw, sh) = rasterize_diagram(&seq_svg, palette.page, INLINE_MAX_PX).expect("sequence rasterizes");
			assert!(sw > 50. && sh > 20.);
		}

		let bad = render_mermaid_svg("not_a_real_diagram\n  ??? --> !!!", dark_palette());
		assert!(bad.is_err(), "invalid diagram should return a clean error");
	}

	#[test]
	fn oversized_svg_rasterizes_without_aspect_distortion() {
		let wide_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="2400" height="400" viewBox="0 0 2400 400"><rect width="2400" height="400" fill="#222222"/></svg>"##;
		let (image, w, h) = rasterize_diagram(wide_svg, [16, 16, 16], 1200.0).expect("oversized svg rasterizes");
		assert!((w - 2400.0).abs() < 1.0 && (h - 400.0).abs() < 1.0);
		let size = image.size(0);
		assert_eq!(size.width.0, 1200);
		assert_eq!(size.height.0, 200);
	}

	#[test]
	fn figure_text_gets_the_page_face() {
		use usvg::fontdb::{Family, Query};
		let (db, default_family) = super::shared_svg_fonts();
		let ui = crate::look::quiet::tokens().fonts.ui;
		assert_eq!(default_family, ui);
		// The teacher writes `font-family="system-ui, sans-serif"`; the generic family must land on the page's face.
		let id = db.query(&Query { families: &[Family::Name("system-ui"), Family::SansSerif], ..Query::default() }).expect("a face for sans-serif");
		let face = db.face(id).expect("the face");
		assert!(face.families.iter().any(|(name, _)| name == ui), "sans-serif drew {:?}", face.families);
	}

	#[test]
	fn a_sign_the_page_face_lacks_leaves_the_rest_of_its_label_alone() {
		let fontdb = super::shared_svg_fonts().0.clone();
		let opts = usvg::Options { font_family: String::new(), fontdb, ..usvg::Options::default() };
		let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="40"><text x="4" y="24" font-size="16">step, each k ∈ S</text></svg>"#;
		let tree = usvg::Tree::from_str(svg, &opts).expect("the figure parses");
		let Some(usvg::Node::Text(text)) = tree.root().children().first() else { panic!("the label is text") };
		let face_of = |wanted: &str| {
			let glyph = text.layouted().iter().flat_map(|span| &span.positioned_glyphs).find(|glyph| glyph.text == wanted).expect("the glyph is laid out");
			tree.fontdb().face(glyph.font).map(|face| face.families[0].0.clone()).unwrap_or_default()
		};
		let ui = crate::look::quiet::tokens().fonts.ui;
		assert_eq!([face_of("k"), face_of("∈")], [ui.to_owned(), "Figure Signs".to_owned()]);
	}
}
