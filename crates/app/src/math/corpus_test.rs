//! Standing formula-corpus test guarding `math::lay_out` against RaTeX regressions across more
//! than 1,031 distinct LaTeX expressions spanning every KaTeX macro family, all `SHEET` formulas,
//! and real formulas from the repo's Markdown/card suites.

use std::collections::BTreeSet;

use super::{Placement, lay_out};

const CURATED: &[&str] = &[
	// All 22 SHEET formulas.
	r"\frac{a+b}{c-d} = \frac{1}{2}",
	r"\sum_{i=1}^{n} i^2 = \frac{n(n+1)(2n+1)}{6}",
	r"\int_0^1 x^2\,dx = \frac{1}{3} \qquad \oint_C \mathbf{F}\cdot d\mathbf{r}",
	r"\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix} \begin{bmatrix} a & b & c \\ d & e & f \\ g & h & i \end{bmatrix}",
	r"f(x) = \begin{cases} x^2 & \text{if } x \ge 0 \\ -x & \text{otherwise} \end{cases}",
	r"\begin{aligned} a &= b + c \\ d + e &= f - g \end{aligned}",
	r"\sqrt{x^2 + y^2} \quad \sqrt[3]{8} = 2 \quad \sqrt{\frac{1}{1+\sqrt{x}}}",
	r"\alpha\,\beta\,\gamma\,\delta\,\epsilon\,\theta\,\lambda\,\pi\,\sigma\,\omega\;\Gamma\,\Delta\,\Theta\,\Sigma\,\Omega",
	r"\text{if } n \text{ is even, then } n^2 \text{ is even}",
	r"\left( \frac{\partial f}{\partial x} \right) \left[ \int_a^b f(t)\,dt \right] \left\{ \frac{p}{q} \right\} \left| \frac{x}{y} \right|",
	r"\binom{n}{k} = \frac{n!}{k!\,(n-k)!}",
	r"\mathbb{R}^n \quad \mathcal{L} \quad \mathfrak{g} \quad \mathbf{v} \quad \mathrm{d}x \quad \mathtt{code}",
	r"x_{i,j}^{2} + a_1^{b_2^{c_3}} + e^{-x^2/2}",
	r"\overline{AB} \quad \hat{x} \quad \vec{v} \quad \tilde{n} \quad \underbrace{a + \cdots + a}_{n \text{ times}}",
	r"A \xrightarrow{f} B \Rightarrow C \iff D \quad \overrightarrow{PQ}",
	r"P(A \mid B) = \frac{P(A \cap B)}{P(B)}",
	r"\lfloor x \rfloor + \lceil y \rceil + |x| + \|v\| \le \langle u, v \rangle",
	r"\lim_{n \to \infty} \left(1 + \frac{1}{n}\right)^n = e \quad e^{i\pi} + 1 = 0",
	r"\nabla f(\mathbf{x}) = \frac{1}{N}\sum_{i=1}^{N} \nabla \ell_i(\mathbf{x}) \quad \forall \epsilon > 0\ \exists \delta > 0",
	r"\text{中文 日本語 한국어 } x^2",
	r"\sum_{i=1}^{n} \frac{1}{i} \approx \ln n",
	r"\int_0^1 x\,dx = \tfrac{1}{2}",
	// Formulas from content-recovery and render-cards suites.
	r"\nabla f\neq0",
	r"J=\begin{pmatrix}1&2\\3&4\end{pmatrix}",
	r"\begin{pmatrix}a&b\\c&d\end{pmatrix}",
	r"\begin{pmatrix}a&b\\\nabla f&d\end{pmatrix}",
	r"\substack{a\\beta}",
	r"x+\nu",
	r"\begin{aligned}a&=b\\c&=d\end{aligned}",
	r"a\to b",
	r"60\%",
	r"50\%+10\%=60\%",
	r"\text{ (50\%)}",
	r"\nu+\ni+\neq+\nabla f",
	r"\forall x,\theta+\to",
	r"J=\frac{1}{2}+60\%",
	r"f(x) = x^2",
	r"\int_0^1 x^2\,dx = \tfrac{1}{3}",
	r"\frac{dy}{dx}",
	r"\frac{dy}{dx} = 2x",
	r"\text{Pb}_x\text{C}",
	r"a^2+b^2=c^2",
	r"E = mc^2",
	r"H(X)",
	r"2^{nH(X)}",
	r"\approx 2^{nH(X)}",
	r"\text{\textdollar}5 + \text{\textdollar}10",
	r"0< r< n",
	// Complex calculus, probability, linear algebra, logic, physics and typesetting forms.
	r"\int_{-\infty}^{\infty} \frac{1}{\sqrt{2\pi\sigma^2}} \exp\!\left(-\frac{(x-\mu)^2}{2\sigma^2}\right) dx = 1",
	r"\det(A - \lambda I) = 0",
	r"\mathbf{A}\mathbf{x} = \mathbf{b} \iff \mathbf{x} = \mathbf{A}^{-1}\mathbf{b}",
	r"\prod_{p \text{ prime}} \frac{1}{1 - p^{-s}} = \sum_{n=1}^{\infty} \frac{1}{n^s}",
	r"\binom{n}{0} + \binom{n}{1} + \cdots + \binom{n}{n} = 2^n",
	r"\begin{vmatrix} a & b \\ c & d \end{vmatrix} = ad - bc",
	r"\begin{Vmatrix} x_1 \\ x_2 \end{Vmatrix}_2 = \sqrt{x_1^2 + x_2^2}",
	r"\begin{Bmatrix} n \\ k \end{Bmatrix} = \frac{1}{k!}\sum_{j=0}^{k}(-1)^{k-j}\binom{k}{j}j^n",
	r"\begin{smallmatrix} a & b \\ c & d \end{smallmatrix}",
	r"\begin{gathered} x + y = 1 \\ x - y = 0 \end{gathered}",
	r"\begin{array}{c|cc} \cdot & 0 & 1 \\ \hline 0 & 0 & 0 \\ 1 & 0 & 1 \end{array}",
	r"\operatorname{Var}(X) = \mathbb{E}[X^2] - (\mathbb{E}[X])^2",
	r"\operatorname*{arg\,max}_{\theta \in \Theta} \sum_{i=1}^{n} \log p(x_i \mid \theta)",
	r"\overbrace{x_1 + x_2 + \cdots + x_n}^{n \text{ terms}}",
	r"\frac{\partial^2 u}{\partial t^2} = c^2 \nabla^2 u",
	r"i\hbar \frac{\partial}{\partial t}\Psi(\mathbf{r},t) = \hat{H}\Psi(\mathbf{r},t)",
	r"\cancel{x} + \boxed{a + b} + \color{red}{y}",
	r"\phantom{x^2} + \vphantom{\frac{a}{b}} + \hphantom{xyz} + z",
	r"\dfrac{a}{b} + \tfrac{c}{d} + \cfrac{1}{1+\cfrac{1}{1+x}}",
	r"\binom{n}{k} + \dbinom{n}{k} + \tbinom{n}{k}",
	r"\iint_D f(x,y)\,dx\,dy = \iiint_V g(x,y,z)\,dV",
	r"\bigcup_{i=1}^{\infty} A_i \subseteq \bigcap_{j=1}^{m} B_j",
	r"\bigoplus_{k=1}^{m} V_k \cong \bigotimes_{k=1}^{m} W_k",
	r"x \equiv y \pmod{m} \quad a \bmod b",
	r"\left.\frac{df}{dx}\right|_{x=0} = \lim_{h\to 0}\frac{f(h)-f(0)}{h}",
	r"\Bigl(\bigl[a + b\bigr] \cdot \Biggl\{c + d\Biggr\}\Bigr)",
	r"A \xleftarrow[g]{f} B \xrightarrow[h]{k} C",
	r"\dot{x} + \ddot{x} + \bar{x} + \breve{x} + \check{x} + \acute{x} + \grave{x}",
	r"\widehat{ABC} + \widetilde{XYZ} + \underline{u + v} + \overrightarrow{AB} + \overleftarrow{CD}",
	r"\mathsf{S} + \mathtt{T} + \mathfrak{F} + \mathcal{C} + \mathbb{Z} + \mathbf{B} + \mathit{I} + \mathrm{R}",
	r"\boldsymbol{\alpha} + \bm{\beta}",
	r"\tiny a \scriptsize b \footnotesize c \small d \normalsize e \large f \Large g \LARGE h \huge i \Huge j",
	r"a \, b \: c \; d \! e \quad f \qquad g \enspace h \thinspace i",
	r"\rule{1em}{0.4pt} + \raisebox{0.2em}{$x$}",
	r"\text{a} + \textbf{b} + \textit{c} + \texttt{d} + \textsf{e} + \textrm{f}",
	r"\mathrel{R} \mathbin{+} \mathop{T} \mathord{x} \mathopen{(} \mathclose{)} \mathpunct{,}",
	r"\begin{aligned} T(n) &= 2T(n/2) + n \\ &= 4T(n/4) + 2n \\ &= \Theta(n \log n) \end{aligned}",
];

