/**
 * The source of `calc_bundle.js.gz`, the script `calc_engine.rs` runs in QuickJS. Works out a
 * writing box's calculation with the Compute Engine: a value (exact when it can be, with its
 * decimal), a simplified or expanded expression, a derivative or integral, or an equation's
 * solutions. Null whenever the answer isn't certain or adds nothing.
 *
 * After changing this file or the engine's version, run `node scripts/build-calc-bundle.mjs`.
 */
import { compile, ComputeEngine, isFunction, isNumber, sym, type Expression as Expr } from "@cortex-js/compute-engine";

/** The calculation `calc_parse.rs` sends (`Calculation::to_engine_json`). */
interface Calculation {
	/** value: an expression ending in "="; solve: an equation to solve. */
	kind: "value" | "solve";
	/** The expression, or the equation, as LaTeX. */
	latex: string;
	/** The letter to solve for, when the line names it ("for x"). */
	variable: string | null;
	/** Values given on the lines above, in order. Null is one with no clear reading. A rounded one is a number such as 4.36 or -1.6e-19, which only tells whether the letter's older value still holds. */
	defs: { name: string; latex: string | null; isRounded: boolean }[];
}

/** A worked-out answer, as `calc_parse.rs` reads it (`CalcAnswer`). */
interface CalcAnswer {
	/** As LaTeX: shown in grey, and kept as math. */
	latex: string;
	/** A plain number ("42"), kept as text outside math. */
	plain: string | null;
}

/** LaTeX that KaTeX draws and the teacher reads: plain e and i, no digit grouping. */
const LATEX = { digitGroupSeparator: "", imaginaryUnit: "i", exponentialE: "e", prettify: true };

/** Significant digits in a decimal, like a calculator's screen. */
const DIGITS = 10;

/** Longer whole numbers show in scientific notation. */
const MAX_INTEGER_DIGITS = 30;

/** Operators left over when the engine couldn't work something out. */
const UNFINISHED = /"(D|Integrate|Limit|Sum|Product|Error|Derivative)"/;

/** Functions the engine leaves as typed for a number they give no real value for, as in log(-10). */
const PARTLY_REAL = ["Log", "Ln", "Arcsin", "Arccos", "Arcsec", "Arccsc", "Arcosh", "Artanh"];

/** The most products a power of a sum is multiplied out into. More would take longer than a sum may. */
const MAX_PRODUCTS = 128;

/** Where the answer of an integral is compared with what was integrated. Nobody types these numbers, so none is a zero of a typed sum. */
const CHECK_POINTS = [0.3719, 1.3171, 2.2393, -0.6173, -1.7291];

/** Functions that take the same value again and again as what is inside them grows. */
const REPEATING = ["Sin", "Cos", "Tan", "Cot", "Sec", "Csc"];

/** How many times an equation with other letters in it is tried, each time with other values for them. */
const SAMPLES = 32;

/** The most one step of arithmetic is off, as a part of what it comes to. It is far more than a computer's own rounding, since the engine finds some solutions step by step. */
const ROUNDING = 1e-12;

/** Where an equation is looked at for solutions the engine left out, closer together near 0. Nobody types these numbers, so none is where an equation has no value. */
const SCANNED = Array.from({ length: 601 }, (_, i) => Math.sign(i - 300) * 0.00100037 * 1.07 ** Math.abs(i - 300));

/** Letters the engine takes for its own constants, each with a symbol for one the learner gave a value. No sum it gets holds these symbols. */
const OWN_SYMBOLS: Record<string, string> = { e: "epsilon", i: "iota" };

const symbolOf = (letter: string): string => OWN_SYMBOLS[letter] ?? letter;

function calculate(ce: ComputeEngine, calc: Calculation): CalcAnswer | null {
	const given = new Set<string>();
	const values: Record<string, Expr> = {};
	for (const def of calc.defs) {
		const { latex } = def;
		if (def.isRounded && latex !== null && roundsTo(values[symbolOf(def.name)], latex)) continue;
		const value = latex === null || def.isRounded ? null : inOwnScope(ce, () => {
			const input = read(ce, latex, values, given);
			return input && workedOut(ce, substitute(input, values));
		});
		if (value?.isValid && value.unknowns.length === 0) values[symbolOf(def.name)] = value;
		// The older value no longer holds, and no answer is better than a wrong one.
		else delete values[symbolOf(def.name)];
		given.add(def.name);
	}
	const input = read(ce, calc.latex, values, given);
	if (!input?.isValid || input.getSubexpressions("D").some(dropsLetter)) return null;
	for (const name of ownLetters(input, calc)) delete values[name];
	const expr = substitute(input, values);
	if (expr.unknowns.some((letter) => Object.values(OWN_SYMBOLS).includes(letter))) return null;
	return calc.kind === "solve" ? solve(ce, expr, calc.variable) : value(ce, expr, calc.latex);
}

/** Whether `value` is `typed` once rounded to as many digits. */
function roundsTo(value: Expr | undefined, typed: string): boolean {
	const exact = value?.N();
	const [digits = "", exponent = "0"] = typed.toLowerCase().split("e");
	const lastDigit = 10 ** (Number(exponent) - (digits.split(".")[1]?.length ?? 0));
	// A little over a half, since 2.675 is a hair less than that inside the computer.
	return exact?.im === 0 && Math.abs(exact.re - Number(typed)) <= 0.5000001 * lastDigit;
}

