//! The pdfium thread (replaces workers/pdf-text-worker.mjs and pdf.js in pdf-ops.ts).
//!
//! pdfium is a C library with one global state, so every PDF job in the process runs on one
//! thread, shared by every `Pdf` handle and started at the first job. The library is loaded at the
//! first job, never before, from the file `LH_PDFIUM_PATH` names or else from the resources folder
//! (the server's working directory): `libpdfium.dylib` on macOS, `libpdfium.so` on Linux,
//! `pdfium.dll` on Windows. A missing library fails the job with a text, and the next job tries
//! again.

use std::ffi::OsString;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

use gs_base::config::resolve;
use pdfium_render::prelude::{PdfDocument, Pdfium};
use tokio::sync::oneshot;

use crate::open::{open as open_fresh, open_resolved as open_resolved_fresh};

const STOPPED: &str = "The PDF reader stopped";
/// Recently opened PDFs kept on the pdfium thread so scrolling/multi-page reads avoid re-reading
/// and re-parsing the entire file on every page.
const DOC_CACHE_LIMIT: usize = 2;
/// Drop cached documents after this much idle time so memory is reclaimed.
const DOC_IDLE: Duration = Duration::from_secs(30);

type Job = Box<dyn FnOnce(Result<(&'static Pdfium, &mut DocCache), String>) + Send>;

struct CachedDoc<D> {
	key: PathBuf,
	stamp: (Option<SystemTime>, u64),
	doc: D,
}

/// Small MRU cache of parsed documents living exclusively on the pdfium thread.
pub(crate) struct DocCache<D = PdfDocument<'static>> {
	entries: Vec<CachedDoc<D>>,
}

impl<D> Default for DocCache<D> {
	fn default() -> Self {
		DocCache { entries: Vec::new() }
	}
}

impl DocCache<PdfDocument<'static>> {
	pub(crate) fn open<'a>(&'a mut self, pdfium: &'static Pdfium, file: &Path) -> Result<&'a PdfDocument<'static>, String> {
		self.get_or_open(file, || open_fresh(pdfium, file))
	}

	pub(crate) fn open_resolved<'a>(&'a mut self, pdfium: &'static Pdfium, file: &Path) -> Result<&'a PdfDocument<'static>, String> {
		self.get_or_open(file, || open_resolved_fresh(pdfium, file))
	}
}

impl<D> DocCache<D> {
	fn get_or_open(&mut self, file: &Path, load: impl FnOnce() -> Result<D, String>) -> Result<&D, String> {
		let key = resolve(file);
		let stamp = file_stamp(&key);
		if let Some(stamp) = stamp
			&& let Some(pos) = self.entries.iter().position(|e| e.key == key && e.stamp == stamp)
		{
			let entry = self.entries.remove(pos);
			self.entries.push(entry);
		} else {
			// Remove any stale entry for this path before loading fresh (or returning an error).
			self.entries.retain(|e| e.key != key);
			let doc = load()?;
			let stamp = stamp.or_else(|| file_stamp(&key)).unwrap_or((None, 0));
			if self.entries.len() >= DOC_CACHE_LIMIT {
				self.entries.remove(0);
			}
			self.entries.push(CachedDoc { key, stamp, doc });
		}
		self.entries.last().map(|e| &e.doc).ok_or_else(|| STOPPED.to_owned())
	}

	fn clear(&mut self) {
		self.entries.clear();
	}
}

fn file_stamp(path: &Path) -> Option<(Option<SystemTime>, u64)> {
	let meta = std::fs::metadata(path).ok()?;
	meta.is_file().then(|| (meta.modified().ok(), meta.len()))
}

/// The handle to the pdfium thread (cheap to clone).
#[derive(Clone)]
pub struct Pdf {
	library: Arc<Path>,
}

impl Pdf {
	/// Loads nothing until the first job; `resources` holds pdfium's library (falling back to
	/// `../Frameworks/libpdfium.dylib` on macOS when signed inside a `.app` bundle).
	pub fn new(resources: &Path) -> Pdf {
		let direct = Pdfium::pdfium_platform_library_name_at_path(resources);
		#[cfg(target_os = "macos")]
		let library = if !direct.exists() {
			let framework = resources.join("../Frameworks/libpdfium.dylib");
			if framework.exists() { framework } else { direct }
		} else {
			direct
		};
		#[cfg(not(target_os = "macos"))]
		let library = direct;
		Pdf { library: library.into() }
	}

	/// Like `new`, but the library file `LH_PDFIUM_PATH` names wins when it is set. The desktop app
	/// keeps the library outside the resources folder (the Mac signs it in `Frameworks`).
	pub fn from_env(resources: &Path) -> Pdf {
		Pdf::choose(std::env::var_os("LH_PDFIUM_PATH"), resources)
	}

	fn choose(named: Option<OsString>, resources: &Path) -> Pdf {
		named.map_or_else(|| Pdf::new(resources), |file| Pdf { library: PathBuf::from(file).into() })
	}

	/// Runs `work` on the pdfium thread and waits for its answer.
	pub(crate) async fn run<T: Send + 'static>(&self, work: impl FnOnce(&'static Pdfium, &mut DocCache) -> Result<T, String> + Send + 'static) -> Result<T, String> {
		let (reply, answer) = oneshot::channel();
		let job: Job = Box::new(move |ready| {
			let _ = reply.send(ready.and_then(|(pdfium, cache)| work(pdfium, cache)));
		});
		jobs()?.send((self.library.to_path_buf(), job)).map_err(|_| STOPPED.to_owned())?;
		answer.await.unwrap_or_else(|_| Err(STOPPED.to_owned()))
	}
}