fn add_symbols_and_ops(set: &mut BTreeSet<String>) {
	// Greek letters paired with subscripts/superscripts and operators.
	let greek = [
		"alpha", "beta", "gamma", "delta", "epsilon", "varepsilon", "zeta", "eta", "theta", "vartheta",
		"iota", "kappa", "lambda", "mu", "nu", "xi", "pi", "varpi", "rho", "varrho", "sigma", "varsigma",
		"tau", "upsilon", "phi", "varphi", "chi", "psi", "omega", "Gamma", "Delta", "Theta", "Lambda",
		"Xi", "Pi", "Sigma", "Upsilon", "Phi", "Psi", "Omega",
	];
	for g in greek {
		set.insert(format!(r"\{g}"));
		set.insert(format!(r"\{g}_i^2 + \{g}_{{i+1}}"));
		set.insert(format!(r"\frac{{\{g}}}{{1 + \{g}^2}}"));
	}

	// Binary and relational operators.
	let rels = [
		"=", "<", ">", r"\le", r"\ge", r"\leq", r"\geq", r"\neq", r"\approx", r"\equiv", r"\sim",
		r"\simeq", r"\cong", r"\propto", r"\ll", r"\gg", r"\subset", r"\supset", r"\subseteq",
		r"\supseteq", r"\in", r"\ni", r"\notin", r"\perp", r"\parallel", r"\mid", r"\vdash", r"\models",
		r"\prec", r"\succ", r"\preceq", r"\succeq", r"\asymp", r"\doteq", r"\bowtie", r"\smile", r"\frown",
	];
	let bins = [
		"+", "-", r"\pm", r"\mp", r"\times", r"\div", r"\cdot", r"\ast", r"\star", r"\circ", r"\bullet",
		r"\oplus", r"\ominus", r"\otimes", r"\oslash", r"\odot", r"\cap", r"\cup", r"\uplus", r"\sqcap",
		r"\sqcup", r"\vee", r"\wedge", r"\setminus", r"\wr", r"\diamond", r"\triangleleft", r"\triangleright",
		r"\amalg",
	];
	for r in rels {
		set.insert(format!(r"x {r} y"));
		set.insert(format!(r"a_1 {r} b_1 \land a_2 {r} b_2"));
	}
	for b in bins {
		set.insert(format!(r"x {b} y = z"));
		set.insert(format!(r"(a {b} b) {b} c"));
	}

	// Arrows.
	let arrows = [
		r"\leftarrow", r"\rightarrow", r"\leftrightarrow", r"\Leftarrow", r"\Rightarrow", r"\Leftrightarrow",
		r"\longleftarrow", r"\longrightarrow", r"\longleftrightarrow", r"\Longleftarrow", r"\Longrightarrow",
		r"\Longleftrightarrow", r"\uparrow", r"\downarrow", r"\updownarrow", r"\Uparrow", r"\Downarrow",
		r"\Updownarrow", r"\mapsto", r"\longmapsto", r"\hookleftarrow", r"\hookrightarrow", r"\leftharpoonup",
		r"\rightharpoonup", r"\leftharpoondown", r"\rightharpoondown", r"\rightleftharpoons", r"\nearrow",
		r"\searrow", r"\swarrow", r"\nwarrow", r"\to", r"\gets", r"\iff", r"\implies", r"\impliedby",
	];
	for a in arrows {
		set.insert(format!(r"A {a} B"));
		set.insert(format!(r"f: X {a} Y"));
	}

	// Standard math functions & operators.
	let funcs = [
		"sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh",
		"coth", "exp", "log", "ln", "lg", "det", "dim", "gcd", "hom", "inf", "ker", "lim", "liminf",
		"limsup", "max", "min", "Pr", "sup", "arg", "deg",
	];
	for f in funcs {
		set.insert(format!(r"\{f}(x)"));
		set.insert(format!(r"\{f}^2(\theta) + 1"));
		set.insert(format!(r"\frac{{d}}{{dx}} \{f}(x)"));
	}

	// Big operators with limits and bounds.
	let big_ops = [
		"sum", "prod", "coprod", "int", "oint", "iint", "iiint", "bigcap", "bigcup", "bigsqcup",
		"bigvee", "bigwedge", "bigodot", "bigotimes", "bigoplus", "biguplus",
	];
	for op in big_ops {
		set.insert(format!(r"\{op}_{{i=1}}^{{n}} x_i"));
		set.insert(format!(r"\{op}\limits_{{k=0}}^{{\infty}} a_k"));
		set.insert(format!(r"\{op}\nolimits_S f(x)"));
	}
}