/** Does `work` in a scope of its own, since the engine keeps what it takes a letter for, such as a function's name, until its scope ends. */
function inOwnScope<T>(ce: ComputeEngine, work: () => T): T {
	ce.pushScope();
	try {
		return work();
	} finally {
		ce.popScope();
	}
}

/** Reads LaTeX as `calc_latex.rs` writes it. Null when a letter before a bracket may name a function. The letters in `given` stand on an earlier line of their own. */
function read(ce: ComputeEngine, latex: string, values: Record<string, Expr>, given: ReadonlySet<string>): Expr | null {
	let namesFunction = false;
	// The engine reads a letter before a bracket as a function, where one that has a value multiplies.
	const product = latex.replace(/\)\s*\(/g, ")\\cdot (").replace(/\\[a-zA-Z]+|(\{[eE]\}|[a-zA-Z])\s*\((?=(?:(\{E\}|[a-zA-Z])\))?)/g, (typed: string, before?: string, inside?: string) => {
		if (before === undefined) return typed;
		const hasValue = (letter: string) => symbolOf(letter.replace(/[{}]/g, "")) in values;
		// P(A) is a probability, whatever P was above. N and D are functions of the engine's own.
		if (hasValue(before) ? inside !== undefined && !hasValue(inside) : before === "N" || before === "D") namesFunction = true;
		return hasValue(before) ? `${before}\\cdot (` : typed;
	});
	const named = product.replace(/\\[a-zA-Z]+|[ei]/g, (typed) => (typed in OWN_SYMBOLS && given.has(typed) ? `\\${OWN_SYMBOLS[typed]} ` : typed));
	// It takes digits in brackets after a decimal for repeating ones (2.5(4) = 2.5444…), where a learner multiplies.
	const multiplied = named.replace(/(\d\.[\d\s]*|\.\d[\d\s]*)\(/g, "$1\\cdot (");
	// It takes a power that is the letter T alone for a transpose, and drops it.
	return namesFunction ? null : ce.parse(multiplied.replaceAll("^{T}", "^{(T)}"));
}

/** Whether a derivative is only of letters that may depend on its own one, as in dy/dx, which the engine takes for 0. */
function dropsLetter(derivative: Expr): boolean {
	let body = derivative;
	while (isFunction(body) && ["D", "Function", "Block"].includes(body.operator)) body = body.ops[0]!;
	const letter = isFunction(derivative) ? sym(derivative.ops[1]) : undefined;
	return body.unknowns.length > 0 && (letter === undefined || !body.has(letter));
}

/** The letters an older value does not belong to: the one to solve for, and the one of an integral without limits. */
function ownLetters(input: Expr, calc: Calculation): readonly string[] {
	if (calc.kind === "solve") return calc.variable ? [calc.variable] : input.unknowns.length === 1 ? input.unknowns : [];
	return input.getSubexpressions("Integrate").flatMap((integral) => {
		const limits = isFunction(integral) ? integral.ops[1] : undefined;
		const [letter, from] = isFunction(limits) ? limits.ops.map(sym) : [];
		// With no "dx" it may be any letter in it.
		if (letter === undefined || letter === "Nothing") return integral.unknowns;
		return from === "Nothing" ? [letter] : [];
	});
}

function substitute(expr: Expr, values: Record<string, Expr>): Expr {
	return Object.keys(values).length ? expr.subs(values) : expr;
}

/** Whether `part` is a power of a sum, such as (x^2+1)^2, that is quickly multiplied out. */
function isSmallPower(part: Expr): boolean {
	const [sum, power] = isFunction(part) && part.operator === "Power" ? part.ops : [];
	return sum !== undefined && isFunction(sum) && sum.operator === "Add" && power?.isInteger === true && power.re > 1 && sum.ops.length ** power.re <= MAX_PRODUCTS;
}

/** `expr` with its powers of a sum multiplied out. Null when it holds none, or when working it out again would take longer than a sum may: with a large power, or an integral of more than a polynomial. */
function multipliedOut(ce: ComputeEngine, expr: Expr): Expr | null {
	const powers = expr.getSubexpressions("Power").filter((part) => isFunction(part) && part.ops[0]?.operator === "Add");
	const isPolynomial = (body: Expr | undefined) => body?.polynomialCoefficients([...body.unknowns]) !== undefined;
	if (powers.length === 0 || !powers.every(isSmallPower) || !expr.getSubexpressions("Block").every((block) => isFunction(block) && isPolynomial(block.ops[0]))) return null;
	return expr.map((part) => (isSmallPower(part) ? ce.box(["Expand", part]).evaluate() : part));
}

const isFinished = (result: Expr): boolean => result.isValid && !UNFINISHED.test(JSON.stringify(result.json));

/** `part` with its equal factors as one power, when it is a product: x^2*x as x^3. */
function asPowers(ce: ComputeEngine, part: Expr): Expr {
	if (!isFunction(part) || part.operator !== "Multiply") return part;
	const factors: { base: Expr; power: number }[] = [];
	for (const factor of part.ops) {
		const [under, exponent] = isFunction(factor) && factor.operator === "Power" ? factor.ops : [];
		const isWhole = under !== undefined && exponent?.isInteger === true;
		const [base, power] = isWhole ? [under, exponent.re] : [factor, 1];
		const same = base.unknowns.length > 0 ? factors.find((other) => other.base.isSame(base)) : undefined;
		if (same) same.power += power;
		else factors.push({ base, power });
	}
	if (factors.length === part.ops.length) return part;
	return ce.box(["Multiply", ...factors.map(({ base, power }) => ce.box(["Power", base, power]))]);
}

/** `expr` with x*x under a slash as x^2, since the engine integrates 1/(x*x) as if x*x were a multiple of x. */
function withPowersBelow(ce: ComputeEngine, expr: Expr): Expr {
	return expr.map((part) => {
		const [top, bottom] = isFunction(part) && part.operator === "Divide" ? part.ops : [];
		return top && bottom ? ce.box(["Divide", top, bottom.map((below) => asPowers(ce, below))]) : part;
	});
}

/** Whether the engine's answer of `integral` without its limits has another derivative than what was integrated, as the one it gives for cos(3x^2+2x). `integral` stands in `sum`, which came to `result`. */
function isMisworked(ce: ComputeEngine, integral: Expr, sum: Expr, result: Expr): boolean {
	const [integrand, limits] = isFunction(integral) ? integral.ops : [];
	const [block, variable] = isFunction(integrand) ? integrand.ops : [];
	const letter = sym(variable);
	if (integrand === undefined || letter === undefined || !isFunction(block)) return false;
	const [named, ...bounds] = isFunction(limits) ? limits.ops : [];
	// Behind a sum over n the engine takes the dx for d times x, and integrates over d.
	if (letter === "d" && sym(named) !== "d") return true;
	const withoutLimits = ce.box(["Integrate", integrand, letter]);
	// Working it out a second time could take longer than a sum may.
	const answer = withoutLimits.isSame(sum) ? result : withoutLimits.evaluate();
	if (!isFinished(answer)) return false;
	// An integral inside this one is worked out once, not at every point.
	const sides = [block.ops[0]!.evaluate(), ce.box(["D", answer, letter]).evaluate()];
	const others = Object.fromEntries(sides.flatMap((side) => side.unknowns).map((other, i) => [other, ce.number(1.4142 + 0.3183 * i)]));
	// The engine's arcosh of a number below 0 has the wrong sign, which its derivative doesn't show.
	const isArcoshBelowZero = (part: Expr) => isFunction(part) && bounds.some((limit) => part.ops[0]!.subs({ [letter]: limit }).N().re < 0);
	if (answer.getSubexpressions("Arcosh").some(isArcoshBelowZero)) return true;
	const goesBelowZero = bounds.some((limit) => limit.N().re < 0);
	// Below 0 the usual answer of a root may have the other sign, as arcsec(x) has.
	const pairs = CHECK_POINTS.filter((point) => point > 0 || goesBelowZero)
		.map((point) => sides.map((side) => side.subs({ ...others, [letter]: ce.number(point) }).N()))
		.filter((pair) => pair.every((side) => side.im === 0 && Number.isFinite(side.re)))
		.map((pair) => pair.map((side) => side.re));
	const largest = Math.max(0, ...pairs.flat().map(Math.abs));
	// Close to a zero of what was integrated, rounding alone is a large part of the number.
	return pairs.some(([typed, found]) => Math.abs(typed! - found!) > 1e-6 * Math.max(Math.abs(typed!), Math.abs(found!)) + 1e-12 * largest);
}

/** What `expr` comes to. Null when the engine leaves a part of it unfinished, or gets an integral in it wrong. */
function workedOut(ce: ComputeEngine, expr: Expr): Expr | null {
	if (!expr.has("Integrate")) {
		const result = expr.evaluate();
		return isFinished(result) ? result : null;
	}
	const powers = withPowersBelow(ce, expr);
	// The engine finds no integral of 1/cos(x)^2, but one of 1/(cos(x)*cos(x)).
	for (const sum of powers.isSame(expr) ? [expr] : [powers, expr]) {
		let result = sum.evaluate();
		// It leaves the integral of (x^2+1)^2 unfinished, and works it out once multiplied out.
		if (!isFinished(result)) result = multipliedOut(ce, sum)?.evaluate() ?? result;
		if (isFinished(result) && !sum.getSubexpressions("Integrate").some((integral) => isMisworked(ce, integral, sum, result))) return result;
	}
	return null;
}

function value(ce: ComputeEngine, expr: Expr, typed: string): CalcAnswer | null {
	const result = workedOut(ce, expr);
	if (result === null) return null;
	if (result.unknowns.length === 0) {
		const answer = numberAnswer(result);
		// "12 =": nothing to work out.
		return answer && !sameUpToOrder(answer.latex, typed) ? answer : null;
	}
	const expanded = ce.box(["Expand", result]).evaluate();
	const shown = expanded.isValid ? expanded : result;
	const latex = roundedLatex(shown);
	// Only reordered ("1+2x" → "2x+1") or rounded ("2.0x" → "2x"): nothing worked out.
	if ([latex, tidy(shown.toLatex(LATEX))].some((answer) => sameUpToOrder(answer, typed))) return null;
	const indefinite = /\\int(?!_)/.test(typed);
	return { latex: indefinite ? `${latex}+C` : latex, plain: null };
}

function numberAnswer(result: Expr): CalcAnswer | null {
	if (result.isFinite === false) return null;
	const n = result.N();
	const re = n.re;
	const im = n.im;
	if (!Number.isFinite(re) || !Number.isFinite(im)) return null;
	// Such an answer would only show the sum again.
	if (im !== 0 && PARTLY_REAL.some((name) => result.getSubexpressions(name).some((part) => part.N().im !== 0))) return null;
	if (im !== 0) return { latex: roundedLatex(isDecimal(result) ? n : withRootWorkedOut(result)), plain: null };
	if (result.isInteger) {
		const digits = tidy(result.toLatex(LATEX));
		if (/^-?\d+$/.test(digits) && digits.replace("-", "").length <= MAX_INTEGER_DIGITS) return { latex: digits, plain: digits };
		// A decimal that came out whole (2.5*4), which the engine writes as "10.0".
		if (Number.isSafeInteger(re)) return { latex: String(re), plain: String(re) };
		return { latex: `\\approx ${decimal(re).latex}`, plain: null };
	}
	if (isDecimal(result)) return decimal(re);
	// Exact but not whole (1/3, √2, π): the exact form, then its decimal.
	const approx = decimal(re);
	return { latex: `${tidy(result.toLatex(LATEX))}\\approx ${approx.latex}`, plain: null };
}

/** `result`, or √3 i when it is √(-3), since the engine leaves a root of a negative number that stands alone as it was typed. */
function withRootWorkedOut(result: Expr): Expr {
	if (isFunction(result) && result.operator === "Negate") return withRootWorkedOut(result.ops[0]!).neg();
	const under = isFunction(result) && result.operator === "Sqrt" ? result.ops[0]! : undefined;
	if (under === undefined || under.N().im !== 0) return result;
	return result.engine.box(["Multiply", ["Sqrt", under.neg()], "ImaginaryUnit"]).evaluate();
}

/** A decimal number (0.1+0.2), not an exact form like a fraction or root. */
function isDecimal(result: Expr): boolean {
	const json = result.json;
	return typeof json === "number" || (typeof json === "object" && json !== null && "num" in json);
}

/** `x` with the digits an answer shows. A long whole part keeps its own digits, up to those the engine's number holds. */
function shortened(x: number): number {
	const size = Math.abs(x);
	if (Number.isInteger(x) || size >= 1e15) return x;
	return Number(x.toPrecision(size >= 10 ** (DIGITS - 1) ? 15 : DIGITS));
}

/** The LaTeX of `expr` with every decimal in it shortened, since the engine writes each with all the digits it holds. */
function roundedLatex(expr: Expr): string {
	const rounded = expr.map((part) => {
		if (!isNumber(part) || part.isExact) return part;
		const [re, im] = [shortened(part.re), shortened(part.im)];
		// A number past what a double holds would become 0 or infinite.
		return Number.isFinite(re) && Number.isFinite(im) && (re !== 0 || im !== 0) ? part.engine.number({ re, im }) : part;
	});
	// The engine writes a decimal that came out whole and is very long as "16500000000000000.0".
	return tidy(rounded.toLatex(LATEX)).replace(/\.0(?!\d)/g, "");
}

function decimal(x: number): CalcAnswer {
	if (x === 0) return { latex: "0", plain: "0" };
	const size = Math.abs(x);
	if (size >= 1e15 || size < 1e-6) {
		const [mantissa, exponent] = x.toExponential(DIGITS - 1).split("e");
		const m = String(Number(mantissa));
		return { latex: `${m}\\times10^{${Number(exponent)}}`, plain: null };
	}
	const s = String(shortened(x));
	return { latex: s, plain: s };
}

function tidy(latex: string): string {
	return latex.replaceAll("\\exponentialE", "e").replaceAll("\\imaginaryI", "i").replaceAll("\\,", "").trim();
}

/** The same numbers and signs in another order (spacing and \cdot aside). Numbers count whole, since 21*6 has the digits of 126. */
function sameUpToOrder(a: string, b: string): boolean {
	const norm = (s: string) => (s.replace(/\s/g, "").replace(/\\cdot|\\left|\\right|[{}]/g, " ").match(/\d+(?:\.\d+)?|[^\s\d]/g) ?? []).sort().join(" ");
	return norm(a) === norm(b);
}

function isExpr(x: unknown): x is Expr {
	return typeof x === "object" && x !== null && "evaluate" in x;
}

function solutionLatex(solution: Expr): string {
	const isRealDecimal = isDecimal(solution) && solution.im === 0;
	return isRealDecimal ? decimal(solution.re).latex : roundedLatex(solution);
}

/** What `solution` comes to, and when. With a letter as the base of a logarithm, the engine gives "-1 if 0 < a and a ≠ 1". */
function foundIn(solution: Expr): { found: Expr; condition: Expr | null } {
	const [condition, found] = isFunction(solution) && solution.operator === "If" ? solution.ops : [];
	return found ? { found, condition: condition! } : { found: solution, condition: null };
}

/** What `condition` compares. */
function sidesOf(condition: Expr): Expr[] {
	const parts = isFunction(condition) ? [...condition.ops] : [];
	return condition.operator === "And" ? parts.flatMap(sidesOf) : parts;
}

/** What each letter stands for, or how far rounding may have moved it. */
type Numbers = Record<string, number>;

/** A number, and how far rounding may have moved it. Not a number where a part of what it comes from has no real value, or one too large for the computer. */
interface Rounded {
	value: number;
	error: number;
}

/** Whether `gap` is further from 0 than rounding can move it. */
function isClear({ value, error }: Rounded): boolean {
	return Math.abs(value) > error;
}

/** Whether `gap` is 0 as far as rounding lets one tell. */
function isZero({ value, error }: Rounded): boolean {
	return Math.abs(value) <= error;
}

/** A fast way to work out `expr`. Null where the engine has none, as for a gcd. */
function compiled(expr: Expr) {
	try {
		return compile(expr, { fallback: false });
	} catch {
		return null;
	}
}

/** What `step` comes to with `values`. Not a number when that is not a real one, or too large. */
function numberFrom(step: ReturnType<typeof compiled>, values: Numbers): number {
	const result: unknown = step?.run?.(values);
	return typeof result === "number" && Number.isFinite(result) ? result : NaN;
}

/** Works out `expr` for real values of its letters. It goes one step at a time, as only so it shows how far rounding moves the result. */
function inReals(ce: ComputeEngine, expr: Expr): (values: Numbers, errors?: Numbers) => Rounded {
	const letter = sym(expr);
	if (expr.unknowns.length === 0) {
		const { re, im } = expr.N();
		const value = im === 0 && Number.isFinite(re) ? re : NaN;
		return () => ({ value, error: Number.isInteger(value) ? 0 : ROUNDING * Math.abs(value) });
	}
	if (letter !== undefined) return (values, errors) => ({ value: values[letter]!, error: errors?.[letter] ?? 0 });
	// The n of a sum over n has no value of its own, so the sum is one step.
	const isOneStep = expr.has("Limits");
	const inputs = isOneStep ? expr.unknowns.map((name) => ({ name, work: inReals(ce, ce.symbol(name)) })) : [];
	const parts = (isFunction(expr) ? expr.ops : []).map((part, i) => {
		if (isOneStep || part.unknowns.length === 0) return part;
		inputs.push({ name: `part_${i}`, work: inReals(ce, part) });
		return `part_${i}`;
	});
	const step = compiled(isOneStep ? expr : ce.box([expr.operator, ...parts]));
	return (values, errors) => {
		const worked = inputs.map(({ name, work }) => ({ name, ...work(values, errors) }));
		const at: Numbers = Object.fromEntries(worked.map(({ name, value }) => [name, value]));
		// The inside of a root is often 0 at a solution, and rounding can bring it below.
		if (Number.isNaN(numberFrom(step, at))) for (const input of worked.filter(isZero)) at[input.name] = 0;
		const value = numberFrom(step, at);
		const isExact = Number.isSafeInteger(value) && worked.every((input) => input.error === 0 && Number.isInteger(input.value));
		// What is too small for the computer, as e^(-1000), comes to 0.
		let error = isExact ? 0 : ROUNDING * Math.abs(value) + Number.MIN_VALUE;
		for (const input of worked.filter((other) => other.error !== 0)) {
			const moveTo = (other: number) => Math.abs(numberFrom(step, { ...at, [input.name]: other }) - value);
			const moves = [input.value - input.error, input.value + input.error].map(moveTo);
			// When it may be 0, a division by it can come to anything. A root of it still has a real value at 0, though not below.
			error += isZero(input) ? Math.max(moveTo(0), ...moves.filter((move) => !Number.isNaN(move))) : Math.max(...moves);
		}
		return { value, error };
	};
}

/** Whether `condition` holds. Null where nobody can tell, as for 0 <= v/sqrt(g) with a g below 0. */
function testOf(ce: ComputeEngine, condition: Expr | null): (values: Numbers) => boolean | null {
	if (condition === null) return () => true;
	// It was made before its letters had a type.
	const test = compiled(ce.box(condition.json));
	const sides = sidesOf(condition).map((side) => inReals(ce, side));
	return (values) => (sides.some((work) => Number.isNaN(work(values).value)) ? null : (test?.run?.(values) as unknown) === true);
}

/** The numbers among and between `points` at which `gap` crosses or touches 0. `roundedGap` works out the same more slowly, and tells how far rounding moves it. */
function zerosOf(points: readonly number[], gap: (x: number) => number, roundedGap: (x: number) => Rounded): number[] {
	const zeros: number[] = [];
	const addCrossing = (from: number, to: number) => {
		let [low, high] = [from, to];
		const sign = Math.sign(gap(from));
		for (let i = 0; i < 100; i++) {
			const middle = (low + high) / 2;
			if (middle === low || middle === high) break;
			if (Math.sign(gap(middle)) === sign) low = middle;
			else high = middle;
		}
		// Where it jumps from one side of 0 to the other, as 1/x does, it does not come close to 0.
		if (Math.abs(gap(high)) < 1e-3 * Math.abs(gap(from))) zeros.push(high);
	};
	const scanned = points.map(gap);
	for (let i = 1; i < points.length - 1; i++) {
		const [from, x, to] = points.slice(i - 1, i + 2) as [number, number, number];
		const [before, here, after] = scanned.slice(i - 1, i + 2) as [number, number, number];
		const isLowest = here * before > 0 && here * after > 0 && Math.abs(here) < Math.abs(before) && Math.abs(here) <= Math.abs(after);
		if (here !== 0 && !(here * after < 0) && !isLowest) continue;
		// Far out, both sides of e^x = e^(2x) round to 0, which is no solution.
		if (![here * after < 0 ? x : from, to].every((end) => isClear(roundedGap(end)))) continue;
		if (here === 0) zeros.push(x);
		else if (!isLowest) addCrossing(x, to);
		else {
			let [low, high] = [from, to];
			for (let j = 0; j < 80; j++) {
				const [left, right] = [low + (high - low) * 0.4, low + (high - low) * 0.6];
				if (Math.sign(here) * (gap(left) - gap(right)) < 0) high = right;
				else low = left;
			}
			if (gap(low) * here < 0) [from, to].forEach((end) => addCrossing(end, low));
			// Beside 1/x near 0 the search runs off to where rounding hides everything.
			else if (Math.abs(gap(low)) < Math.abs(here) && isZero(roundedGap(low))) zeros.push(low);
		}
	}
	return zeros;
}

/** `count` sets of values for `letters`, one for each time the equation is tried: from 0.03 to 300000 in size, and in half of the sets all above 0. It takes many, since the solution of sqrt(x+a)+sqrt(x) = 4 holds for an a up to 16 only. */
function samplesFor(letters: readonly string[], count: number): Numbers[] {
	const next = sameNumbers();
	const valueOf = (i: number, place: number) => {
		// Each letter goes through all sizes evenly, in an order of its own.
		const size = (((i * (2 * place + 3)) % count) + next()) / count;
		return (i % 2 === 1 && next() < 0.5 ? -1 : 1) * 10 ** (7 * size - 1.5);
	};
	return Array.from({ length: count }, (_, i) => Object.fromEntries(letters.map((letter, place) => [letter, valueOf(i, place)])));
}

/** Whether the engine finds no gap between the sides of `equation` with `found` in the place of `letter`. It is slow, but it knows complex numbers and every function. */
function holdsInEngine(ce: ComputeEngine, equation: Expr, letter: string, found: Expr, sample: Numbers): boolean {
	const values = Object.fromEntries(Object.entries(sample).map(([name, value]) => [name, ce.number(value)]));
	const gapAt = (x: Expr) => {
		const [left, right] = (isFunction(equation) ? equation.ops : []).map((side) => side.subs({ ...values, [letter]: x }));
		const { re, im } = ce.box(["Subtract", left!, right!]).N();
		return Math.hypot(re, im);
	};
	const at = found.subs(values);
	return gapAt(at) < 1e-9 * gapAt(ce.box(["Add", ["Multiply", 1.5371, at], 1.0837]));
}

/** What one set of values for the other letters tells about a solution: "none" where it is no real number, "outside" where a side of the equation is none with it, and "hidden" where nobody can tell. */
type Outcome = "right" | "wrong" | "outside" | "hidden" | "none";

/** More sets of values than `samples`: nearer and nearer to where one of the `solutions` stops being a real number or passes another one, and then all over. Some solutions hold only in a small range beside such a place, as both of sqrt(x+1) = sqrt(k-x^2) do for a k from 3/4 to 1. */
function* moreSamples(samples: readonly Numbers[], solutions: readonly ((values: Numbers) => Rounded)[]): Generator<Numbers> {
	const letters = Object.keys(samples[0]!);
	for (const work of solutions) {
		const others = solutions.filter((other) => other !== work);
		const isReal = (sample: Numbers) => !Number.isNaN(work(sample).value);
		const isBelow = others.map((other) => (sample: Numbers) => work(sample).value < other(sample).value);
		// Two solutions often meet there. So near to each other, one that never holds looks as right as the other.
		const hasMet = (sample: Numbers) => {
			const { value, error } = work(sample);
			return others.some((other) => Math.abs(value - other(sample).value) < 1000 * (error + other(sample).error));
		};
		for (const isSo of [isReal, ...isBelow]) {
			for (let i = 1; i < samples.length; i++) {
				let [from, to] = [samples[i - 1]!, samples[i]!];
				// Halving it 25 times brings a distance of 300000 down to 0.01.
				for (let j = 0; j < 25 && isSo(from) !== isSo(to); j++) {
					const middle = Object.fromEntries(letters.map((name) => [name, (from[name]! + to[name]!) / 2]));
					if (hasMet(middle)) break;
					yield middle;
					if (isSo(middle) === isSo(from)) from = middle;
					else to = middle;
				}
			}
		}
	}
	yield* samplesFor(letters, 8 * SAMPLES);
}

/** Puts one more letter in the place of each part whose value nobody can tell, as an f(t) or a y'. */
function unknownsAsLetters(ce: ComputeEngine, letter: string): (expr: Expr) => Expr {
	const unknown: string[] = [];
	return (expr) =>
		expr.map((part) => {
			if (!isFunction(part) || part.has(letter) || (part.operatorDefinition !== undefined && part.operator !== "Prime")) return part;
			const typed = JSON.stringify(part.json);
			if (!unknown.includes(typed)) unknown.push(typed);
			return ce.symbol(`unknown_${unknown.indexOf(typed)}`);
		});
}

/** The `solutions` of `typedEquation` for `letter` that hold. Null when one is wrong for some values of the other letters, or when a real one is missing. */
function provenSolutions(ce: ComputeEngine, typedEquation: Expr, letter: string, solutions: readonly Expr[]): Expr[] | null {
	const withLetters = unknownsAsLetters(ce, letter);
	const equation = withLetters(typedEquation);
	// The engine has no fast way for a letter without a type, as a b alone on one side.
	for (const name of equation.unknowns) if (ce.symbol(name).type.isUnknown) ce.declare(name, "real");
	const sides = isFunction(equation) ? equation.ops : [];
	const works = sides.map((side) => inReals(ce, side));
	const roundedGap = (sample: Numbers, x: number, error = ROUNDING * Math.abs(x)): Rounded => {
		const [left, right] = works.map((work) => work({ ...sample, [letter]: x }, { [letter]: error })) as [Rounded, Rounded];
		return { value: left.value - right.value, error: left.error + right.error };
	};
	const letters = equation.unknowns.filter((other) => other !== letter);
	const tried = solutions.map((solution) => {
		const { found, condition } = foundIn(withLetters(solution));
		return { solution, found, condition, work: inReals(ce, found), test: testOf(ce, condition), seen: new Set<Outcome>() };
	});
	type Tried = (typeof tried)[number];
	const outcomeOf = ({ work, test }: Tried, sample: Numbers): Outcome => {
		const { value: x, error } = work(sample);
		const isMeant = test(sample);
		if (Number.isNaN(x) || isMeant === false) return "none";
		if (isMeant === null) return "hidden";
		const at = roundedGap(sample, x, error);
		const isNone = ({ value }: Rounded) => Number.isNaN(value);
		if (isNone(at)) return "outside";
		if (isClear(at)) return "wrong";
		const beside = [-0.001, 0.001].map((part) => roundedGap(sample, x + part * (1 + Math.abs(x))));
		// Where rounding hides the gap beside it as well, this tells nothing.
		if (isZero(at)) return beside.some(isClear) || beside.every(isNone) ? "right" : "hidden";
		// Rounding can make a number of ln(0), but on one side of it there is still none. In a single try, it may as well be the ln of a tiny number.
		return beside.some(isNone) && letters.length > 0 ? "outside" : "hidden";
	};
	const rounds: Map<Tried, Outcome>[] = [];
	const isOneWrong = (sample: Numbers) => {
		const round = new Map(tried.map((one) => [one, outcomeOf(one, sample)]));
		round.forEach((outcome, one) => one.seen.add(outcome));
		rounds.push(round);
		return tried.some(({ seen }) => seen.has("wrong"));
	};
	const isRepeating = REPEATING.some((name) => equation.getSubexpressions(name).some((part) => part.has(letter)));
	const isElsewhere = equation.map((part) => (REPEATING.includes(part.operator) ? ce.symbol("repeating") : part)).has(letter);
	// One full turn shows all there is of sines alone. Further out than 90, more than a turn lies between two numbers of SCANNED.
	const reach = !isRepeating ? Infinity : isElsewhere ? 90 : 7;
	const points = SCANNED.filter((x) => Math.abs(x) < reach);
	const samples = letters.length === 0 ? [{}] : samplesFor(letters, SAMPLES);
	const steps = sides.map(compiled);
	for (const sample of steps.includes(null) ? [] : samples) {
		const values: Numbers = { ...sample };
		const [left, right] = steps.map((step) => (x: number) => {
			values[letter] = x;
			return numberFrom(step, values);
		}) as [(x: number) => number, (x: number) => number];
		if (isOneWrong(sample)) return null;
		// Where a side has no real value at all, no solution can be missing.
		if (![left, right].every((side) => SCANNED.some((x) => !Number.isNaN(side(x))))) continue;
		const found = tried.filter((one) => rounds.at(-1)!.get(one) !== "none").map(({ work }) => work(sample));
		const isFound = (zero: number) =>
			found.some(({ value: x, error }) => {
				const near = isRepeating ? x + 2 * Math.PI * Math.round((zero - x) / (2 * Math.PI)) : x;
				return Math.abs(zero - near) <= Math.max(1e-6 * Math.abs(zero), 1e-9, error) || isZero(roundedGap(sample, (zero + near) / 2));
			});
		if (!zerosOf(points, (x) => left(x) - right(x), (x) => roundedGap(sample, x)).every(isFound)) return null;
	}
	// The |a^2| <= 1 of sqrt(sin(x)) = a lets in a small a below 0 as well, and few samples have one.
	const turned = samples.map((sample) => Object.fromEntries(Object.entries(sample).map(([name, value]) => [name, -value])));
	if (tried.some(({ condition }) => condition !== null) && turned.some(isOneWrong)) return null;
	const kept = () => tried.filter(({ seen }) => seen.has("right") || !seen.has("outside"));
	// Of |a| and -|a| for (x^2-a^2)/(x-a) = 0, one is wrong whatever a is.
	const canHoldTogether = () => {
		const right = kept().filter(({ seen }) => seen.has("right"));
		return right.length === 0 || rounds.some((round) => right.some((one) => round.get(one) === "right") && right.every((one) => ["right", "none"].includes(round.get(one)!)));
	};
	for (const sample of moreSamples(samples, tried.map(({ work }) => work))) {
		if (letters.length === 0 || (kept().length === tried.length && canHoldTogether())) break;
		if (isOneWrong(sample)) return null;
	}
	// A part of the solutions is worse than none, so one is left out only when it is clear that it never holds.
	const areClear = tried.every((one) => kept().includes(one) || !one.seen.has("hidden"));
	// A solution such as 2i is not among the real numbers.
	const holds = kept().every(({ found, seen }) => seen.has("right") || samples.slice(0, 4).every((sample) => holdsInEngine(ce, equation, letter, found, sample)));
	return areClear && canHoldTogether() && holds ? kept().map(({ solution }) => solution) : null;
}

/** Whether `equation` may have solutions for `letter` within one full turn that the engine leaves out, as for cos(3x) = 1. It finds them all where the letter stands in a sine or cosine by itself or in a sum. */
function hasMoreSolutions(equation: Expr, letter: string): boolean {
	return REPEATING.flatMap((name) => equation.getSubexpressions(name)).some((part) => {
		const inside = isFunction(part) ? part.ops[0]! : undefined;
		if (!inside?.has(letter)) return false;
		const terms = isFunction(inside) && inside.operator === "Add" ? inside.ops.filter((term) => term.has(letter)) : [inside];
		const unsigned = (term: Expr) => (isFunction(term) && term.operator === "Negate" ? term.ops[0]! : term);
		return ["Tan", "Cot"].includes(part.operator) || terms.some((term) => sym(unsigned(term)) !== letter);
	});
}

function solve(ce: ComputeEngine, equation: Expr, variable: string | null): CalcAnswer | null {
	if (equation.operator !== "Equal" || equation.getSubexpressions("Integrate").some((integral) => isMisworked(ce, integral, equation, equation))) return null;
	const unknowns = equation.unknowns;
	const v = variable ?? (unknowns.length === 1 ? unknowns[0]! : null);
	if (v === null || !unknowns.includes(v) || hasMoreSolutions(equation, v)) return null;
	const solutions = equation.solve([v]);
	// One letter gives a list of values (a system would give records).
	const list: unknown[] = Array.isArray(solutions) ? [...solutions] : [];
	const values = list.filter(isExpr);
	if (values.length === 0 || values.length !== list.length) return null;
	// For an equation that always holds, the engine gives a new letter as its solution.
	if (values.some((s) => s.unknowns.some((letter) => !unknowns.includes(letter)))) return null;
	const evaluated = values.map((s) => s.evaluate());
	// A decimal such as 3.2*10^434 is too large for a line to write.
	if (!evaluated.every((s) => isFinished(s) && !(isDecimal(s) && !Number.isFinite(s.re)))) return null;
	const kept = provenSolutions(ce, equation, v, evaluated);
	if (kept === null || kept.length === 0) return null;
	const parts = kept.map((s) => `${v}=${solutionLatex(s)}`);
	return { latex: parts.join("\\text{ or }"), plain: null };
}

// QuickJS has neither, and the engine calls both.
if (typeof globalThis.console === "undefined") {
	(globalThis as { console: unknown }).console = { log() {}, warn() {}, error() {}, debug() {}, info() {} };
}
if (typeof globalThis.performance === "undefined") {
	(globalThis as { performance: unknown }).performance = { now: () => Date.now() };
}

/** Numbers between 0 and 1, the same ones for every calculation, so that a line has the same answer every time. */
function sameNumbers(): () => number {
	let last = 1;
	return () => {
		last = (last * 48271) % 2147483647;
		return last / 2147483647;
	};
}

/** The numbers the engine makes the points from at which it tries a solution: every letter falls between 0 and 2.5. At its own points, up to 1000 away, rounding alone often dropped a right solution. Letters below 0 dropped others: the g-th root of a negative number, raised to g again, can be another number. */
function triedPoints(): { random: () => number } {
	const next = sameNumbers();
	return { random: () => 0.5 + next() / 800 };
}

let engine: ComputeEngine | null = null;

/** One calculation as JSON in, its answer as JSON out ("null" for none). */
export function runCalc(payload: string): string {
	const ce = (engine ??= new ComputeEngine());
	ce.effects = { entropy: triedPoints() };
	try {
		return JSON.stringify(inOwnScope(ce, () => calculate(ce, JSON.parse(payload) as Calculation)));
	} catch {
		return "null";
	}
}
