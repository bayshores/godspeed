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

	#[test]
	fn a_rounded_value_ends_an_older_one_that_is_another_number() {
		for (typed, expected) in [
			("x = 2\nx ≈ 4.36\n10*x =", None),
			("x = 2\nx ≈ 3\n10*x =", None),
			("x = 5\nx ≈ 2 or x ≈ 5\n10*x =", None),
			("x = 13/3\nx ≈ 4.33\n3x =", Some("13")),
			("x = 13/3\n$x \\approx 4.3$\n3x =", Some("13")),
			("x = -13/3\nx ~ -4\n3x =", Some("-13")),
			("x = 13/3\nx ≈ 4.36\n3x =", None),
			("x = 2\nx ≈ 4.36\nx = 5\n10*x =", Some("50")),
			("x = 2\nx ~= 4.36\n10*x =", None),
			("x = 13/3\ny = 8/3\nx ≈ 4.33, y ≈ 2.67\n3x + 3y =", Some("21")),
			("x = 0.25\nx ≈ 1e-3\n10*x =", None),
			("x = 3.2e-19\nx ≈ 1.6e-19\n10*x =", None),
			("x = 436123\nx ≈ 4.36e5\n10*x =", Some("4361230")),
		] {
			assert_eq!(answer_latex(typed).as_deref(), expected, "{typed}");
		}
	}

	#[test]
	fn answers_what_was_typed_and_not_what_the_engine_would_read() {
		for (typed, expected) in [
			("2.5(4) =", "10"),
			("2.5 (4) =", "10"),
			("9.8(2) =", "19.6"),
			("0.5(10) =", "5"),
			("$2.5(4)=$", "10"),
			("$2.5\\left(4\\right)=$", "10"),
			("x = 2.5(4)\nx + 1 =", "11"),
			("2 3/4 =", "2.75"),
			("1 1/2 + 2 1/4 =", "3.75"),
			("1 000 + 2 =", "1002"),
			("x = 2 1/2\nx * 2 =", "5"),
			("cos 60° * 10 =", "5"),
			("ln 2 * 3 =", "2.079441542"),
			("sin pi/3 =", "0.8660254038"),
			("sin^2 30° =", "0.25"),
			("sin² 30° =", "0.25"),
			("sin(30°) * 2 =", "1"),
			("log2(8) =", "3"),
			("log2 8 =", "3"),
			("log10(100) =", "2"),
			("log(100) =", "2"),
			("log100 =", "2"),
			("a = 5\n(a) 2+2 =", "4"),
			("(2) 3+4 =", "7"),
			("(2) (3+4) =", "14"),
			("10 – 3 + 2 =", "9"),
			("2^3! =", "64"),
			("(2^3)! =", "40320"),
			("4^50% =", "2"),
			("2^-(1+2) =", "0.125"),
			("5.(4) =", "20"),
			("if I do 2^10 =", "1024"),
			("(1/2)(9.8)(3)^2 =", "44.1"),
		] {
			// An exact answer stands before its decimal.
			let answer = answer_latex(typed).unwrap_or_default();
			assert_eq!(answer.rsplit("\\approx ").next(), Some(expected), "{typed}: {answer}");
		}
	}

	#[test]
	fn a_decimal_that_comes_out_whole_is_not_only_near_its_answer() {
		for (typed, expected) in [("2.5 * 4 =", "10"), ("0.1 * 20 =", "2"), ("20% * 50 =", "10"), ("2.5 * -4 =", "-10")] {
			assert_eq!(answer_latex(typed).as_deref(), Some(expected), "{typed}");
		}
	}

	#[test]
	fn an_answer_with_the_digits_that_were_typed_still_shows() {
		for (typed, expected) in [("21 * 6 =", "126"), ("3 * 51 =", "153"), ("8 * 86 =", "688"), ("21x * 6 =", "126x")] {
			assert_eq!(answer_latex(typed).as_deref(), Some(expected), "{typed}");
		}
		assert_eq!(answer_latex("x^2 * 3 ="), None);
	}

	#[test]
	fn a_decimal_beside_a_letter_or_i_has_the_digits_of_one_alone() {
		for (typed, expected) in [
			("7.5x/3.6 =", Some("2.083333333x")),
			("2.5x*4 =", Some("10x")),
			("0.5x*2 =", Some("x")),
			("2.0x =", None),
			("x/3 + x/3 =", Some("\\frac{2x}{3}")),
			("(1.5+2i)/3.7 =", Some("0.4054054054+0.5405405405i")),
			("1.5e16x*1.1 =", Some("16500000000000000x")),
			("1234567890123456.5x*2 =", Some("2469135780246913x")),
			("1.5e400x*2 =", Some("3\\cdot10^{400}x")),
			("solve F = 1.8*C + 32 for C", Some("C=0.5555555556F-17.77777778")),
			("solve x^2 + x + 1.5 = 0", Some("x=-0.5+1.118033989i\\text{ or }x=-0.5-1.118033989i")),
		] {
			assert_eq!(answer_latex(typed).as_deref(), expected, "{typed}");
		}
	}

	#[test]
	fn a_root_of_a_negative_number_is_worked_out() {
		for (typed, expected) in [
			("sqrt(-3) =", Some("\\sqrt{3}i")),
			("sqrt(-12) =", Some("2\\sqrt{3}i")),
			("-sqrt(-12) =", Some("-2\\sqrt{3}i")),
			("sqrt(-12)*1 =", Some("2\\sqrt{3}i")),
			("$\\sqrt{-2}=$", Some("\\sqrt{2}i")),
			("sqrt(-9) =", Some("3i")),
			("sqrt(4-16) =", Some("2\\sqrt{3}i")),
			("sqrt(-x) =", None),
		] {
			assert_eq!(answer_latex(typed).as_deref(), expected, "{typed}");
		}
	}

	#[test]
	fn a_power_that_is_the_letter_t_counts() {
		for (typed, expected) in [
			("T = 10\n1000 * 1.05^T =", Some("1628.894627")),
			("P = 1000\nr = 0.05\nT = 10\nP(1+r)^T =", Some("1628.894627")),
			("T = 3\n$T^T=$", Some("27")),
			("T = 2\na = 3^T\na + 1 =", Some("10")),
			("2^T =", None),
			("$2^T=$", None),
			("e^T =", None),
			("d/dT 2^T =", Some("\\ln(2)\\times2^{T}")),
			("solve 100*1.05^T = 200", Some("T=14.20669908")),
		] {
			assert_eq!(answer_latex(typed).as_deref(), expected, "{typed}");
		}
	}

	#[test]
	fn a_function_with_no_real_value_is_no_answer() {
		for (typed, expected) in [
			("log(-10) =", None),
			("log(-10) + 1 =", None),
			("log2(-8) + 1 + 1 =", None),
			("sin^-1(2) =", None),
			("cos^-1(2) + 1 =", None),
			("sqrt(-3) + ln(2) =", Some("\\sqrt{3}i+\\ln(2)")),
			("sqrt(-ln(2)) =", Some("i\\sqrt{\\ln(2)}")),
			("log(5) =", Some("\\log_{10}(5)\\approx 0.6989700043")),
		] {
			assert_eq!(answer_latex(typed).as_deref(), expected, "{typed}");
		}
	}

	#[test]
	fn a_letter_that_holds_degrees_is_an_angle_in_a_function() {
		assert_eq!(answer_latex("A = 30°\nsin(A) =").as_deref(), Some("\\frac{1}{2}\\approx 0.5"));
		assert_eq!(answer_latex("A = 180° - 150°\nsin(A) =").as_deref(), Some("\\frac{1}{2}\\approx 0.5"));
		for (sum, expected) in [
			("sin(A) =", "0.5735764364"),
			("sin(2A) =", "0.9396926208"),
			("10*tan(A) =", "7.002075382"),
			("sin(A/2) =", "0.3007057995"),
			("sin(180° - A) =", "0.5735764364"),
			("sin(π - A) =", "0.5735764364"),
			("sin(π/2 - A) =", "0.8191520443"),
			("B = 90° - A\nsin(B) =", "0.8191520443"),
			("w = 2\nt = 3\nsin(w*t + A) =", "0.3218472748"),
			("x = 1\nsin(x + 30°) =", "0.9988864023"),
			("B = 65°\nA/B =", "0.5384615385"),
			("t = 60°\nt/360° =", "0.1666666667"),
			("A = 35\n180 - A =", "145"),
			("solve 2A = 90", "A=45"),
		] {
			let answer = answer_latex(&format!("A = 35°\n{sum}")).unwrap_or_default();
			assert_eq!(answer.rsplit("\\approx ").next(), Some(expected), "{sum}: {answer}");
		}
		assert_eq!(answer_latex("A = 40°\nB = 60°\nC = 180° - A - B\nsin(C) =").as_deref(), Some("\\sin(\\frac{4\\pi}{9})\\approx 0.984807753"));
		assert_eq!(answer_latex("A = 30°\nB = 90 - A\nsin(B) ="), None);
	}

	#[test]
	fn a_power_of_e_with_an_angle_in_degrees_is_a_number() {
		assert_eq!(answer_latex("e^(i*60°) =").as_deref(), Some("\\frac{1}{2}+\\frac{\\sqrt{3}}{2}i"));
		assert_eq!(answer_latex("z = 2 + 3*e^(i*60°)\n2z =").as_deref(), Some("2(\\frac{7}{2}+\\frac{3\\sqrt{3}}{2}i)"));
	}

	#[test]
	fn a_letter_before_a_bracket_is_a_product_only_when_it_has_a_value() {
		for (typed, expected) in [
			("x(2) =", None),
			("x = 3\n2x + 1 =", Some("7")),
			("solve 2x + 3 = 11", Some("x=4")),
			("y = f(2)\nf = 3\n2f + 1 =", Some("7")),
			("x = 3\nx(x+1) =", Some("12")),
			("P = 1000\nr = 0.05\nt = 10\nP(1+r)^t =", Some("1628.894627")),
			("P = 2\nP(A) =", None),
			("N = 5\nN(3) =", Some("15")),
			("N(3) =", None),
			("N = 4\n(N)(3) =", Some("12")),
			("m = 5\nD = 3\nt = 2\n(m)(D)(t) =", Some("30")),
			("D(x) =", None),
		] {
			assert_eq!(answer_latex(typed).as_deref(), expected, "{typed}");
		}
	}

	#[test]
	fn an_older_value_does_not_belong_to_the_letter_worked_on() {
		for (typed, expected) in [
			("x = 3\nint x^2 dx =", Some("\\frac{x^3}{3}+C")),
			("x = 30°\nint x^2 dx =", Some("\\frac{x^3}{3}+C")),
			("x = 30°\nint_0^1 x^2 dx =", Some("\\frac{1}{3}\\approx 0.3333333333")),
			("x = 30°\n$\\lim_{x \\to 0} \\frac{\\sin x}{x}$ =", Some("1")),
			("x = 30°\n$\\sum_{x=1}^{3} x$ =", Some("6")),
			("x = 7\nsolve 2x + 3 = 11", Some("x=4")),
			("x = 7\na = 2\nsolve a*x = 8 for x", Some("x=4")),
			("$\\frac{dy}{dx}=$", None),
			("solve x + 1 = x + 1", None),
			("solve 3.7x = 5", Some("x=1.351351351")),
			("solve 0.1x = 0.3", Some("x=3")),
		] {
			assert_eq!(answer_latex(typed).as_deref(), expected, "{typed}");
		}
	}

	#[test]
	fn the_letters_e_and_i_are_constants_until_a_line_gives_them_a_value() {
		for (typed, expected) in [
			("i^2 =", Some("-1")),
			("P = 100\ni = 0.05\nP(1+i)^2 =", Some("110.25")),
			("a = 2\ne = 0.5\na(1-e^2) =", Some("1.5")),
			("i = 2\nR = 5\ni^2*R =", Some("20")),
			("i = sqrt(-1)\ni^2 =", Some("-1")),
			("i = 3\nsin(pi*i) + i =", Some("3")),
			("i = 0.05\nr = 1 + i\nr*2 =", Some("2.1")),
			("i = 3\n$\\sum_{i=1}^{10} i=$", Some("55")),
			("i = 1,000\ni*2 =", None),
			("i = 1,000\ni(2) =", None),
			("P = 100\ni = 1,000\nP(i) =", None),
		] {
			assert_eq!(answer_latex(typed).as_deref(), expected, "{typed}");
		}
	}

	#[test]
	fn a_derivative_or_an_integral_is_of_all_that_was_typed() {
		for (typed, expected) in [
			("d/dx x(x+1) =", "2x+1"),
			("d/dx (x+1)^2 =", "2x+2"),
			("d/dx (x+1)*3 =", "3"),
			("d/dx x^2 + 3x =", "2x+3"),
			("d/dx d/dx x^3 =", "6x"),
			("d/dx (d/dx x^3) =", "6x"),
			("(d/dx (x+1))(x+2) =", "x+2"),
			("$\\frac{d}{dx}(x^2)+\\frac{d}{dx}(x^3)=$", "3x^2+2x"),
			("int x dx/2 =", "\\frac{x^2}{4}+C"),
			("$\\int \\frac{dx}{x}=$", "\\ln(\\vert x\\vert)+C"),
			("int_0^(2pi) sin x dx =", "0"),
			("int_0^1 2x dx =", "1"),
			("int_0^5(9.8)t dt =", "122.5"),
			("int_0^1 (dx/(1+x^2)) =", "\\frac{\\pi}{4}\\approx 0.7853981634"),
			("int (x^2+1)^2 dx =", "\\frac{x^5}{5}+\\frac{2x^3}{3}+x+C"),
			("int_0^1 (x^2+1)^2 dx =", "\\frac{28}{15}\\approx 1.866666667"),
			("int_0^2 (x^2-2x)^2 dx =", "\\frac{16}{15}\\approx 1.066666667"),
		] {
			assert_eq!(answer_latex(typed).as_deref(), Some(expected), "{typed}");
		}
		for unfinished in ["int_-1^1 1/x dx =", "int_-1^1 (1+1/x)^2 dx =", "int (x^2+1)^200 dx ="] {
			assert_eq!(answer_latex(unfinished), None, "{unfinished}");
		}
	}

	#[test]
	fn an_integral_over_equal_factors_is_of_their_power() {
		for (typed, expected) in [
			("int 1/(x*x) dx =", "\\frac{-1}{x}+C"),
			("int 1/x/x dx =", "\\frac{-1}{x}+C"),
			("int (x*x)^-1 dx =", "\\frac{-1}{x}+C"),
			("$\\int \\frac{1}{x \\cdot x}\\,dx=$", "\\frac{-1}{x}+C"),
			("int_1^2 1/(r*r) dr =", "\\frac{1}{2}\\approx 0.5"),
			("int 1/(x*x*x) dx =", "\\frac{-1}{2x^2}+C"),
			("int 1/(x^2*x) dx =", "\\frac{-1}{2x^2}+C"),
			("int 1/(x*x^2) dx =", "\\frac{-1}{2x^2}+C"),
			("int 1/((2x+1)(2x+1)) dx =", "\\frac{-1}{2(2x+1)}+C"),
			("int 1/(x*x + 1) dx =", "\\arctan(x)+C"),
			("int 1/(a*a*x) dx =", "\\frac{\\ln(\\vert x\\vert)}{a^2}+C"),
			("A = int_1^2 1/(x*x) dx\nA*4 =", "2"),
			// The engine works this one out only as it was typed.
			("int_0^1 1/(cos(x)*cos(x)) dx =", "\\tan(1)\\approx 1.557407725"),
		] {
			assert_eq!(answer_latex(typed).as_deref(), Some(expected), "{typed}");
		}
	}

	#[test]
	fn an_integral_whose_derivative_is_not_what_was_typed_is_no_answer() {
		for wrong in [
			"int cos(3x^2 + 2x) dx =",
			"int sin(2t^2 + 3t) dt =",
			"int_0^1 cos(2x^2 + 3x) dx =",
			"int cos(a*x^2 + b*x) dx =",
			"int sin(2x^3 + x) dx =",
			"int cos(3x^2 + 2x) + x dx =",
			"A = int_0^1 cos(2x^2 + 3x) dx\nA*2 =",
			"solve k = int_0^1 cos(2x^2 + 3x) dx for k",
			"int_-3^-2 1/sqrt(x^2 - 1) dx =",
			"int_-3^-2 sqrt(x^2 - 1) dx =",
			"int_0^0.5 1/sqrt(x^2 - 6x + 5) dx =",
			"solve k = int_0^1 e^(x^3) dx for k",
			"$\\int_0^1 \\sum_{n=1}^{3} x^n\\,dx=$",
		] {
			assert_eq!(answer_latex(wrong), None, "{wrong}");
		}
		for (right, expected) in [
			("int cos(3x + 2) dx =", "\\frac{1}{3}\\sin(3x+2)+C"),
			("int cos(a*x + b) dx =", "\\frac{1}{a}\\sin(ax+b)+C"),
			("int x*sin(x^2) dx =", "-\\frac{1}{2}\\cos(x^2)+C"),
			("int 1/x^2 dx =", "\\frac{-1}{x}+C"),
			("int 1/(x^2 + x) dx =", "\\ln(\\frac{\\vert x\\vert}{\\vert x+1\\vert})+C"),
			// Its derivative has the other sign below 0.
			("int 1/(x*sqrt(x^2 - 1)) dx =", "\\mathrm{arcsec}(x)+C"),
			("int_-2^2 sqrt(4 - x^2) dx =", "2\\pi\\approx 6.283185307"),
		] {
			assert_eq!(answer_latex(right).as_deref(), Some(expected), "{right}");
		}
		assert_eq!(answer_latex("solve k*int_0^1 x^2 dx = 1 for k").as_deref(), Some("k=3"));
		// What is integrated almost vanishes at one of the points.
		assert!(answer_latex("int (x^2 - 5)^6 dx =").is_some());
		// No point it is compared at has a real value.
		assert!(answer_latex("int sqrt(x - 5) dx =").is_some());
	}

	#[test]
	fn a_solution_no_logarithm_can_take_is_left_out() {
		for (typed, expected) in [
			("solve log(x^2 - 6) = log(x)", Some("x=3")),
			("solve log2(x^2 - 6) = log2(x)", Some("x=3")),
			("solve ln(x^2 - 3) = ln(2x)", Some("x=3")),
			("solve ln(3x - 2) = ln(2x - 3)", None),
			("solve ln(x^2 - 1) = ln(x - 1)", None),
			("solve log(x) + log(x - 3) = 1", Some("x=5")),
			("solve ln(x + 6) = ln(x^2)", Some("x=-2\\text{ or }x=3")),
			("solve ln(x^2) = ln(9)", Some("x=3\\text{ or }x=-3")),
			("solve ln(-x) = 1", Some("x=-e")),
			("solve ln(x) = -40", Some("x=e^{-40}")),
			("solve log(x+3) = -12", Some("x=-\\frac{2999999999999}{1000000000000}")),
			("solve ln(ln(x)) = 11", Some("x=\\exp(e^{11})")),
			("solve ln(x) = a for x", Some("x=e^{a}")),
			("solve $\\log_a(3x-2) = \\log_a(2x-3)$ for x", None),
		] {
			assert_eq!(answer_latex(typed).as_deref(), expected, "{typed}");
		}
	}

	#[test]
	fn a_solution_that_does_not_solve_its_equation_gets_no_answer() {
		for (typed, expected) in [
			("solve (x+1)*sqrt(x-2) = 4", None),
			("solve (x+1)*sqrt(x+1) = 8", None),
			("solve (x+1)*sqrt(x+a) = 4 for x", None),
			("solve (a+b)*sqrt(x) = 5 for x", None),
			("solve x*sqrt(x+1) = 6", Some("x=3")),
			("solve sqrt(x) = -a for x", Some("x=a^2\\text{ where }0\\le-a")),
			("solve x^2 = -4", Some("x=2i\\text{ or }x=-2i")),
			("solve y = sin(a) + 2y for y", Some("y=-\\sin(a)")),
			("solve sqrt(x+3) + sqrt(x) = a+b for x", None),
			("solve sqrt(x+a) + sqrt(x) = 2 for x", None),
			("solve sqrt(x+a) + sqrt(x) = 4 for x", None),
			("solve sqrt(x+a) + sqrt(x) = 10 for x", None),
			("solve sqrt(x-a) + sqrt(x) = 20 for x", None),
			("solve sqrt(x-6) = sqrt(6x+7)", None),
			("solve (x+1)*sqrt(x-2) = 0", Some("x=2")),
			("solve (x-5)*sqrt(x-100)*sqrt(101-x) = 0", Some("x=100\\text{ or }x=101")),
			// Their conditions hold for an a from -1 to 0, where a root never is.
			("solve sqrt(sin(x)) = a for x", None),
			("solve sqrt(1-cos(x)) = a for x", None),
			("solve sqrt(x+a) + sqrt(x) = b + ln(a) for x", None),
			("solve ln(x) + ln(a) = 2 for x", Some("x=\\frac{e^{2}}{a}")),
			("solve ln(x) = b - ln(a) for x", Some("x=\\frac{e^{b}}{a}")),
			("solve ln(x) + ln(x+a) = b for x", None),
			("solve (x+1)*sqrt(x-2) + ln(a-10) = 4 + ln(a-10) for x", None),
			("solve ln(x) = ln(a-10) for x", Some("x=a-10")),
		] {
			assert_eq!(answer_latex(typed).as_deref(), expected, "{typed}");
		}
	}

	#[test]
	fn an_equation_with_a_solution_the_engine_misses_gets_no_answer() {
		for (typed, expected) in [
			("solve (x^2-7x)^2 = (x^2-5x)^2 for x", None),
			("solve |2^x - 5| = 3", None),
			("solve ||x| - 3| = 1", None),
			("solve $|\\frac{x}{a}-1| = 2$ for x", None),
			("solve |x^2 + k*x| = 16 for x", None),
			("solve |x^2 + 3| = 7", Some("x=2\\text{ or }x=-2")),
			("solve |x - 1| = 2x", Some("x=\\frac{1}{3}")),
			("solve |x^2 - 4| = 5", Some("x=3\\text{ or }x=-3")),
			("solve |x^2 + x - 2| = 4", Some("x=2\\text{ or }x=-3")),
			("solve $|\\frac{x-m}{s}| = 2$ for x", Some("x=m-2\\vert s\\vert\\text{ or }x=m+2\\vert s\\vert")),
		] {
			assert_eq!(answer_latex(typed).as_deref(), expected, "{typed}");
		}
	}

	#[test]
	fn a_right_solution_with_other_letters_in_it_is_shown() {
		for (typed, expected) in [
			// With an x of 9, e^(-81) is lost in rounding beside 1/3.
			("solve ln(3y+1) = C - x^2 for y", "y=\\frac{1}{3}\\exp(C-x^2)-\\frac{1}{3}"),
			("solve ln(3y-2) = C - 3x^2/2 for y", "y=\\frac{1}{3}\\exp(C-\\frac{3x^2}{2})+\\frac{2}{3}"),
			("solve ln(3x+1) = -3 - b^2 for x", "x=\\frac{1}{3}\\exp(-b^2-3)-\\frac{1}{3}"),
			("solve ln(x) + ln(p-6) = -p^2 for x", "x=\\frac{\\exp(-p^2)}{p-6}"),
			// The logarithm takes no a up to 10, and no T up to 273.
			("solve ln(x) + ln(a-10) = 2 for x", "x=\\frac{e^{2}}{a-10}"),
			("solve log(x) = 3log(T-273) for x", "x=10^{3\\log(T-273)}"),
			// The engine's other solutions are complex numbers.
			("solve |x^3 - k| = 5 for x", "x=\\sqrt[3]{k+5}\\text{ or }x=\\sqrt[3]{k-5}"),
			("solve |x^2| = a^2 for x", "x=\\vert a\\vert\\text{ or }x=-\\vert a\\vert"),
			// The root of a negative number, raised to its power again, can be another number.
			("solve P*V^g = k for V", "V=\\sqrt[g]{\\frac{k}{P}}"),
			("solve a*b^x = c for b", "b=\\sqrt[x]{\\frac{c}{a}}"),
			("solve T*V^(g-1) = k for V", "V=\\sqrt[g-1]{\\frac{k}{T}}"),
			// Neither the b nor the d alone on one side has a type the engine knows.
			("solve sqrt(x^2-9) = b for x", "x=\\sqrt{b^2+9}\\text{ where }0\\le b\\text{ or }x=-\\sqrt{b^2+9}\\text{ where }0\\le b"),
			("solve sqrt((x-a)^2+c^2) = d for x", "x=a+\\sqrt{d^2-c^2}\\text{ where }0\\le d\\text{ or }x=a-\\sqrt{d^2-c^2}\\text{ where }0\\le d"),
			("solve |x^2| = a^2 + b^2 for x", "x=\\sqrt{a^2+b^2}\\text{ or }x=-\\sqrt{a^2+b^2}"),
			// Nobody can tell whether the condition holds when the letter under its root is below 0.
			("solve $v = \\sqrt{2gh}$ for h", "h=\\frac{v^2}{2g}\\text{ where }0\\le\\frac{\\sqrt{2}v}{2\\sqrt{g}}"),
			("solve $v = \\sqrt{2gh}$ for g", "g=\\frac{v^2}{2h}\\text{ where }0\\le\\frac{\\sqrt{2}v}{2\\sqrt{h}}"),
			("solve $v = \\sqrt{2as}$ for a", "a=\\frac{v^2}{2s}\\text{ where }0\\le\\frac{\\sqrt{2}v}{2\\sqrt{s}}"),
			("solve $v = \\sqrt{2as}$ for s", "s=\\frac{v^2}{2a}\\text{ where }0\\le\\frac{\\sqrt{2}v}{2\\sqrt{a}}"),
			("solve $p = \\sqrt{2mE}$ for E", "E=\\frac{p^2}{2m}\\text{ where }0\\le\\frac{\\sqrt{2}p}{2\\sqrt{m}}"),
			("solve $v = \\sqrt{3kT}$ for T", "T=\\frac{v^2}{3k}\\text{ where }0\\le\\frac{\\sqrt{3}v}{3\\sqrt{k}}"),
			("solve $d = \\sqrt{2hR}$ for h", "h=\\frac{d^2}{2R}\\text{ where }0\\le\\frac{\\sqrt{2}d}{2\\sqrt{R}}"),
		] {
			assert_eq!(answer_latex(typed).as_deref(), Some(expected), "{typed}");
		}
	}

	#[test]
	fn a_solution_that_holds_for_few_values_of_a_letter_is_not_left_out() {
		for (typed, expected) in [
			("solve ln(x^2-k) = ln(2x) for x", "x=\\sqrt{k+1}+1\\text{ or }x=1-\\sqrt{k+1}"),
			("solve sqrt(x^2-k) = sqrt(x) for x", "x=\\frac{1}{2}(\\sqrt{4k+1}+1)\\text{ or }x=\\frac{1}{2}-\\frac{1}{2}\\sqrt{4k+1}"),
			("solve sqrt(x+1) = sqrt(k-x^2) for x", "x=\\frac{1}{2}\\sqrt{4k-3}-\\frac{1}{2}\\text{ or }x=-\\frac{1}{2}\\sqrt{4k-3}-\\frac{1}{2}"),
			("solve ln(x+1) = ln(k-x^2) for x", "x=\\frac{1}{2}\\sqrt{4k-3}-\\frac{1}{2}\\text{ or }x=-\\frac{1}{2}\\sqrt{4k-3}-\\frac{1}{2}"),
			("solve sqrt(k*x+1) = sqrt(k-x^2) for x", "x=\\frac{1}{2}(\\sqrt{k^2+4k-4}-k)\\text{ or }x=\\frac{1}{2}(-k-\\sqrt{k^2+4k-4})"),
			("solve (x-k)*sqrt(x-5)*sqrt(6-x) = 0 for x", "x=k\\text{ or }x=5\\text{ or }x=6"),
			("solve (x-k)*sqrt(x-20)*sqrt(21-x) = 0 for x", "x=k\\text{ or }x=20\\text{ or }x=21"),
			// The inside of a root is 0 at the solution, which rounding can bring below 0.
			("solve sqrt(x^2-p^2) = sqrt(x+p) for x", "x=\\frac{1}{2}(\\sqrt{4p^2+4p+1}+1)\\text{ or }x=\\frac{1}{2}-\\frac{1}{2}\\sqrt{4p^2+4p+1}"),
			("solve sqrt(x^2+b*x) = sqrt(x) for x", "x=\\frac{1}{2}(-b+\\sqrt{(b-1)^2}+1)\\text{ or }x=\\frac{1}{2}(-b-\\sqrt{(b-1)^2}+1)"),
			// These have a second one, which holds for no value of the letter.
			("solve ln(x^2+C) = ln(x-12) for x", "x=\\frac{1}{2}(\\sqrt{-4C-47}+1)"),
			("solve ln(x^2-b^2) = ln(x+b) for x", "x=\\frac{1}{2}(\\sqrt{4b^2+4b+1}+1)"),
			("solve sqrt(x^2-k^2) = sqrt(2x-2) for x", "x=\\sqrt{k^2-1}+1"),
		] {
			assert_eq!(answer_latex(typed).as_deref(), Some(expected), "{typed}");
		}
	}

	#[test]
	fn solutions_that_never_hold_together_get_no_answer() {
		for typed in [
			"solve (x^2-a^2)/(x-a) = 0 for x",
			"solve ln(k*x) = ln(x^2-1) for x",
			"solve ln(k*x) = ln(x^2+3x) for x",
			"solve sqrt(k*x) = sqrt(x^2-1) for x",
		] {
			assert_eq!(answer_latex(typed), None, "{typed}");
		}
	}

	#[test]
	fn common_formulas_stay_well_below_the_time_limit() {
		// On a stack as large as the app gives the calculator: a test's own is too small for it on Windows.
		let count = thread::Builder::new().stack_size(WORKER_STACK_SIZE).spawn(count_steps_of_common_formulas).unwrap();
		assert!(count.join().is_ok(), "a common formula has no answer, or takes too many steps");
	}

	fn count_steps_of_common_formulas() {
		let engine = JsEngine::start().expect("the calculator starts");
		// QuickJS asks every 10000 steps whether to stop. A busy Mac changes the time a line takes, but not this count,
		// and gets through about 4000 in the 2 seconds the app gives a line.
		let limit = 3500;
		let asked = Arc::new(AtomicU64::new(0));
		let count = Arc::clone(&asked);
		engine._runtime.set_interrupt_handler(Some(Box::new(move || count.fetch_add(1, Ordering::Relaxed) >= limit)));
		for typed in [
			"solve c^2 = a^2 + b^2 - 2a*b*cos(x) for x",
			"solve y = A*sin(k*t+x) for x",
			"solve y = A*sin(x) + B*cos(z) for x",
			"solve n*sin(x) = m*sin(y) for x",
			"solve W = F*d*cos(x) for x",
			"solve a*x^2 + b*x + c = 0 for x",
			"solve $v = \\sqrt{2gh}$ for h",
			"solve ln(x^2+C) = ln(x-12) for x",
		] {
			asked.store(0, Ordering::Relaxed);
			let calc = find_calculation(typed, typed.len()).expect("expected calculation");
			let answer = engine.eval(&gs_json::stringify(&calc.to_engine_json()));
			assert!(matches!(answer, Ok(Some(_))), "{typed}: asked {} times", asked.load(Ordering::Relaxed));
		}
	}

	#[test]
	fn an_angle_with_more_solutions_than_the_engine_finds_gets_no_answer() {
		for typed in ["solve cos(3x) = 1", "solve sin(2x) = 1", "solve tan(x) = 1"] {
			assert_eq!(answer_latex(typed), None, "{typed}");
		}
		assert!(answer_latex("solve sin(x) = 1/2").is_some());
		assert!(answer_latex("solve sin(x + 1) = 1/2").is_some());
	}

	#[test]
	fn a_line_has_the_same_answer_every_time() {
		for typed in ["solve (x-7)/(7x+12) = a for x", "solve (m+M)*(v-u) = p for v"] {
			let first = answer_latex(typed);
			assert!(first.is_some(), "{typed}");
			for _ in 0..20 {
				assert_eq!(answer_latex(typed), first, "{typed}");
			}
		}
	}

	#[test]
	fn a_unit_after_a_number_does_not_take_the_value_of_a_letter() {
		for (typed, expected) in [
			("s = 100\nt = 9.8 s\ns/t =", "\\frac{100}{t}"),
			("m = 2\nh = 10 m\nm*9.8*h =", "19.6h"),
			("m = 70\nh = 1.8 m\nm/h^2 =", "\\frac{70}{h^2}"),
			("x = 3\ny = 2 x\ny + 1 =", "7"),
			("m = 3\ny = 2*m\ny + 1 =", "7"),
			("m = 3\ny = 2m\ny + 1 =", "7"),
			("s = 4\nA = 6 s^2\nA*2 =", "192"),
			("g = 10\n$h = \\frac{100}{2 g}$\nh*2 =", "10"),
			("m = 1000\nr = 6.4*10^6 m\nm/r =", "\\frac{1000}{r}"),
		] {
			assert_eq!(answer_latex(typed).as_deref(), Some(expected), "{typed}");
		}
	}

	#[test]
	fn a_number_in_e_notation_keeps_its_power_before_a_letter() {
		for (typed, expected) in [("t = 500\n3e8t =", "150000000000"), ("E = 8\nx = 1\n2E+3x =", "19"), ("x = 2\n1.6e-19x =", "3.2\\times10^{-19}"), ("x = 3\n2e3x =", "6000"), ("2e3cos(0) =", "2000"), ("5e - 2 =", "11.59140914")] {
			let answer = answer_latex(typed).unwrap_or_default();
			assert_eq!(answer.rsplit("\\approx ").next(), Some(expected), "{typed}: {answer}");
		}
	}

	#[test]
	fn a_long_decimal_keeps_its_whole_digits() {
		for (typed, expected) in [("123456789012.5 + 0.25 =", "123456789012.75"), ("1234567890.5 + 1 =", "1234567891.5")] {
			assert_eq!(answer_latex(typed).as_deref(), Some(expected), "{typed}");
		}
	}

	#[test]
	fn a_piece_is_worked_out_as_it_is_drawn() {
		for (typed, expected) in [
			("1/2 * 10^3 =", "500"),
			("9/5 * 10^2 + 32 =", "212"),
			("$1/2 \\cdot 10^3=$", "500"),
			("2e-5/4e-8 =", "500"),
			("2e + 3 =", "8.436563657"),
			("$2e + 3=$", "8.436563657"),
			("E = 8\n2E + 3 =", "19"),
			("$2^10=$", "1024"),
			("$2^10$ * 3 =", "3072"),
			("$1+2$ * 3 =", "7"),
			("$50% * 20=$", "10"),
			("$\\cos 60^\\circ \\cdot 10=$", "5"),
			("$\\sin 30^\\circ=$", "0.5"),
			("$\\log_2 8=$", "3"),
			("$2\\frac{3}{4}=$", "2.75"),
			("$5\\frac{9.8}{2}=$", "24.5"),
			("$4^\\frac12=$", "2"),
			("$\\frac{1}{2}(9.8)(3)^2=$", "44.1"),
			("$\\sum_{n=1}^{10} n=$", "55"),
			("$\\prod_{k=1}^{5} k=$", "120"),
			("$\\sum_{n=1}^{10} n^2$ =", "385"),
			("$\\sum_{n=1}^{10} n$ + 5 =", "60"),
			("$\\sum_{n=1}^{10} n$ * 2 =", "110"),
			("$\\prod_{k=1}^{5} k$ =", "120"),
			("$S = \\sum_{n=1}^{4} n=10$\n2S =", "20"),
			("$S = \\sum_{n=1}^{4} n$\n2S =", "20"),
			("solve x = $\\sum_{n=1}^{4} n$", "x=10"),
			("$\\binom{5}{2}=$", "10"),
		] {
			// An exact answer stands before its decimal.
			let answer = answer_latex(typed).unwrap_or_default();
			assert_eq!(answer.rsplit("\\approx ").next(), Some(expected), "{typed}: {answer}");
		}
	}
}