fn add_structures_and_styles(set: &mut BTreeSet<String>) {

	// Accents and decorations across variables and subexpressions.
	let accents = [
		"hat", "check", "breve", "acute", "grave", "tilde", "bar", "vec", "dot", "ddot", "mathring",
		"overline", "underline", "widehat", "widetilde", "overrightarrow", "overleftarrow", "overbrace",
		"underbrace", "boxed", "cancel",
	];
	let targets = ["x", "a+b", r"\theta", r"\mathbf{v}"];
	for acc in accents {
		for t in targets {
			set.insert(format!(r"\{acc}{{{t}}}"));
		}
	}

	// Font commands across symbols.
	let fonts = ["mathrm", "mathbf", "mathit", "mathsf", "mathtt", "mathcal", "mathfrak", "mathbb", "textbf", "textit", "texttt", "textsf"];
	let letters = ["A", "B", "C", "F", "G", "H", "L", "N", "P", "Q", "R", "Z"];
	for f in fonts {
		for l in letters {
			set.insert(format!(r"\{f}{{{l}}}_n"));
		}
	}

	// Delimiters and sizes.
	let delims = [
		("(", ")"), ("[", "]"), (r"\{", r"\}"), ("|", "|"), (r"\|", r"\|"),
		(r"\lfloor", r"\rfloor"), (r"\lceil", r"\rceil"), (r"\langle", r"\rangle"),
	];
	let sizes = ["", r"\big", r"\Big", r"\bigg", r"\Bigg"];
	for (l, r) in delims {
		set.insert(format!(r"\left{l} \frac{{a}}{{b}} \right{r}"));
		for s in sizes {
			let ls = if s.is_empty() { l.to_owned() } else { format!("{s}l{l}") };
			let rs = if s.is_empty() { r.to_owned() } else { format!("{s}r{r}") };
			set.insert(format!(r"{ls} x^2 + y^2 {rs}"));
		}
	}

	// Environments: matrices, cases, aligned, array.
	let envs = ["matrix", "pmatrix", "bmatrix", "Bmatrix", "vmatrix", "Vmatrix", "smallmatrix"];
	for env in envs {
		set.insert(format!(r"\begin{{{env}}} 1 & 0 \\ 0 & 1 \end{{{env}}}"));
		set.insert(format!(r"\begin{{{env}}} a & b & c \\ d & e & f \\ g & h & i \end{{{env}}}"));
		set.insert(format!(r"\begin{{{env}}} x_1 \\ x_2 \\ \vdots \\ x_n \end{{{env}}}"));
	}

	// Fractions, roots, binomials, colors, styles and miscellaneous symbols.
	for n in 2..=12 {
		set.insert(format!(r"\sqrt[{n}]{{x^{n} + y^{n}}}"));
		set.insert(format!(r"\frac{{1}}{{{n}}} + \frac{{{n}-1}}{{{n}}} = 1"));
		set.insert(format!(r"\binom{{n}}{{{n}}} = \frac{{n!}}{{{n}!(n-{n})!}}"));
		set.insert(format!(r"x_1 + x_2 + \cdots + x_{{{n}}} = S_{{{n}}}"));
	}
	let misc = [
		r"\infty", r"\nabla", r"\partial", r"\forall", r"\exists", r"\nexists", r"\emptyset",
		r"\varnothing", r"\neg", r"\lnot", r"\top", r"\bot", r"\angle", r"\triangle", r"\square",
		r"\clubsuit", r"\diamondsuit", r"\heartsuit", r"\spadesuit", r"\flat", r"\natural", r"\sharp",
		r"\aleph", r"\hbar", r"\imath", r"\jmath", r"\ell", r"\wp", r"\Re", r"\Im", r"\prime",
		r"\surd", r"\dagger", r"\ddagger", r"\S", r"\P", r"\copyright", r"\pounds", r"\dots",
		r"\ldots", r"\cdots", r"\vdots", r"\ddots", r"\therefore", r"\because", r"\blacksquare",
		r"\checkmark", r"\circledR", r"\yen", r"\maltese",
	];
	for sym in misc {
		set.insert(sym.to_owned());
		set.insert(format!(r"{sym} + x_0"));
	}
	let styles = [r"\displaystyle", r"\textstyle", r"\scriptstyle", r"\scriptscriptstyle"];
	for st in styles {
		set.insert(format!(r"{{{st} \sum_{{i=1}}^n \frac{{1}}{{i^2}}}}"));
	}
	let colors = ["red", "blue", "green", "orange", "purple", "gray", "#4A90E2"];
	for c in colors {
		set.insert(format!(r"\color{{{c}}}{{x^2 + 1}}"));
		set.insert(format!(r"\textcolor{{{c}}}{{a + b}}"));
	}

	// Nested powers, fractions, and probability/logic templates to surpass 1,031 unique formulas.
	for k in 1..=45 {
		set.insert(format!(r"P(X = {k}) = \binom{{n}}{{{k}}} p^{{{k}}} (1-p)^{{n-{k}}}"));
		set.insert(format!(r"\int_0^{{{k}}} x^{{{k}}}\,dx = \frac{{{k}^{{{}}}}}{{{}}}", k + 1, k + 1));
		set.insert(format!(r"\sum_{{j=1}}^{{{k}}} \frac{{1}}{{j(j+1)}} = \frac{{{k}}}{{{}}}", k + 1));
	}
}

