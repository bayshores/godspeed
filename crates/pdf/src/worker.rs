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
use gs_base::{clock, fsx, tasks};
use pdfium_render::prelude::{PdfDocument, Pdfium};
use tokio::sync::oneshot;

use crate::open::{parse, read_bytes, read_bytes_resolved};

const STOPPED: &str = "The PDF reader stopped";
/// How long reading a PDF off disk may take before failing cleanly (for example on a stalled cloud drive).
const READ_TIMEOUT_MS: i64 = 30_000;
const READ_TIMED_OUT: &str = "Timed out reading this PDF file. If it is stored in cloud storage, download it first, then try again.";

/// True for a reading error that says nothing about the PDF itself: its file is online-only, or the
/// read took too long. The same file may open at the next try.
pub fn may_open_later(err: &str) -> bool {
	err == fsx::DATALESS_FILE_ERROR || err == READ_TIMED_OUT
}

/// Recently opened PDFs kept on the pdfium thread so scrolling/multi-page reads avoid re-reading
/// and re-parsing the entire file on every page.
const DOC_CACHE_LIMIT: usize = 2;
/// Drop cached documents after this much idle time so memory is reclaimed.
const DOC_IDLE: Duration = Duration::from_secs(30);

type FileStamp = (Option<SystemTime>, u64);
type Job = Box<dyn FnOnce(Result<(&'static Pdfium, &mut DocCache), String>) + Send>;

struct CachedDoc<D> {
	key: PathBuf,
	stamp: Option<FileStamp>,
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

impl<D> DocCache<D> {
	fn get(&mut self, key: &Path, stamp: FileStamp) -> Option<&D> {
		let pos = self.entries.iter().position(|e| e.key == key && e.stamp == Some(stamp))?;
		let entry = self.entries.remove(pos);
		self.entries.push(entry);
		self.entries.last().map(|e| &e.doc)
	}

	fn put(&mut self, key: PathBuf, stamp: Option<FileStamp>, load: impl FnOnce() -> Result<D, String>) -> Result<&D, String> {
		if let Some(stamp) = stamp
			&& let Some(pos) = self.entries.iter().position(|e| e.key == key && e.stamp == Some(stamp))
		{
			let entry = self.entries.remove(pos);
			self.entries.push(entry);
			return self.entries.last().map(|e| &e.doc).ok_or_else(|| STOPPED.to_owned());
		}
		// Remove any stale entry for this path before parsing fresh (or returning an error).
		self.entries.retain(|e| e.key != key);
		let doc = load()?;
		if self.entries.len() >= DOC_CACHE_LIMIT {
			self.entries.remove(0);
		}
		self.entries.push(CachedDoc { key, stamp, doc });
		self.entries.last().map(|e| &e.doc).ok_or_else(|| STOPPED.to_owned())
	}

	fn remove(&mut self, key: &Path) {
		self.entries.retain(|e| e.key != key);
	}

	fn clear(&mut self) {
		self.entries.clear();
	}
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
	let meta = std::fs::metadata(path).ok()?;
	meta.is_file().then(|| (meta.modified().ok(), meta.len()))
}

enum CacheAttempt<T, W> {
	Hit(Result<T, String>),
	Miss(W),
}

async fn stat_off_thread(path: PathBuf, timeout_ms: i64) -> Result<Option<FileStamp>, String> {
	let task = tasks::spawn_blocking("pdf-stat", move || {
		if fsx::is_dataless_file(&path) {
			return Err(fsx::DATALESS_FILE_ERROR.to_owned());
		}
		Ok(file_stamp(&path))
	});
	match clock::within(timeout_ms, task).await {
		Some(Ok(result)) => result,
		Some(Err(err)) => Err(format!("The PDF file could not be checked: {err}")),
		None => Err(READ_TIMED_OUT.to_owned()),
	}
}

async fn read_off_thread(file: PathBuf, key: PathBuf, resolved_errors: bool, timeout_ms: i64) -> Result<(Vec<u8>, Option<FileStamp>), String> {
	let task = tasks::spawn_blocking("pdf-read", move || {
		let stamp = file_stamp(&key);
		let bytes = if resolved_errors { read_bytes_resolved(&file)? } else { read_bytes(&file)? };
		Ok((bytes, stamp))
	});
	match clock::within(timeout_ms, task).await {
		Some(Ok(result)) => result,
		Some(Err(err)) => Err(format!("The PDF file could not be read: {err}")),
		None => Err(READ_TIMED_OUT.to_owned()),
	}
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

	/// Runs `work` on the parsed document for `file`. Reads disk bytes off the pdfium thread so
	/// one stalled cloud file can never freeze other PDF operations in the app.
	pub(crate) async fn run_doc<T: Send + 'static>(&self, file: &Path, work: impl FnOnce(&PdfDocument<'static>) -> Result<T, String> + Send + 'static) -> Result<T, String> {
		self.run_doc_within(file, false, READ_TIMEOUT_MS, work).await
	}

	/// Like `run_doc`, using resolved-path error wording for page rendering.
	pub(crate) async fn run_doc_resolved<T: Send + 'static>(&self, file: &Path, work: impl FnOnce(&PdfDocument<'static>) -> Result<T, String> + Send + 'static) -> Result<T, String> {
		self.run_doc_within(file, true, READ_TIMEOUT_MS, work).await
	}

	async fn run_doc_within<T: Send + 'static>(
		&self,
		file: &Path,
		resolved_errors: bool,
		timeout_ms: i64,
		work: impl FnOnce(&PdfDocument<'static>) -> Result<T, String> + Send + 'static,
	) -> Result<T, String> {
		let key = resolve(file);
		let stamp = stat_off_thread(key.clone(), timeout_ms).await?;
		let work = match stamp {
			Some(stamp) => {
				let key_hit = key.clone();
				match self
					.run(move |_pdfium, cache| {
						Ok(match cache.get(&key_hit, stamp) {
							Some(doc) => CacheAttempt::Hit(work(doc)),
							None => {
								cache.remove(&key_hit);
								CacheAttempt::Miss(work)
							}
						})
					})
					.await?
				{
					CacheAttempt::Hit(result) => return result,
					CacheAttempt::Miss(work) => work,
				}
			}
			None => {
				let key_miss = key.clone();
				self.run(move |_pdfium, cache| {
					cache.remove(&key_miss);
					Ok(())
				})
				.await?;
				work
			}
		};
		let (bytes, fresh_stamp) = read_off_thread(file.to_path_buf(), key.clone(), resolved_errors, timeout_ms).await?;
		self.run(move |pdfium, cache| {
			let doc = cache.put(key, fresh_stamp, || parse(pdfium, bytes))?;
			work(doc)
		})
		.await
	}

	/// Runs `work` on the pdfium thread and waits for its answer.
	async fn run<T: Send + 'static>(&self, work: impl FnOnce(&'static Pdfium, &mut DocCache) -> Result<T, String> + Send + 'static) -> Result<T, String> {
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

	#[test]
	fn only_an_online_only_file_or_a_slow_read_may_open_later() {
		assert!(may_open_later(fsx::DATALESS_FILE_ERROR) && may_open_later(READ_TIMED_OUT));
		assert!(![crate::open::LOCKED, crate::open::INVALID, "EACCES: permission denied, open 'a.pdf'"].into_iter().any(may_open_later));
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
			let key = resolve(path);
			let stamp = file_stamp(&key);
			if let Some(stamp) = stamp
				&& let Some(hit) = cache.get(&key, stamp)
			{
				return *hit;
			}
			*cache
				.put(key, stamp, || {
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

	#[cfg(unix)]
	struct StalledFifo {
		root: PathBuf,
		path: PathBuf,
		// Holding the FIFO open read+write lets readers open immediately and block in `read()`,
		// simulating a hung cloud read while letting `Drop` unblock any reader (or zero readers)
		// without ever blocking in `open(O_WRONLY)`.
		holder: Option<std::fs::File>,
	}

	#[cfg(unix)]
	impl StalledFifo {
		fn new(name: &str) -> Self {
			let root = std::env::temp_dir().join(format!("gs-pdf-fifo-{}", gs_base::ids::uuid()));
			std::fs::create_dir_all(&root).unwrap();
			let path = root.join(name);
			let status = std::process::Command::new("mkfifo").arg(&path).status().unwrap();
			assert!(status.success(), "mkfifo failed");
			let holder = std::fs::OpenOptions::new().read(true).write(true).open(&path).unwrap();
			Self { root, path, holder: Some(holder) }
		}
	}

	#[cfg(unix)]
	impl Drop for StalledFifo {
		fn drop(&mut self) {
			// Unlink before closing `holder`: any reader that has not called `open()` yet gets
			// ENOENT immediately, and any reader already inside `read()` gets EOF when `holder` closes.
			let _ = std::fs::remove_file(&self.path);
			drop(self.holder.take());
			let _ = std::fs::remove_dir_all(&self.root);
		}
	}

	#[cfg(unix)]
	#[test]
	fn dropping_a_stalled_fifo_with_no_reader_returns_at_once() {
		let fifo = StalledFifo::new("unused.pdf");
		drop(fifo);
	}

	#[cfg(unix)]
	#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
	async fn a_stalled_pdf_read_times_out_off_the_pdfium_thread_without_blocking_other_pdfs() {
		// Reading the FIFO while `StalledFifo` holds the write end open blocks inside `read()`.
		let first = StalledFifo::new("stalled-1.pdf");
		let err = read_off_thread(first.path.clone(), resolve(&first.path), false, 80).await.unwrap_err();
		assert_eq!(err, READ_TIMED_OUT);
		drop(first);

		// Reuse test_support::shared_pdf so CI never silently skips if pdfium is missing.
		if let Some(pdf) = crate::test_support::shared_pdf() {
			let good = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/two-lines.pdf");
			// Warm up pdfium once before the concurrent timing window so cold library load cannot race it.
			pdf.pdf_probe(&good).await.unwrap();
			let second = StalledFifo::new("stalled-2.pdf");
			let stalled = tasks::spawn("test-stalled", {
				let (pdf, fifo) = (pdf.clone(), second.path.clone());
				async move { pdf.run_doc_within(&fifo, false, 1_000, |_| Ok(())).await }
			});
			clock::sleep(40).await;
			// Must succeed immediately even while `stalled` is blocked reading the FIFO.
			clock::within(500, pdf.pdf_probe(&good)).await.expect("pdfium thread must not be blocked by a stalled read").unwrap();
			assert_eq!(stalled.await.unwrap().unwrap_err(), READ_TIMED_OUT);
			drop(second);
		}
	}
}
