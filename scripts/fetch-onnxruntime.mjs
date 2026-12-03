/**
 * fetch-onnxruntime.mjs — download ONNX Runtime's library into .stage/, where it loads at run time.
 *
 * Linux: the static build `ort` links in on Apple silicon Macs and Windows needs a newer glibc
 * than the Linux app supports, so Linux loads the same version (the one `ort` 2.0.0-rc.15 links
 * in). Intel Macs: 1.23.2 is the last version Microsoft released for them. Both come from
 * Microsoft's own NuGet package, since its GitHub repository is gone; the libraries inside are the
 * same bytes as the old GitHub releases (fetch-library.mjs checks them). The desktop builds run this
 * before `tauri build`; the bundle config ships the file with the app.
 */
import { fetchLibrary } from "./fetch-library.mjs";

const NUGET = "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime";
const BUILDS = {
	"linux-x64": {
		url: `${NUGET}/1.31.0/microsoft.ml.onnxruntime.1.31.0.nupkg`,
		archiveSha256: "7e35fdb4f5adb62f01e60798e2e5ed05108f5fbbe1cca03fbcc37903cf7c5e3b",
		member: "runtimes/linux-x64/native/libonnxruntime.so",
		librarySha256: "469849977cb60744ea160927e1a3a0643fd4c55c0aff743251c6d293402e334e",
		file: "libonnxruntime.so",
	},
	"darwin-x64": {
		url: `${NUGET}/1.23.2/microsoft.ml.onnxruntime.1.23.2.nupkg`,
		archiveSha256: "25fe172f7fcdf34f2b5b02c8b997f6b88abc282956849d4af4335af23d0c4e4a",
		member: "runtimes/osx-x64/native/libonnxruntime.dylib",
		librarySha256: "8c9c78de65ea3786f987c0d980e9c1b13a3a5fbc6b3e2965ba05b450e6e4c054",
		file: "libonnxruntime.dylib",
	},
};

const build = BUILDS[`${process.platform}-${process.arch}`];
if (!build) {
	console.error(`[fetch-onnxruntime] only x64 Linux and Intel Macs load ONNX Runtime at run time, not ${process.platform}-${process.arch}`);
	process.exit(1);
}
await fetchLibrary("fetch-onnxruntime", build);