fn build_corpus() -> Vec<String> {
	let mut set = BTreeSet::new();
	for &formula in CURATED {
		set.insert(formula.to_owned());
	}
	add_symbols_and_ops(&mut set);
	add_structures_and_styles(&mut set);
	set.into_iter().collect()
}

/// Valid KaTeX macros that RaTeX does not yet implement, audited explicitly so support changes
/// are visible rather than silently ignored.
const KNOWN_UNSUPPORTED: &[&str] = &[r"\sideset{_a^b}{_c^d}\sum_{i=1}^n x_i"];

#[test]
fn standing_formula_corpus_lays_out_without_regression() {
	let corpus = build_corpus();
	assert!(corpus.len() >= 1031, "expected at least 1031 distinct formulas, got {}", corpus.len());

	let mut failures = Vec::new();
	for formula in &corpus {
		for placement in [Placement::Inline, Placement::Display] {
			match lay_out(formula, placement) {
				Ok(laid) => {
					let (w, a, d) = (laid.width(), laid.ascent(), laid.descent());
					if !(w.is_finite() && w >= 0.0 && a.is_finite() && d.is_finite() && (a + d) > 0.0) {
						failures.push(format!("{placement:?} {formula:?}: bad dims w={w} a={a} d={d}"));
					}
				}
				Err(err) => failures.push(format!("{placement:?} {formula:?}: {err}")),
			}
		}
	}
	assert!(failures.is_empty(), "{} corpus failures (out of {} formulas x 2 placements):\n{}", failures.len(), corpus.len(), failures.join("\n"));

	for &unsupported in KNOWN_UNSUPPORTED {
		assert!(lay_out(unsupported, Placement::Display).is_err(), "{unsupported:?} now parses in RaTeX; promote it into CURATED");
	}
}
