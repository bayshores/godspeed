/**
 * release-assets.mjs — the names people download, one place for all of them.
 *
 * The packaging scripts (gpui-package-*.mjs) write each download under its fixed name, which the
 * README and the website link to, and scripts/release-feeds.mjs puts the updater's files into
 * latest.json under their platform keys.
 */

/**
 * The download names for one platform. A file with an `updater` key is the one latest.json names
 * under that platform key, so it gets a `.sig` beside it; the DMG is never signed that way.
 * @param {string} platform @returns {{ to: string, updater: string | null }[]}
 */
export function assetPlan(platform) {
	const plans = {
		mac: [
			["godspeed-mac-apple-silicon.dmg", null],
			["godspeed-mac-apple-silicon.app.tar.gz", "darwin-aarch64-app"],
		],
		"mac-intel": [
			["godspeed-mac-intel.dmg", null],
			["godspeed-mac-intel.app.tar.gz", "darwin-x86_64-app"],
		],
		windows: [["godspeed-windows-x64-setup.exe", "windows-x86_64-nsis"]],
		linux: [
			["godspeed-linux-x64.AppImage", "linux-x86_64-appimage"],
			["godspeed-linux-x64.deb", "linux-x86_64-deb"],
		],
	};
	return (plans[platform] ?? []).map(([to, updater]) => ({ to, updater }));
}

/** The zip of the stapled Apple silicon app that Electron installs update from. @param {string} version */
export const handOverZip = (version) => `godspeed-${version}-arm64-mac.zip`;
