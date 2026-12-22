//! Single persistent background worker thread running the bundled `@cortex-js/compute-engine`
//! + `calc_bundle.ts` script inside QuickJS (`rquickjs`).
//!
//! Rebuild `calc_bundle.js.gz` with `node scripts/build-calc-bundle.mjs`.

use std::io::Read as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use flate2::read::GzDecoder;
use gs_json::Json;
use rquickjs::{Context, Function, Object, Runtime};
use tokio::sync::oneshot;

use super::calc_parse::{CalcAnswer, Calculation};

const BUNDLE_GZ: &[u8] = include_bytes!("calc_bundle.js.gz");
/// Maximum memory allowed for the QuickJS calculator runtime (128 MiB).
const MEMORY_LIMIT: usize = 128 * 1024 * 1024;
/// Maximum JS call-stack size inside QuickJS (4 MiB; thread stack is 8 MiB).
const MAX_STACK_SIZE: usize = 4 * 1024 * 1024;
const WORKER_STACK_SIZE: usize = 8 * 1024 * 1024;
/// First load parses the bundle and constructs `ComputeEngine`; each calculation caps at 2 s.
/// Tests allow far more, since they run beside many other tests and builds on a busy machine.
pub(crate) const LOAD_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 120 } else { 15 });
pub(crate) const WORK_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 30 } else { 2 });

struct Job {
	version: u64,
	latest: Arc<AtomicU64>,
	payload: String,
	reply: oneshot::Sender<Option<CalcAnswer>>,
}

static WORKER: Mutex<Option<mpsc::Sender<Job>>> = Mutex::new(None);

fn spawn_worker() -> Option<mpsc::Sender<Job>> {
	let (tx, rx) = mpsc::channel::<Job>();
	let built = thread::Builder::new()
		.name("godspeed-calc".into())
		.stack_size(WORKER_STACK_SIZE)
		.spawn(move || worker_loop(rx));
	match built {
		Ok(_) => Some(tx),
		Err(err) => {
			eprintln!("[calc] failed to start calculator worker thread: {err}");
			None
		}
	}
}

fn send_job(job: Job) -> bool {
	let mut guard = match WORKER.lock() {
		Ok(guard) => guard,
		Err(poisoned) => poisoned.into_inner(),
	};
	if guard.is_none() {
		*guard = spawn_worker();
	}
	let Some(tx) = guard.as_ref() else { return false };
	match tx.send(job) {
		Ok(()) => true,
		Err(mpsc::SendError(retry_job)) => {
			eprintln!("[calc] calculator worker disconnected, respawning");
			*guard = spawn_worker();
			let Some(tx) = guard.as_ref() else { return false };
			if tx.send(retry_job).is_err() {
				eprintln!("[calc] calculator worker send failed after respawn");
				return false;
			}
			true
		}
	}
}

/// Evaluates `calc` on the background QuickJS worker without blocking any executor thread. A job
/// that `latest` has moved past answers `None`: skipped if it has not started, else let finish.
/// Stopping it midway could leave the bundle's one shared ComputeEngine half-changed, and
/// starting a new engine takes seconds.
pub(crate) async fn calculate_versioned(calc: &Calculation, version: u64, latest: Arc<AtomicU64>) -> Option<CalcAnswer> {
	let payload = gs_json::stringify(&calc.to_engine_json());
	let (reply_tx, reply_rx) = oneshot::channel();
	if !send_job(Job { version, latest, payload, reply: reply_tx }) {
		return None;
	}
	reply_rx.await.ok().flatten()
}

struct JsEngine {
	_runtime: Runtime,
	context: Context,
	/// When the running script must stop; None while idle.
	deadline: Arc<Mutex<Option<Instant>>>,
}

impl JsEngine {
	fn start() -> Result<Self, String> {
		let mut script = String::new();
		GzDecoder::new(BUNDLE_GZ)
			.read_to_string(&mut script)
			.map_err(|err| format!("decompress calc bundle: {err}"))?;

		let runtime = Runtime::new().map_err(|err| format!("init quickjs runtime: {err}"))?;
		runtime.set_memory_limit(MEMORY_LIMIT);
		runtime.set_max_stack_size(MAX_STACK_SIZE);

		let deadline = Arc::new(Mutex::new(Some(Instant::now() + LOAD_TIMEOUT)));
		let check = Arc::clone(&deadline);
		runtime.set_interrupt_handler(Some(Box::new(move || check.lock().ok().and_then(|g| *g).is_some_and(|until| Instant::now() >= until))));

		let context = Context::full(&runtime).map_err(|err| format!("init quickjs context: {err}"))?;
		let load_res = context.with(|ctx| ctx.eval::<(), _>(script.into_bytes()).map_err(|err| format!("load calc bundle: {err}")));
		if let Ok(mut guard) = deadline.lock() {
			*guard = None;
		}
		load_res?;
		Ok(Self { _runtime: runtime, context, deadline })
	}

