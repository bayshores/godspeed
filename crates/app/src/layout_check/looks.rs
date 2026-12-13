//! The looks the gate judges every screen under (`looks_sweep.rs`): one list, made from what
//! Settings, Appearance offers (its kinds of background, the darkness's stops, the eight space
//! colors and the strips' reach), so none of them is written a second time here. A look on the fog
//! is a pair, the fog's own color and its spaces' color, as a learner sets each apart.
//!
//! Twelve looks reach every extreme once: each kind of background (a plain color very light, mid
//! and black, a bright busy picture and a dark one, the fog, see-through), the darkness at its
//! least, its start and its top, the eight quick colors, and the free color at its lightest and
//! darkest at full strength and at no strength. The pairs that are hardest on words and marks are
//! their own looks: the lightest backgrounds at the least darkness, and the darkest at the top one.
//! On the fog they are found by search: the fog whose page is the lightest at the least darkness
//! with the darkest and the lightest space color, and the fog whose page is the darkest at the top
//! with the darkest. Every pair between is held by `floor_misses` in `screens_appearance.rs`.

use std::sync::{Arc, OnceLock};

use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, Hsla, RenderImage};
use gs_core::contracts::oklch::{Oklch, most_chroma, rgb_of};
use gs_core::records::settings_look::{DARKNESS_LEAST, DARKNESS_MAX, DARKNESS_START, FOG_COLOR_START};
use image::{ImageFormat, Rgb, RgbImage};

use super::settle;
use crate::frame::Frame;
use crate::look::derive_theme::luminance;
use crate::look::ground::{Backdrop, Ground};
use crate::look::tint::{free_color, held_lightness};
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::settings_page::{AppearanceSettingsRecord, Background, BackgroundKind};

/// A picture the test makes, softened by the services as a learner's own would be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Shot {
	/// Large white and saturated blocks: after softening, the lightest a picture may be.
	Bright,
	Dark,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Behind {
	/// The fog, washed in `0xrrggbb` as its strips save it.
	Fog(u32),
	SeeThrough,
	Picture(Shot),
	/// `0xrrggbb` as the learner picks it; the window holds it dark.
	Plain(u32),
}

impl Behind {
	fn kind(self) -> BackgroundKind {
		match self {
			Behind::Fog(_) => BackgroundKind::Fog,
			Behind::SeeThrough => BackgroundKind::SeeThrough,
			Behind::Picture(_) => BackgroundKind::Picture,
			Behind::Plain(_) => BackgroundKind::Color,
		}
	}
}

/// The open space's color: one of the eight by its place, or a free pick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hue {
	Quick(usize),
	Free(Oklch),
}

pub(super) struct Look {
	pub(super) name: &'static str,
	pub(super) behind: Behind,
	pub(super) darkness: f32,
	pub(super) hue: Hue,
}

/// Every look the sweep judges.
pub(super) fn all() -> Vec<Look> {
	let [least, start, top] = [DARKNESS_LEAST, DARKNESS_START, DARKNESS_MAX].map(|share| share as f32);
	let gray = Hue::Free(Oklch { lightness: held_lightness(), chroma: 0., hue: 0. });
	let [lightest, darkest] = [true, false].map(|lightest| Hue::Free(strongest(lightest)));
	let lightest_fog = Behind::Fog(fog_page_end(true, least));
	let look = |name, behind, darkness, hue| Look { name, behind, darkness, hue };
	vec![
		look("fog-start-blue", Behind::Fog(FOG_COLOR_START), start, Hue::Quick(0)),
		look("fog-lightest-least-darkest", lightest_fog, least, darkest),
		look("fog-lightest-least-lightest", lightest_fog, least, lightest),
		look("fog-darkest-top-darkest", Behind::Fog(fog_page_end(false, top)), top, darkest),
		look("see-through-least-gray", Behind::SeeThrough, least, gray),
		look("see-through-start-pink", Behind::SeeThrough, start, Hue::Quick(1)),
		look("picture-bright-least-green", Behind::Picture(Shot::Bright), least, Hue::Quick(2)),
		look("picture-bright-top-coral", Behind::Picture(Shot::Bright), top, Hue::Quick(3)),
		look("picture-dark-top-gold", Behind::Picture(Shot::Dark), top, Hue::Quick(4)),
		look("plain-lightest-least-teal", Behind::Plain(0xffffff), least, Hue::Quick(5)),
		look("plain-mid-start-olive", Behind::Plain(0x808080), start, Hue::Quick(6)),
		look("plain-black-top-orange", Behind::Plain(0x000000), top, Hue::Quick(7)),
	]
}

/// The free color at full strength whose drawn color is the lightest (or the darkest) of every
/// whole degree of hue.
pub(super) fn strongest(lightest: bool) -> Oklch {
	let full = |hue: f64| Oklch { lightness: held_lightness(), chroma: most_chroma(held_lightness(), hue), hue };
	let picks = (0..360).map(|hue| full(f64::from(hue)));
	end_by(picks, lightest, |pick| lit(free_color(*pick))).unwrap_or_else(|| full(0.))
}

/// The fog the strips can give whose page is the lightest (or the darkest) at `darkness`, as its
/// strips save it.
pub(super) fn fog_page_end(lightest: bool, darkness: f32) -> u32 {
	let page = |fog: &&(u32, Hsla)| lit(Ground::of(&Backdrop::Fog(fog.1), darkness).page());
	end_by(fogs().iter(), lightest, page).map_or(FOG_COLOR_START, |fog| fog.0)
}

