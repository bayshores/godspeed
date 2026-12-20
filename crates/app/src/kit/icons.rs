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
		Captions,
		CalendarClock,
		ChartLine,
		ChevronsDownUp,
		ChevronsUpDown,
		CircleDashed,
		CircleQuestionMark,
		Code,
		CornerDownLeft,
		Cpu,
		Dna,
		FileCode,
		FilePlay,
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
		Presentation,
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

#[cfg(test)]
mod tests {
	use std::path::Path;

	use gpui_kit::AssetSource as _;
	use gpui_kit::assets::IconName;

	use super::AppAssets;

	/// Every icon name written after `IconName::` in the app's code.
	fn named_in(folder: &Path, names: &mut Vec<String>) {
		for entry in std::fs::read_dir(folder).unwrap_or_else(|err| panic!("{}: {err}", folder.display())).flatten() {
			let path = entry.path();
			if path.is_dir() {
				named_in(&path, names);
			} else if path.extension().is_some_and(|ext| ext == "rs") {
				let code = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
				for (at, _) in code.match_indices("IconName::") {
					let name: String = code[at + "IconName::".len()..].chars().take_while(char::is_ascii_alphanumeric).collect();
					if name.starts_with(|c: char| c.is_ascii_uppercase()) && name != "ALL" {
						names.push(name);
					}
				}
			}
		}
	}

	/// An icon outside the kit's own set draws nothing unless it is listed in `icon_assets!`, and
	/// the test windows load no icon files, so no other check sees it missing.
	#[test]
	fn every_icon_the_app_names_is_bundled() {
		let mut names = Vec::new();
		named_in(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut names);
		names.sort();
		names.dedup();
		let missing: Vec<&String> = names
			.iter()
			.filter(|name| !IconName::ALL.iter().find(|icon| format!("{icon:?}") == **name).is_some_and(|icon| AppAssets.load(&icon.path()).is_ok_and(|bytes| bytes.is_some())))
			.collect();
		assert!(names.len() > 20, "found only {} icon names in the app's code", names.len());
		assert!(missing.is_empty(), "icons the app names but does not bundle (add them to `icon_assets!`): {missing:?}");
	}
}
