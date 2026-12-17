//! The `look` settings section: the window's background and its darkness.
//!
//! One check per key serves both the read side (a bad value drops) and the strict body parser (a
//! bad value is the 400's message). A background kind from a newer app is kept as stored and drawn
//! as the fog, so a later save does not erase it.

use std::sync::LazyLock;

use gs_base::re::Re;
use gs_json::{Json, Obj, json};

use crate::contracts::oklch::{oklch_of, parse_hex};

/// The kinds of background, as `look.backdrop.kind` names them.
const BACKDROP_KINDS: [&str; 4] = ["fog", "desktop", "picture", "color"];
/// The darkest the darkness goes (black at this alpha): all the way to black.
pub const DARKNESS_MAX: f64 = 1.0;
/// The least darkness: the lowest whole percent at which full words keep their contrast floor on
/// the fog in every color, the desktop and a picture for every space color the strips can give,
/// measured by the app's layout gate
/// (`words_hold_their_floors_from_the_least_darkness_up`). Quiet words are lifted where they
/// would miss it.
pub const DARKNESS_LEAST: f64 = 0.08;
/// The darkness when the learner never set it.
pub const DARKNESS_START: f64 = 0.3;

/// The old background presets Night, Black, Midnight and Forest: they read as the fog now.
const RETIRED_DARK_PRESETS: [u32; 4] = [0x1b1b19, 0x000000, 0x0d1320, 0x0e1712];
/// The lightest a plain background is drawn (Oklch lightness), so the words on it stay readable. An
/// old plain background lighter than this was a light pick, and it reads as the fog now.
pub const BACKGROUND_MAX_LIGHTNESS: f64 = 0.30;
/// The fog picture's lightest gray (0 to 255). The learner's picture is dimmed until its lightest
/// part is no lighter, so words are judged against this gray on the fog, the desktop and a picture.
/// The services aim a few grays under it, so the saved JPEG's rounding lands at or under it.
pub const FOG_LIGHTEST_GRAY: u8 = 141;
/// The fog's color when the learner never picked one (`look.backdrop.fog`): the first space color.
pub const FOG_COLOR_START: u32 = crate::contracts::space::SPACE_VIVID[0];

/// Every key's value when the learner never set it.
pub(crate) fn look_defaults() -> Json {
	json!({ "backdrop": { "kind": "fog" }, "darkLayer": DARKNESS_START })
}

/// The name of the learner's softened picture under `backgrounds/`: `bg-<8 hex>.jpg`.
pub fn is_background_picture_name(name: &str) -> bool {
	static SHAPE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^bg-[0-9a-f]{8}\.jpg$", ""));
	SHAPE.test(name)
}

/// The learner's own picture `look.backdrop` keeps, whichever background is picked: it stays while
/// the fog, the desktop or a plain color is shown, so going back to it is one press.
pub fn backdrop_picture(look: &Json) -> Option<&str> {
	look["backdrop"]["picture"].as_str()
}

/// `value` checked as the `look` key `key`: Ok with what is kept, Err with the message for a bad
/// value. None for a key `look` does not have.
pub fn check_look_field(key: &str, value: &Json) -> Option<Result<Json, String>> {
	Some(match key {
		"backdrop" => check_backdrop(value),
		"darkLayer" => number_in(value, DARKNESS_LEAST, DARKNESS_MAX).ok_or_else(|| format!("darkLayer must be a number from {DARKNESS_LEAST} to {DARKNESS_MAX}")),
		_ => return None,
	})
}

/// The keys `look` has, in the order a record keeps them.
pub const LOOK_KEYS: [&str; 2] = ["backdrop", "darkLayer"];

/// The read side's cleaner: known keys with good values, every other one dropped. A darkness an
/// older app stored under the least is lifted to it.
pub(super) fn sanitize_look(raw: &Json) -> Json {
	let mut out = Obj::new();
	for key in LOOK_KEYS {
		if key == "darkLayer" && raw[key].as_f64().is_some_and(|n| (0.0..DARKNESS_LEAST).contains(&n)) {
			out.insert(key, DARKNESS_LEAST);
		} else if let Some(Some(Ok(value))) = raw.get(key).map(|v| check_look_field(key, v)) {
			out.insert(key, value);
		}
	}
	Json::Obj(out)
}

/// A number from `least` to `max`.
fn number_in(value: &Json, least: f64, max: f64) -> Option<Json> {
	value.as_f64().filter(|n| n.is_finite() && (least..=max).contains(n)).map(|_| value.clone())
}

/// `value` when it is a `#rrggbb` color.
fn hex(value: &Json) -> Option<&str> {
	value.as_str().filter(|c| c.len() == 7 && parse_hex(c).is_some())
}

