//! The app's assets: GPUI Kit's own, and the few Lucide icons the look uses beyond them.

use std::borrow::Cow;

use gpui_kit::assets::{Assets, icon_assets};
use gpui_kit::{AssetSource, Result, SharedString};

icon_assets!(
	Extra,
	[
		Archive,
		Atom,
		AudioLines,
		BookOpen,
		Brain,
		Bug,
		CalendarClock,
		ChartLine,
		CircleDashed,
		CircleQuestionMark,
		Code,
		CornerDownLeft,
		Cpu,
		Dna,
		Download,
		FlaskConical,
		FolderInput,
		FolderPlus,
		Gem,
		GitBranch,
		Globe,
		GraduationCap,
		House,
		Keyboard,
		Landmark,
		Languages,
		ListTree,
		MessageCircle,
		Music,
		Palette,
		Pencil,
		Route,
		Scale,
		Sigma,
		Target,
		Trash,
		TrendingUp,
	]
);

pub(crate) struct AppAssets;

impl AssetSource for AppAssets {
	fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
		match Extra.load(path)? {
			Some(bytes) => Ok(Some(bytes)),
			None => Assets.load(path),
		}
	}

	fn list(&self, path: &str) -> Result<Vec<SharedString>> {
		let mut paths = Assets.list(path)?;
		paths.extend(Extra.list(path)?);
		Ok(paths)
	}
}
