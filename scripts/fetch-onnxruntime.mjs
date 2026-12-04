/**
 * fetch-onnxruntime.mjs — download ONNX Runtime's library into .stage/, where Linux loads it at run time.
 *
 * The static build `ort` links in on Macs and Windows needs a newer glibc than the Linux app
 * supports, so Linux loads the same version (the one `ort` 2.0.0-rc.15 links in). It comes from
 * Microsoft's own NuGet package, since its GitHub repository is gone; the library inside is the
 * same bytes as the old GitHub release (fetch-library.mjs checks them). The desktop builds run this
 * first; the packaging script ships the file with the app.
 */
import { fetchLibrary } from "./fetch-library.mjs";

if (process.platform !== "linux" || process.arch !== "x64") {
	console.error(`[fetch-onnxruntime] only x64 Linux loads ONNX Runtime at run time, not ${process.platform}-${process.arch}`);
	process.exit(1);
}
await fetchLibrary("fetch-onnxruntime", {
	url: "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/1.31.0/microsoft.ml.onnxruntime.1.31.0.nupkg",
	archiveSha256: "7e35fdb4f5adb62f01e60798e2e5ed05108f5fbbe1cca03fbcc37903cf7c5e3b",
	member: "runtimes/linux-x64/native/libonnxruntime.so",
	librarySha256: "469849977cb60744ea160927e1a3a0643fd4c55c0aff743251c6d293402e334e",
	file: "libonnxruntime.so",
});
