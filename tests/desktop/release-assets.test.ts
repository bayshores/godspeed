import assert from "node:assert/strict";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { describe, it } from "node:test";
import { compiledIconIsOld } from "../../scripts/gpui-package-mac.mjs";
import { assetPlan, handOverZip } from "../../scripts/release-assets.mjs";

describe("assetPlan", () => {
	it("names the Mac downloads and gives only the updater archive a latest.json key", () => {
		assert.deepEqual(assetPlan("mac"), [
			{ to: "godspeed-mac-apple-silicon.dmg", updater: null },
			{ to: "godspeed-mac-apple-silicon.app.tar.gz", updater: "darwin-aarch64-app" },
		]);
		assert.equal(handOverZip("0.6.0"), "godspeed-0.6.0-arm64-mac.zip");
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

describe("the Mac package's compiled icon", () => {
	it("is old when a file of the icon drawing changed after it was compiled", () => {
		const dir = fs.mkdtempSync(path.join(os.tmpdir(), "godspeed-icon-age-"));
		const drawing = path.join(dir, "icon.icon", "Assets");
		fs.mkdirSync(drawing, { recursive: true });
		const [layer, compiled] = [path.join(drawing, "g.svg"), path.join(dir, "Assets.car")];
		fs.writeFileSync(layer, "");
		fs.writeFileSync(compiled, "");
		const at = (seconds: number) => new Date(1_700_000_000_000 + seconds * 1000);
		fs.utimesSync(layer, at(0), at(0));
		fs.utimesSync(compiled, at(60), at(60));
		fs.writeFileSync(path.join(drawing, ".DS_Store"), "");
		assert.equal(compiledIconIsOld(compiled, path.join(dir, "icon.icon")), false);
		fs.utimesSync(layer, at(120), at(120));
		assert.equal(compiledIconIsOld(compiled, path.join(dir, "icon.icon")), true);
		fs.rmSync(dir, { recursive: true });
	});
});