/// A background of a known kind rebuilt from its kind, the learner's picture, their plain color and
/// the fog's color;
/// one of an unknown kind kept whole. All three are kept whichever kind is picked,
/// so a learner who tries another background finds theirs again. The kind picked must have its
/// own; a bad one the kind does not use is dropped.
fn check_backdrop(raw: &Json) -> Result<Json, String> {
	if raw.as_obj().is_none() {
		return Err("backdrop must be an object".to_owned());
	}
	let Some(kind) = raw["kind"].as_str() else { return Err("backdrop.kind must be a string".to_owned()) };
	if !BACKDROP_KINDS.contains(&kind) {
		return Ok(raw.clone());
	}
	let picture = raw["picture"].as_str().filter(|p| is_background_picture_name(p));
	let color = hex(&raw["color"]);
	if kind == "picture" && picture.is_none() {
		return Err("backdrop.picture must be a picture's file name like bg-0a1b2c3d.jpg".to_owned());
	}
	if kind == "color" && color.is_none() {
		return Err("backdrop.color must be a #rrggbb color".to_owned());
	}
	let mut out = Obj::new();
	out.insert("kind", kind);
	if let Some(picture) = picture {
		out.insert("picture", picture);
	}
	if let Some(color) = color {
		out.insert("color", color);
	}
	if let Some(fog) = hex(&raw["fog"]) {
		out.insert("fog", fog);
	}
	Ok(Json::Obj(out))
}

/// The look with every key concrete. A background of a kind this build does not know is drawn as
/// the fog.
pub(super) fn resolve_look(look: &Json) -> Json {
	let mut out = Obj::new();
	let defaults = look_defaults();
	for key in LOOK_KEYS {
		out.insert(key, if look[key].is_null() { defaults[key].clone() } else { look[key].clone() });
	}
	if !look["backdrop"]["kind"].as_str().is_some_and(|k| BACKDROP_KINDS.contains(&k)) {
		out.insert("backdrop", defaults["backdrop"].clone());
	}
	Json::Obj(out)
}

/// The background version 4 reads from a version 3 `appearance.background`: a dark color the
/// learner typed stays as a plain background; no pick, a retired preset and a light color are the
/// fog (None).
pub fn backdrop_from_old_background(old: &Json) -> Option<Json> {
	let rgb = parse_hex(old.as_str()?)?;
	if RETIRED_DARK_PRESETS.contains(&rgb) || oklch_of(rgb).lightness > BACKGROUND_MAX_LIGHTNESS {
		return None;
	}
	Some(json!({ "kind": "color", "color": format!("#{rgb:06x}") }))
}

#[cfg(test)]
mod tests {
	use gs_json::{parse, stringify};

	use super::*;

	fn clean(raw: &str) -> String {
		stringify(&sanitize_look(&parse(raw).unwrap()))
	}

