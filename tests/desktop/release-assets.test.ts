import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { assetPlan, handOverZip } from "../../scripts/release-assets.mjs";

describe("assetPlan", () => {
	it("names the Mac downloads and gives only the updater archive a latest.json key", () => {
		assert.deepEqual(assetPlan("mac"), [
			{ to: "godspeed-mac-apple-silicon.dmg", updater: null },
			{ to: "godspeed-mac-apple-silicon.app.tar.gz", updater: "darwin-aarch64-app" },
		]);
		assert.equal(handOverZip("0.6.0"), "godspeed-0.6.0-arm64-mac.zip");
	});

	it("names the Intel Mac downloads under their own latest.json key", () => {
		assert.deepEqual(assetPlan("mac-intel"), [
			{ to: "godspeed-mac-intel.dmg", updater: null },
			{ to: "godspeed-mac-intel.app.tar.gz", updater: "darwin-x86_64-app" },
		]);
	});

	it("names the Windows and Linux downloads, each under its latest.json key", () => {
		assert.deepEqual(assetPlan("windows"), [
			{ to: "godspeed-windows-x64-setup.exe", updater: "windows-x86_64-nsis" },
		]);
		assert.deepEqual(assetPlan("linux"), [
			{ to: "godspeed-linux-x64.AppImage", updater: "linux-x86_64-appimage" },
			{ to: "godspeed-linux-x64.deb", updater: "linux-x86_64-deb" },
		]);
	});

	it("has nothing for another platform", () => {
		assert.deepEqual(assetPlan("beos"), []);
	});
});