	fn eval(&self, payload: &str) -> Result<Option<CalcAnswer>, String> {
		if let Ok(mut guard) = self.deadline.lock() {
			*guard = Some(Instant::now() + WORK_TIMEOUT);
		}
		let out = self.context.with(|ctx| {
			let calc_ns: Object = ctx.globals().get("GodspeedCalc").map_err(|err| format!("missing GodspeedCalc: {err}"))?;
			let run: Function = calc_ns.get("runCalc").map_err(|err| format!("missing runCalc: {err}"))?;
			let raw: String = run.call((payload,)).map_err(|err| format!("runCalc failed: {err}"))?;
			Ok::<String, String>(raw)
		});
		if let Ok(mut guard) = self.deadline.lock() {
			*guard = None;
		}
		let raw = out?;
		Ok(parse_answer_json(&raw))
	}
}

fn parse_answer_json(raw: &str) -> Option<CalcAnswer> {
	let value: Json = gs_json::parse(raw).ok()?;
	if value.is_null() {
		return None;
	}
	let latex = value["latex"].as_str()?.to_owned();
	let plain = value["plain"].as_str().map(str::to_owned);
	Some(CalcAnswer { latex, plain })
}

fn worker_loop(rx: mpsc::Receiver<Job>) {
	let mut engine: Option<JsEngine> = None;
	while let Ok(job) = rx.recv() {
		if job.latest.load(Ordering::Acquire) > job.version {
			let _ = job.reply.send(None);
			continue;
		}
		if engine.is_none() {
			match JsEngine::start() {
				Ok(started) => engine = Some(started),
				Err(err) => {
					eprintln!("[calc] {err}");
					let _ = job.reply.send(None);
					continue;
				}
			}
		}
		let answer = if let Some(js) = &engine {
			match js.eval(&job.payload) {
				Ok(ans) => ans.filter(|_| job.latest.load(Ordering::Acquire) <= job.version),
				Err(err) => {
					// Only a timeout stops a script midway, which may leave the engine half-changed.
					eprintln!("[calc] {err}");
					engine = None;
					None
				}
			}
		} else {
			None
		};
		let _ = job.reply.send(answer);
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::writing::calc_parse::find_calculation;

	fn eval_one(calc: &Calculation) -> Option<CalcAnswer> {
		let latest = Arc::new(AtomicU64::new(1));
		tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(calculate_versioned(calc, 1, latest))
	}

	fn answer_latex(text: &str) -> Option<String> {
		let calc = find_calculation(text, text.len()).expect("expected calculation");
		eval_one(&calc).map(|a| a.latex)
	}

	#[test]
	fn matches_compute_engine_golden_suite() {
		let simple = find_calculation("2+3 =", 5).unwrap();
		assert_eq!(eval_one(&simple), Some(CalcAnswer { latex: "5".into(), plain: Some("5".into()) }));
		assert_eq!(answer_latex("5! =").as_deref(), Some("120"));
		assert_eq!(answer_latex("2^10 =").as_deref(), Some("1024"));
		assert_eq!(answer_latex("abs(-4) =").as_deref(), Some("4"));
		assert_eq!(answer_latex("0.1+0.2 =").as_deref(), Some("0.3"));

		assert_eq!(answer_latex("1/3 + 1/6 =").as_deref(), Some("\\frac{1}{2}\\approx 0.5"));
		assert_eq!(answer_latex("sqrt(2) =").as_deref(), Some("\\sqrt{2}\\approx 1.414213562"));
		assert_eq!(answer_latex("sin(30°) =").as_deref(), Some("\\frac{1}{2}\\approx 0.5"));
		assert_eq!(answer_latex("2^100 =").as_deref(), Some("\\approx 1.2676506\\times10^{30}"));
		assert_eq!(answer_latex("sqrt(-1) =").as_deref(), Some("i"));

		assert_eq!(answer_latex("x = 3\nx^2 + 2x =").as_deref(), Some("15"));
		assert_eq!(answer_latex("(x+1)^2 =").as_deref(), Some("x^2+2x+1"));
		assert_eq!(answer_latex("d/dx x^3 =").as_deref(), Some("3x^2"));
		assert_eq!(answer_latex("int x^2 dx =").as_deref(), Some("\\frac{x^3}{3}+C"));
		assert_eq!(answer_latex("int_0^1 x^2 dx =").as_deref(), Some("\\frac{1}{3}\\approx 0.3333333333"));

		assert_eq!(answer_latex("solve 2x + 3 = 11").as_deref(), Some("x=4"));
		assert_eq!(answer_latex("solve x^2 = 4").as_deref(), Some("x=2\\text{ or }x=-2"));

		assert_eq!(answer_latex("12 ="), None);
		assert_eq!(answer_latex("1+2x ="), None);
		assert_eq!(answer_latex("1/0 ="), None);
	}

	#[test]
	fn works_with_the_newest_value_of_a_letter_and_without_a_list_mark() {
		assert_eq!(answer_latex("x = 3\nx = 3 + 4 = 7\nx + 1 =").as_deref(), Some("8"));
		assert_eq!(answer_latex("x = 3\nx = x + 1\nx^2 =").as_deref(), Some("16"));
		assert_eq!(answer_latex("x = 3\nx = 1/3 + 1/6 = $\\frac{1}{2}\\approx 0.5$\n4x =").as_deref(), Some("2"));
		assert_eq!(answer_latex("x = 5\nx = 1,000\nx + 1 ="), None);
		assert_eq!(answer_latex("2. -3 + 4 =").as_deref(), Some("1"));
	}
}
