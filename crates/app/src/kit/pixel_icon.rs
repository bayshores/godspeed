//! Unified smooth vector glyphs rendered through GPUI Kit's bundled Lucide SVG icons so every
//! control, bar, sheet, and space marker shares one crisp stroke weight and optical scale.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::*;
use gpui_kit::{App, Hsla, Pixels, Window, px};

/// Semantic icon glyphs used across the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PixelGlyph {
	Chevron,
	More,
	Plus,
	Minus,
	Check,
	Close,
	Pages,
	Search,
	Key,
	Folder,
	FolderOpen,
	FolderPlus,
	File,
	Copy,
	Tree,
	Branch,
	Crystal,
	Pencil,
	PencilSmall,
	/// The window keys of the top bar on Windows and Linux.
	Maximize,
	Restore,
	/// A space's icon, by its name in `SPACE_ICONS`.
	SpaceIcon(&'static str),
}

/// Quarter-turn clockwise rotation for directional glyphs such as `Chevron` and `More`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rotation {
	Deg0,
	Deg90,
	Deg180,
	Deg270,
}

impl Rotation {
	fn from_degrees(deg: i32) -> Rotation {
		match deg.rem_euclid(360) {
			45..135 => Rotation::Deg90,
			135..225 => Rotation::Deg180,
			225..315 => Rotation::Deg270,
			_ => Rotation::Deg0,
		}
	}
}

fn space_icon_name(name: &str) -> IconName {
	match name {
		"cpu" => IconName::Cpu,
		"code" => IconName::Code,
		"sigma" => IconName::Sigma,
		"chart-line" => IconName::ChartLine,
		"atom" => IconName::Atom,
		"flask-conical" => IconName::FlaskConical,
		"dna" => IconName::Dna,
		"brain" => IconName::Brain,
		"landmark" => IconName::Landmark,
		"scale" => IconName::Scale,
		"trending-up" => IconName::TrendingUp,
		"globe" => IconName::Globe,
		"languages" => IconName::Languages,
		"palette" => IconName::Palette,
		"music" => IconName::Music,
		_ => IconName::BookOpen,
	}
}

impl PixelGlyph {
	fn icon_name(self, rotation: Rotation) -> IconName {
		match self {
			PixelGlyph::Chevron => match rotation {
				Rotation::Deg0 => IconName::ChevronRight,
				Rotation::Deg90 => IconName::ChevronDown,
				Rotation::Deg180 => IconName::ChevronLeft,
				Rotation::Deg270 => IconName::ChevronUp,
			},
			PixelGlyph::More => match rotation {
				Rotation::Deg90 | Rotation::Deg270 => IconName::EllipsisVertical,
				Rotation::Deg0 | Rotation::Deg180 => IconName::Ellipsis,
			},
			PixelGlyph::Plus => IconName::Plus,
			PixelGlyph::Minus => IconName::Minus,
			PixelGlyph::Check => IconName::Check,
			PixelGlyph::Close => IconName::Close,
			PixelGlyph::Pages => IconName::FileText,
			PixelGlyph::Search => IconName::Search,
			PixelGlyph::Key => IconName::KeyRound,
			PixelGlyph::Folder => IconName::Folder,
			PixelGlyph::FolderOpen => IconName::FolderOpen,
			PixelGlyph::FolderPlus => IconName::FolderPlus,
			PixelGlyph::File => IconName::File,
			PixelGlyph::Copy => IconName::Copy,
			PixelGlyph::Tree => IconName::ListTree,
			PixelGlyph::Branch => IconName::GitBranch,
			PixelGlyph::Crystal => IconName::Gem,
			PixelGlyph::Pencil | PixelGlyph::PencilSmall => IconName::Pencil,
			PixelGlyph::Maximize => IconName::Square,
			PixelGlyph::Restore => IconName::Copy,
			PixelGlyph::SpaceIcon(name) => space_icon_name(name),
		}
	}

	fn default_size(self) -> f32 {
		match self {
			PixelGlyph::More => 15.,
			PixelGlyph::Crystal => 15.,
			PixelGlyph::Pencil => 16.,
			PixelGlyph::PencilSmall => 13.,
			_ => 14.,
		}
	}
}

/// A crisp smooth vector icon rendered via GPUI Kit's bundled Lucide SVG icons.
#[derive(IntoElement)]
pub(crate) struct PixelIcon {
	glyph: PixelGlyph,
	size: Option<f32>,
	color: Hsla,
	rotation: Rotation,
}