/// Every fog the strips can give, every whole degree of hue at every 5% of strength: as saved, and
/// as the window draws it.
fn fogs() -> &'static [(u32, Hsla)] {
	static FOGS: OnceLock<Vec<(u32, Hsla)>> = OnceLock::new();
	FOGS.get_or_init(|| {
		let picks = (0..360).flat_map(|hue| {
			let hue = f64::from(hue);
			let most = most_chroma(held_lightness(), hue);
			(0..=20).map(move |step| Oklch { lightness: held_lightness(), chroma: most * f64::from(step) / 20., hue })
		});
		picks
			.map(|pick| {
				let rgb = rgb_of(pick);
				let Backdrop::Fog(drawn) = Backdrop::fog(rgb) else { unreachable!("the fog is drawn as the fog") };
				(rgb, drawn)
			})
			.collect()
	})
}

/// How light `color` is.
fn lit(color: Hsla) -> f64 {
	let rgb = color.to_rgb();
	luminance([f64::from(rgb.r), f64::from(rgb.g), f64::from(rgb.b)])
}

/// The item of `items` that `light` finds the lightest (or the darkest).
fn end_by<T>(items: impl Iterator<Item = T>, lightest: bool, light: impl Fn(&T) -> f64) -> Option<T> {
	if lightest { items.max_by(|a, b| light(a).total_cmp(&light(b))) } else { items.min_by(|a, b| light(a).total_cmp(&light(b))) }
}

impl Look {
	/// The color this look's spaces are drawn in.
	pub(super) fn space_color(&self) -> Hsla {
		match self.hue {
			Hue::Quick(index) => crate::look::tint::space_color(Some(index)),
			Hue::Free(pick) => free_color(pick),
		}
	}

	/// `snapshot` with every space in this look's color.
	pub(super) fn recolor(&self, mut snapshot: Snapshot) -> Snapshot {
		if let Read::Ready(spaces) = &mut snapshot.spaces {
			for space in spaces {
				match self.hue {
					Hue::Quick(index) => (space.color_index, space.tint) = (index, None),
					Hue::Free(pick) => space.tint = Some(pick),
				}
			}
		}
		snapshot
	}

	/// Draws this look's background and darkness in the window, with the reading font `font`
	/// (None for the app's own), as Settings would.
	pub(super) fn apply(&self, cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, font: Option<&str>) {
		let picture = match self.behind {
			Behind::Picture(shot) => Some(softened(shot)),
			_ => None,
		};
		let background = match self.behind {
			Behind::Fog(color) => Background::Fog(color),
			// The picture is shown over the fog as soon as it is read.
			Behind::Picture(_) => Background::Fog(FOG_COLOR_START),
			Behind::SeeThrough => Background::SeeThrough,
			Behind::Plain(color) => Background::Color(color),
		};
		let appearance = AppearanceSettingsRecord { font_family: font.map(str::to_owned), darkness: self.darkness, ..AppearanceSettingsRecord::default() }.showing(background);
		cx.update_window(window, |_, _, cx| {
			frame.update(cx, |frame, cx| {
				frame.apply_appearance(appearance, cx);
				// The picture keeps the darkness just set.
				if let Some((name, picture)) = picture {
					frame.show_read_picture(name, Some(picture), None, cx);
				}
			});
		})
		.unwrap();
		settle(cx, window);
	}
}

/// The kinds of background no look draws: Settings offers each, so each must be judged.
pub(super) fn kinds_not_judged() -> Vec<BackgroundKind> {
	let judged: Vec<BackgroundKind> = all().iter().map(|look| look.behind.kind()).collect();
	BackgroundKind::ALL.into_iter().filter(|kind| !judged.contains(kind)).collect()
}

/// The test's picture for `shot`, softened once by the services' own steps, as the window decodes
/// it, with the name the services saved it under.
fn softened(shot: Shot) -> (&'static str, Arc<RenderImage>) {
	static SOFT: [OnceLock<(String, Vec<u8>)>; 2] = [OnceLock::new(), OnceLock::new()];
	let (name, jpeg) = SOFT[shot as usize].get_or_init(|| soften(shot));
	let picture = crate::kit::backdrop::decode(jpeg).unwrap_or_else(|err| panic!("the softened {shot:?} picture did not decode: {err}"));
	(name, picture)
}

fn soften(shot: Shot) -> (String, Vec<u8>) {
	use crate::records::feed::tests::{RUNTIME, scratch_app};
	use gs_services::app::background_picture::{background_picture_path, choose_background_picture};

	let (_scratch, app) = scratch_app();
	let source = app.paths.tmp.join("source.png");
	made(shot).save_with_format(&source, ImageFormat::Png).unwrap();
	let settings = RUNTIME.block_on(choose_background_picture(&app, source)).unwrap_or_else(|stop| panic!("the services refused the {shot:?} picture: {stop:?}"));
	let name = settings["look"]["backdrop"]["picture"].as_str().unwrap_or_else(|| panic!("the settings name no picture: {}", gs_json::stringify(&settings))).to_owned();
	let path = background_picture_path(&app, &name).unwrap_or_else(|why| panic!("the softened {shot:?} picture is missing: {why}"));
	(name, std::fs::read(path).unwrap())
}

/// The picture before softening: big blocks, so some of their difference survives the blur.
fn made(shot: Shot) -> RgbImage {
	RgbImage::from_fn(960, 600, |x, y| {
		let block = (x / 160 + y / 150) % 3;
		match (shot, block) {
			(Shot::Bright, 0) => Rgb([255, 255, 255]),
			(Shot::Bright, 1) => Rgb([255, 230, 40]),
			(Shot::Bright, _) => Rgb([90, 255, 250]),
			(Shot::Dark, 0) => Rgb([8, 10, 14]),
			(Shot::Dark, 1) => Rgb([40, 18, 30]),
			(Shot::Dark, _) => Rgb([16, 34, 24]),
		}
	})
}