	#[test]
	fn each_key_keeps_a_good_value_and_drops_a_bad_one() {
		assert_eq!(
			clean(r#"{"grain":true,"keepReadable":false,"darkLayer":0.45,"x":1,"accent":"line"}"#),
			r#"{"darkLayer":0.45}"#
		);
		assert_eq!(clean(r#"{"darkLayer":1.01}"#), "{}");
		assert_eq!(clean(r#"{"darkLayer":-0.1}"#), "{}");
		assert_eq!(clean(r#"{"darkLayer":"0.3"}"#), "{}");
	}

	#[test]
	fn a_backdrop_keeps_the_picture_and_the_color_whichever_kind_is_picked() {
		let both = r##""picture":"bg-0a1b2c3d.jpg","color":"#10141a""##;
		for kind in ["fog", "desktop", "picture", "color"] {
			assert_eq!(clean(&format!(r#"{{"backdrop":{{"kind":"{kind}",{both},"drift":true}}}}"#)), format!(r#"{{"backdrop":{{"kind":"{kind}",{both}}}}}"#), "{kind}");
		}
		assert_eq!(clean(r#"{"backdrop":{"kind":"fog"}}"#), r#"{"backdrop":{"kind":"fog"}}"#);
		// A bad one the kind does not use is dropped, and the background stays.
		assert_eq!(clean(r##"{"backdrop":{"kind":"color","color":"#10141a","picture":"../x.jpg"}}"##), r##"{"backdrop":{"kind":"color","color":"#10141a"}}"##);
		assert_eq!(clean(r#"{"backdrop":{"kind":"desktop","color":"red"}}"#), r#"{"backdrop":{"kind":"desktop"}}"#);
		// The fog's color is kept the same way.
		assert_eq!(clean(r##"{"backdrop":{"kind":"color","color":"#10141a","fog":"#3fb37f"}}"##), r##"{"backdrop":{"kind":"color","color":"#10141a","fog":"#3fb37f"}}"##);
		assert_eq!(clean(r#"{"backdrop":{"kind":"fog","fog":"green"}}"#), r#"{"backdrop":{"kind":"fog"}}"#);
	}

	#[test]
	fn the_kept_picture_is_named_whichever_kind_is_picked() {
		let look = parse(r#"{"backdrop":{"kind":"fog","picture":"bg-0a1b2c3d.jpg"}}"#).unwrap();
		assert_eq!(backdrop_picture(&look), Some("bg-0a1b2c3d.jpg"));
		assert_eq!(backdrop_picture(&parse(r#"{"backdrop":{"kind":"fog"}}"#).unwrap()), None);
	}

	#[test]
	fn a_bad_backdrop_drops_whole() {
		for bad in [
			r#""fog""#,
			r#"{"kind":3}"#,
			r##"{"color":"#000000"}"##,
			r##"{"kind":"color","color":"#abc"}"##,
			r#"{"kind":"color","color":"red"}"#,
			r#"{"kind":"color","picture":"bg-0a1b2c3d.jpg"}"#,
			r#"{"kind":"picture","picture":"../x.jpg"}"#,
			r#"{"kind":"picture","picture":"bg-0A1B2C3D.jpg"}"#,
			r##"{"kind":"picture","color":"#10141a"}"##,
		] {
			assert_eq!(clean(&format!(r#"{{"backdrop":{bad}}}"#)), "{}", "{bad}");
		}
	}

	#[test]
	fn a_newer_kind_is_kept_and_drawn_as_the_fog() {
		assert_eq!(clean(r#"{"backdrop":{"kind":"aurora","speed":2}}"#), r#"{"backdrop":{"kind":"aurora","speed":2}}"#);
		assert_eq!(clean(r#"{"backdrop":{"kind":"field","field":"waves","drift":true}}"#), r#"{"backdrop":{"kind":"field","field":"waves","drift":true}}"#);
		for stored in [r#"{"kind":"aurora"}"#, r#"{"kind":"field","field":"waves"}"#] {
			let look = parse(&format!(r#"{{"backdrop":{stored},"darkLayer":0.15}}"#)).unwrap();
			assert_eq!(stringify(&resolve_look(&look)), r#"{"backdrop":{"kind":"fog"},"darkLayer":0.15}"#);
		}
		let color = parse(r##"{"backdrop":{"kind":"color","color":"#10141a"}}"##).unwrap();
		assert_eq!(stringify(&resolve_look(&color)["backdrop"]), r##"{"kind":"color","color":"#10141a"}"##);
	}

	#[test]
	fn the_darkness_is_never_under_its_least() {
		let check = |raw: &str| check_look_field("darkLayer", &parse(raw).unwrap());
		assert_eq!(check("0.07"), Some(Err(format!("darkLayer must be a number from {DARKNESS_LEAST} to {DARKNESS_MAX}"))));
		assert_eq!(check("0.08"), Some(Ok(json!(0.08))));
		assert_eq!(clean(r#"{"darkLayer":0.01}"#), format!(r#"{{"darkLayer":{DARKNESS_LEAST}}}"#), "a stored lower value is lifted on read");
		assert_eq!(clean(r#"{"darkLayer":0}"#), format!(r#"{{"darkLayer":{DARKNESS_LEAST}}}"#));
	}

	#[test]
	fn the_strict_check_names_the_bad_value() {
		let check = |key: &str, raw: &str| check_look_field(key, &parse(raw).unwrap());
		assert_eq!(check("darkLayer", "1.1"), Some(Err("darkLayer must be a number from 0.08 to 1".to_owned())));
		assert_eq!(check("backdrop", "null"), Some(Err("backdrop must be an object".to_owned())));
		assert_eq!(check("motion", r#""zen""#), None);
		assert_eq!(check("grain", "true"), None);
	}

	#[test]
	fn an_old_background_becomes_a_plain_color_only_when_the_learner_typed_a_dark_one() {
		let from = |old: Json| backdrop_from_old_background(&old).map(|b| stringify(&b));
		assert_eq!(from(json!("#12203A")), Some(r##"{"kind":"color","color":"#12203a"}"##.to_owned()));
		assert_eq!(from(json!("#123")), Some(r##"{"kind":"color","color":"#112233"}"##.to_owned()));
		// No pick, the four dark presets, Paper, white and a light color.
		for fog in [Json::Null, json!("#1b1b19"), json!("#000"), json!("#0D1320"), json!("#0e1712"), json!("#c9c7bd"), json!("#ffffff"), json!("#5aa9ff"), json!("teal"), json!(5)] {
			assert_eq!(from(fog.clone()), None, "{fog:?}");
		}
	}
}
