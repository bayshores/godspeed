/**
 * The source of `calc_bundle.js.gz`, the script `calc_engine.rs` runs in QuickJS. Works out a
 * writing box's calculation with the Compute Engine: a value (exact when it can be, with its
 * decimal), a simplified or expanded expression, a derivative or integral, or an equation's
 * solutions. Null whenever the answer isn't certain or adds nothing.
 *
 * After changing this file or the engine's version, run `node scripts/build-calc-bundle.mjs`.
 */
import { ComputeEngine, isFunction, isNumber, sym, type Expression as Expr } from "@cortex-js/compute-engine";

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

/** Values an equation's other letters get, in turn, to try a solution. One may hold only for some: that of sqrt(x) = -a does for an a below 0, that of sqrt(x+a)+sqrt(x) = 2 for one up to 4, and that of sqrt(x+a)+sqrt(x) = b for a b not much smaller than a. */
const SAMPLES = [[1.4142, 2.7319, 0.6173, 3.2393], [3.7319, 2.2393, 1.3171, 0.4142], [7.3142, 5.9319, 8.6173, 6.2393], [-1.4142, -2.7319, -0.6173, -3.2393], [9.2173, 0.3141, 7.6173, 0.5393], [0.3141, 9.2173, 0.5393, 7.6173]];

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

/** Whether the logarithm `log` has nothing or less to take once `values` are in it. */
function takesNothing(log: Expr, values: Record<string, Expr>): boolean {
	const inside = isFunction(log) ? log.ops[0]!.subs(values).N() : undefined;
	return inside?.im === 0 && inside.re <= 0;
}

const logarithmsIn = (equation: Expr): readonly Expr[] => ["Ln", "Log"].flatMap((name) => equation.getSubexpressions(name));

/** The numbers of `sample` for the letters of `equation` other than `letter`. */
function sampleValues(ce: ComputeEngine, equation: Expr, letter: string, sample: readonly number[]): Record<string, Expr> {
	const others = equation.unknowns.filter((other) => other !== letter);
	return Object.fromEntries(others.map((other, i) => [other, ce.number(sample[i % sample.length]! + (i >= sample.length ? i : 0))]));
}

/** Whether `solution` for `letter` leaves a logarithm of `equation` with nothing or less to take, where it has no value. */
function breaksALogarithm(equation: Expr, letter: string, solution: Expr): boolean {
	const { found } = foundIn(solution);
	return logarithmsIn(equation).some((log) => takesNothing(log, { [letter]: found }));
}

/** Whether the two sides of `equation` differ with `solution` in the place of `letter`, for any of the values the other letters get. They do for the x=6 the engine gives for (x+1)*sqrt(x-2) = 4. */
function isMissolved(ce: ComputeEngine, equation: Expr, letter: string, solution: Expr): boolean {
	const { found, condition } = foundIn(solution);
	const samples = SAMPLES.map((sample) => sampleValues(ce, equation, letter, sample));
	// The equation says nothing where the ln(a) in it has no value.
	const usable = samples.filter((values) => !logarithmsIn(equation).some((log) => !log.has(letter) && takesNothing(log, values)));
	const fits = (usable.length > 0 ? usable : samples).flatMap((values) => {
		if (condition && sym(condition.subs(values).evaluate()) === "False") return [];
		const at = found.subs(values).N();
		const sidesAt = (value: Expr) => (isFunction(equation) ? equation.ops : []).map((side) => side.subs({ ...values, [letter]: value }).N());
		const gapOf = ([left, right]: readonly Expr[]) => Math.hypot(left!.re - right!.re, left!.im - right!.im);
		const sides = sidesAt(at);
		const gap = gapOf(sides);
		if (!Number.isFinite(gap)) return [];
		// Rounding alone leaves a gap, one no wider than a hair's move of the letter makes.
		const moved = gapOf(sidesAt(at.isSame(0) ? ce.number(1e-6) : ce.box(["Multiply", at, 1.000001]).N()));
		return [gap <= Math.abs(moved - gap) || gap <= 1e-9 * Math.max(...sides.map((side) => Math.hypot(side.re, side.im)))];
	});
	return fits.includes(false);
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

/** Whether an absolute value in `equation` gives it a solution that is not among those `found`, as for |2^x-5| = 3, where the engine only finds x=3. Each sign of what is inside is solved by itself. A complex number is not missed, but a solution with another letter in it that is complex for the values tried may be real for others. One written another way (m+2s beside m-2|s| and m+2|s|) comes to the same as one that was found. */
function missesASign(ce: ComputeEngine, equation: Expr, letter: string, found: readonly Expr[]): boolean {
	const size = equation.getSubexpressions("Abs").find((part) => part.has(letter));
	if (!size || !isFunction(size)) return false;
	const isAmongFound = (solution: Expr) => SAMPLES.every((sample) => {
		const values = sampleValues(ce, equation, letter, sample);
		const missed = foundIn(solution).found;
		const at = missed.subs(values).N();
		return (at.im !== 0 && missed.unknowns.length === 0) || found.some((other) => {
			const { re, im } = foundIn(other).found.subs(values).N();
			return Math.hypot(re - at.re, im) <= 1e-9 * Math.max(1, Math.abs(at.re));
		});
	});
	return [size.ops[0]!, size.ops[0]!.neg()].some((inside) => {
		const solutions = equation.map((part) => (part.isSame(size) ? inside : part)).solve([letter]);
		const values: unknown[] = Array.isArray(solutions) ? [...solutions] : [];
		return values.filter(isExpr).some((s) => !isMissolved(ce, equation, letter, s) && !isAmongFound(s));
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
	// The engine sets the insides of ln(3x-2) = ln(2x-3) equal, whatever they come to.
	const kept = values.filter((s) => !breaksALogarithm(equation, v, s)).map((s) => s.evaluate());
	if (kept.length === 0 || !kept.every(isFinished) || kept.some((s) => isMissolved(ce, equation, v, s)) || missesASign(ce, equation, v, kept)) return null;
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

/** The numbers the engine picks the points from at which it tries a solution: the same ones for every calculation, and close to 0. At its own points, up to 1000 away, rounding alone often dropped a right solution, so a line had an answer now and none a moment later. */
function triedPoints(): { random: () => number } {
	let last = 1;
	const random = () => {
		last = (last * 48271) % 2147483647;
		return 0.5 + (last / 2147483647 - 0.5) / 200;
	};
	return { random };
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