impl PixelIcon {
	pub(crate) fn new(glyph: PixelGlyph) -> PixelIcon {
		PixelIcon { glyph, size: None, color: gpui_kit::white(), rotation: Rotation::Deg0 }
	}

	/// Sets the requested icon size in points.
	pub(crate) fn size(mut self, size: Pixels) -> PixelIcon {
		self.size = Some(f32::from(size));
		self
	}

	/// Sets the stroke color of the vector icon.
	pub(crate) fn color(mut self, color: Hsla) -> PixelIcon {
		self.color = color;
		self
	}

	/// Rotates directional glyphs clockwise by `degrees` (`0`, `90`, `180`, `270`).
	pub(crate) fn rotate(mut self, degrees: i32) -> PixelIcon {
		self.rotation = Rotation::from_degrees(degrees);
		self
	}

	fn resolved_size(&self) -> Pixels {
		let pts = match self.size {
			Some(requested) => requested.max(12.),
			None => self.glyph.default_size(),
		};
		px(pts)
	}
}

impl From<PixelGlyph> for PixelIcon {
	fn from(glyph: PixelGlyph) -> PixelIcon {
		PixelIcon::new(glyph)
	}
}

impl RenderOnce for PixelIcon {
	fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
		let icon = self.glyph.icon_name(self.rotation);
		let size = self.resolved_size();
		Icon::new(icon).size(size).flex_none().text_color(self.color)
	}
}

#[cfg(test)]
mod tests {
	use gpui_kit::AssetSource as _;

	use super::*;
	use crate::kit::icons::AppAssets;

	const ALL: [PixelGlyph; 21] = [
		PixelGlyph::Chevron,
		PixelGlyph::More,
		PixelGlyph::Plus,
		PixelGlyph::Minus,
		PixelGlyph::Check,
		PixelGlyph::Close,
		PixelGlyph::Pages,
		PixelGlyph::Search,
		PixelGlyph::Key,
		PixelGlyph::Folder,
		PixelGlyph::FolderOpen,
		PixelGlyph::FolderPlus,
		PixelGlyph::File,
		PixelGlyph::Copy,
		PixelGlyph::Tree,
		PixelGlyph::Branch,
		PixelGlyph::Crystal,
		PixelGlyph::Pencil,
		PixelGlyph::PencilSmall,
		PixelGlyph::Maximize,
		PixelGlyph::Restore,
	];

	#[test]
	fn every_glyph_and_rotation_resolves_to_a_bundled_svg_asset() {
		for glyph in ALL {
			for rot in [Rotation::Deg0, Rotation::Deg90, Rotation::Deg180, Rotation::Deg270] {
				let icon = glyph.icon_name(rot);
				let path = icon.path();
				let bytes = AppAssets.load(path.as_ref()).expect("asset load should not error");
				assert!(bytes.is_some(), "{glyph:?} ({rot:?}) -> {icon:?} ({path}) is missing from AppAssets");
			}
		}
	}

	#[test]
	fn every_space_icon_maps_to_a_distinct_bundled_svg_asset() {
		let book = space_icon_name("book-open");
		for (name, _) in gs_core::contracts::space::SPACE_ICONS {
			let icon = PixelGlyph::SpaceIcon(name).icon_name(Rotation::Deg0);
			assert!(name == "book-open" || icon != book, "{name} fell back to BookOpen");
			let path = icon.path();
			let bytes = AppAssets.load(path.as_ref()).expect("asset load should not error");
			assert!(bytes.is_some(), "space icon {name} -> {icon:?} ({path}) is missing from AppAssets");
		}
	}

	#[test]
	fn chevron_quarter_turns_map_to_matching_directional_icons() {
		assert_eq!(PixelGlyph::Chevron.icon_name(Rotation::Deg0), IconName::ChevronRight);
		assert_eq!(PixelGlyph::Chevron.icon_name(Rotation::Deg90), IconName::ChevronDown);
		assert_eq!(PixelGlyph::Chevron.icon_name(Rotation::Deg180), IconName::ChevronLeft);
		assert_eq!(PixelGlyph::Chevron.icon_name(Rotation::Deg270), IconName::ChevronUp);
		assert_eq!(PixelGlyph::More.icon_name(Rotation::Deg0), IconName::Ellipsis);
		assert_eq!(PixelGlyph::More.icon_name(Rotation::Deg90), IconName::EllipsisVertical);
	}
}