/// The queue into the one pdfium thread, started on first use.
fn jobs() -> Result<&'static Sender<(PathBuf, Job)>, String> {
	static JOBS: OnceLock<Result<Sender<(PathBuf, Job)>, String>> = OnceLock::new();
	JOBS.get_or_init(|| {
		let (sender, jobs) = mpsc::channel();
		std::thread::Builder::new()
			.name("pdfium".into())
			.spawn(move || serve(jobs))
			.map(|_| sender)
			.map_err(|e| format!("The PDF reader could not start: {e}"))
	})
	.as_ref()
	.map_err(Clone::clone)
}

/// Runs jobs in order for the life of the process. A job that panics loses only its own answer.
fn serve(jobs: Receiver<(PathBuf, Job)>) {
	let mut library: Option<&'static Pdfium> = None;
	let mut cache = DocCache::default();
	loop {
		match jobs.recv_timeout(DOC_IDLE) {
			Ok((file, job)) => {
				let ready = match library {
					Some(pdfium) => Ok(pdfium),
					None => load(&file).map(|pdfium| {
						// pdfium lives on this thread for the life of the process; leaking gives
						// `'static` safely so `DocCache` can keep parsed `PdfDocument<'static>`.
						let static_ref: &'static Pdfium = Box::leak(Box::new(pdfium));
						library = Some(static_ref);
						static_ref
					}),
				};
				let outcome = catch_unwind(AssertUnwindSafe(|| job(ready.map(|pdfium| (pdfium, &mut cache)))));
				if outcome.is_err() {
					cache.clear();
				}
			}
			Err(RecvTimeoutError::Timeout) => cache.clear(),
			Err(RecvTimeoutError::Disconnected) => return,
		}
	}
}

/// pdfium binds once per process, so the first library found serves every `Pdf` after it.
fn load(file: &Path) -> Result<Pdfium, String> {
	let bindings = Pdfium::bind_to_library(file).map_err(|e| format!("The PDF reader could not load {}: {e}", file.display()))?;
	Ok(Pdfium::new(bindings))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_named_library_wins_over_the_resources_folder() {
		let resources = Path::new("/app/resources");
		let named = Pdf::choose(Some("/app/Frameworks/pdfium-here".into()), resources);
		assert_eq!(&*named.library, Path::new("/app/Frameworks/pdfium-here"));
		let by_folder = Pdf::choose(None, resources);
		assert_eq!(by_folder.library.parent(), Some(resources));
		assert_eq!(by_folder.library, Pdf::new(resources).library);
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn macos_falls_back_to_frameworks_libpdfium_inside_app_bundle() {
		let root = std::env::temp_dir().join(format!("gs-pdf-fw-{}", std::process::id()));
		let resources = root.join("Contents/Resources");
		let frameworks = root.join("Contents/Frameworks");
		std::fs::create_dir_all(&resources).unwrap();
		std::fs::create_dir_all(&frameworks).unwrap();
		let dylib = frameworks.join("libpdfium.dylib");
		gs_base::fsx::write_text_atomic(&dylib, "").unwrap();
		let pdf = Pdf::new(&resources);
		assert_eq!(&*pdf.library, resources.join("../Frameworks/libpdfium.dylib"));
		let _ = std::fs::remove_dir_all(&root);
	}

	#[test]
	fn doc_cache_reuses_unchanged_files_evicts_lru_and_reloads_on_change() {
		let root = std::env::temp_dir().join(format!("gs-pdf-cache-{}", gs_base::ids::uuid()));
		std::fs::create_dir_all(&root).unwrap();
		let (a, b, c) = (root.join("a.pdf"), root.join("b.pdf"), root.join("c.pdf"));
		for (p, body) in [(&a, "a1"), (&b, "b1"), (&c, "c1")] {
			gs_base::fsx::write_text_atomic(p, body).unwrap();
		}
		let mut cache: DocCache<usize> = DocCache::default();
		let mut loads = 0usize;
		let mut open = |cache: &mut DocCache<usize>, path: &Path| {
			*cache
				.get_or_open(path, || {
					loads += 1;
					Ok(loads)
				})
				.unwrap()
		};
		assert_eq!(open(&mut cache, &a), 1);
		assert_eq!(open(&mut cache, &a), 1, "cache hit");
		assert_eq!(open(&mut cache, &b), 2);
		// Touch a so b becomes the LRU entry.
		assert_eq!(open(&mut cache, &a), 1);
		assert_eq!(open(&mut cache, &c), 3, "evicts b, keeps a and c");
		assert_eq!(open(&mut cache, &a), 1);
		assert_eq!(open(&mut cache, &b), 4, "b was evicted");
		// Changing file size invalidates the cached document.
		gs_base::fsx::write_text_atomic(&b, "b1-longer").unwrap();
		assert_eq!(open(&mut cache, &b), 5);
		cache.clear();
		assert_eq!(open(&mut cache, &b), 6);
		let _ = std::fs::remove_dir_all(&root);
	}
}
