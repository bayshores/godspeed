/**
 * make-icons.mjs — make every app icon file from the Mac icon, crates/app/package/icons/icon.icon.
 *
 * icon.icon is an Icon Composer file and the icon's one drawing: edit it in Icon Composer. This
 * script renders it with Apple's ictool and writes icon.icns (macOS older than 26), icon.ico
 * (Windows), icon.png (Linux) and the menu bar countdown's mark, made from the icon's g. Run it
 * after changing icon.icon, and commit what it writes.
 *
 * Needs Xcode 26 or newer (its Icon Composer holds ictool), rsvg-convert (librsvg), magick
 * (ImageMagick) and iconutil (macOS).
 */
import { execFileSync } from "node:child_process";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

const ROOT = path.resolve(import.meta.dirname, "..");
const ICONS = path.join(ROOT, "crates", "app", "package", "icons");
const ICON = path.join(ICONS, "icon.icon");
const XCODE = execFileSync("xcode-select", ["-p"], { encoding: "utf8" }).trim();
const ICTOOL = path.join(XCODE, "..", "Applications", "Icon Composer.app", "Contents", "Executables", "ictool");
/** Apple's grid for a Mac icon before macOS 26: an 824 px body on a 1024 canvas. */
const BODY = 824 / 1024;

const work = fs.mkdtempSync(path.join(os.tmpdir(), "godspeed-icons-"));

/** The icon as macOS 26 draws it in its default look, its body filling a square of `size`. */
function render(size, file) {
	execFileSync(ICTOOL, [ICON, "--export-image", "--output-file", file, "--platform", "macOS", "--rendition", "Default", "--width", String(size), "--height", String(size), "--scale", "1"]);
	return file;
}

/** The body on Apple's grid, with the empty margin older macOS expects around it. */
function onGrid(size, file) {
	const body = render(Math.round(size * BODY), path.join(work, `body-${size}.png`));
	execFileSync("magick", ["-size", `${size}x${size}`, "xc:none", body, "-gravity", "center", "-composite", file]);
}

// icon.icns, for macOS older than 26.
const iconset = path.join(work, "icon.iconset");
fs.mkdirSync(iconset);
for (const points of [16, 32, 128, 256, 512]) {
	onGrid(points, path.join(iconset, `icon_${points}x${points}.png`));
	onGrid(points * 2, path.join(iconset, `icon_${points}x${points}@2x.png`));
}
execFileSync("iconutil", ["-c", "icns", iconset, "-o", path.join(ICONS, "icon.icns")]);

// Windows and Linux, the body filling the square.
render(512, path.join(ICONS, "icon.png"));
const sizes = [16, 24, 32, 48, 64, 128, 256].map((size) => render(size, path.join(work, `ico-${size}.png`)));
execFileSync("magick", [...sizes, path.join(ICONS, "icon.ico")]);

// The menu bar countdown's mark: the icon's g, black on clear (macOS tints it as a template image),
// 27 by 36 pixels, the letter 30 pixels tall; the app draws it at two pixels to a point.
const g = path.join(work, "g.png");
execFileSync("rsvg-convert", ["-w", "1024", "-h", "1024", path.join(ICON, "Assets", "g.svg"), "-o", g]);
execFileSync("magick", [g, "-fill", "black", "-colorize", "100", "-trim", "+repage", "-resize", "23x30", "-background", "none", "-gravity", "center", "-extent", "27x36", path.join(ICONS, "menu-bar-countdown.png")]);

fs.rmSync(work, { recursive: true });
console.log("[make-icons] wrote the icon files");
