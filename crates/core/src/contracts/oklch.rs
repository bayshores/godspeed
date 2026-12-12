//! sRGB and Oklch both ways, for the saved color rules (which old background was dark, which of
//! the eight space colors is nearest a free one), for dimming the learner's own picture, and for
//! drawing a free color.

/// A color in Oklch: lightness 0 to 1, chroma from 0, and hue in degrees 0 to under 360.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oklch {
	pub lightness: f64,
	pub chroma: f64,
	pub hue: f64,
}

/// An sRGB channel, 0 to 255, as linear light, 0 to 1.
pub fn to_linear(channel: u8) -> f64 {
	let c = f64::from(channel) / 255.0;
	if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// Linear light, 0 to 1, as an sRGB channel, 0 to 255.
pub fn to_srgb(light: f64) -> u8 {
	let c = if light <= 0.003_130_8 { light * 12.92 } else { 1.055 * light.powf(1.0 / 2.4) - 0.055 };
	(c.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// `0xrrggbb` in Oklch.
pub fn oklch_of(rgb: u32) -> Oklch {
	let [_, r, g, b] = rgb.to_be_bytes().map(to_linear);
	let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
	let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
	let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
	let a = 1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s;
	let b = 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s;
	Oklch { lightness: 0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s, chroma: a.hypot(b), hue: b.atan2(a).to_degrees().rem_euclid(360.0) }
}

/// Linear sRGB of `color`, each channel possibly outside 0 to 1.
fn linear_of(color: Oklch) -> [f64; 3] {
	let (a, b) = (color.chroma * color.hue.to_radians().cos(), color.chroma * color.hue.to_radians().sin());
	let l = (color.lightness + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
	let m = (color.lightness - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
	let s = (color.lightness - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
	[
		4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
		-1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
		-0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s,
	]
}

/// `color`'s chroma, lowered (lightness and hue kept) until sRGB can show it.
fn shown_chroma(color: Oklch) -> f64 {
	let shows = |chroma: f64| linear_of(Oklch { chroma, ..color }).iter().all(|c| (-1e-9..=1.0 + 1e-9).contains(c));
	let chroma = color.chroma.max(0.0);
	if shows(chroma) {
		return chroma;
	}
	let (mut low, mut high) = (0.0, chroma);
	for _ in 0..30 {
		let mid = (low + high) / 2.0;
		if shows(mid) { low = mid } else { high = mid }
	}
	low
}

/// The most chroma sRGB can show at `lightness` and `hue`: where a strength strip ends.
pub fn most_chroma(lightness: f64, hue: f64) -> f64 {
	shown_chroma(Oklch { lightness, chroma: 0.4, hue })
}

/// `color` as `0xrrggbb`, its chroma lowered (lightness and hue kept) until sRGB can show it.
pub fn rgb_of(color: Oklch) -> u32 {
	let [r, g, b] = linear_of(Oklch { chroma: shown_chroma(color), ..color }).map(|c| u32::from(to_srgb(c.clamp(0.0, 1.0))));
	(r << 16) | (g << 8) | b
}

/// `#rgb` or `#rrggbb` as `0xrrggbb`; None for anything else.
pub fn parse_hex(hex: &str) -> Option<u32> {
	let digits = hex.strip_prefix('#')?;
	let value = u32::from_str_radix(digits, 16).ok().filter(|_| digits.bytes().all(|b| b.is_ascii_hexdigit()))?;
	match digits.len() {
		6 => Some(value),
		3 => Some(((value >> 8) & 0xf) * 0x11_0000 + ((value >> 4) & 0xf) * 0x1100 + (value & 0xf) * 0x11),
		_ => None,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn known_colors_convert() {
		assert!((oklch_of(0xffffff).lightness - 1.0).abs() < 1e-6);
		assert!(oklch_of(0x000000).lightness.abs() < 1e-9);
		let red = oklch_of(0xff0000);
		assert!((red.lightness - 0.628).abs() < 1e-3 && (red.hue - 29.23).abs() < 0.05, "{red:?}");
		let blue = oklch_of(0x5aa9ff);
		assert!((blue.lightness - 0.722).abs() < 1e-3 && (blue.hue - 252.3).abs() < 0.05, "{blue:?}");
	}

	#[test]
	fn a_color_comes_back_and_one_srgb_cannot_show_loses_only_chroma() {
		for rgb in [0x5aa9ff, 0xc2aa5c, 0x131313, 0xffffff, 0x000000] {
			assert_eq!(rgb_of(oklch_of(rgb)), rgb);
		}
		let wanted = Oklch { lightness: 0.72, chroma: 0.148, hue: 193.0 };
		let got = oklch_of(rgb_of(wanted));
		assert!(got.chroma < wanted.chroma && (got.lightness - wanted.lightness).abs() < 0.01 && (got.hue - wanted.hue).abs() < 1.5, "{got:?}");
	}

	#[test]
	fn linear_light_goes_and_comes_back() {
		for channel in [0, 1, 10, 11, 127, 200, 255] {
			assert_eq!(to_srgb(to_linear(channel)), channel);
		}
	}

	#[test]
	fn hex_text_parses() {
		assert_eq!(parse_hex("#1A2b3c"), Some(0x1a2b3c));
		assert_eq!(parse_hex("#abc"), Some(0xaabbcc));
		for bad in ["abc", "#abcd", "#+12345", "#ggg", ""] {
			assert_eq!(parse_hex(bad), None, "{bad}");
		}
	}
}
