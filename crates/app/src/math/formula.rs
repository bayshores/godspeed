//! A formula as an element: a box of the formula's own size, painted in the size and color of the
//! text around it. Inline formulas wider than their column scale down to a readable floor and keep
//! an accurate baseline, scrolling horizontally if even the floor exceeds the column.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, Hsla, Pixels, Stateful, TestSupportExt as _, Window, canvas, div, size};

use super::Laid;
use super::paint::paint;

/// KaTeX sets math 1.21 times the size of its text, so that its letters stand as tall as the text's.
pub(crate) const MATH_SCALE: f32 = 1.21;
/// Smallest scale factor an overly wide inline formula shrinks to before scrolling horizontally.
const MIN_INLINE_SCALE: f32 = 0.65;

#[derive(IntoElement)]
pub(crate) struct Formula {
	laid: Laid,
	em: Pixels,
	color: Hsla,
	/// Optional column cap for inline formulas that stay wider than the column even at the floor.
	clip_width: Option<(u64, usize, Pixels)>,
}

impl Formula {
	/// `laid`, drawn beside text of `text_size` in `color`. The caller passes the text's color, since
	/// a view such as the Markdown one colors its text runs without setting the window's text style.
	pub(crate) fn new(laid: Laid, text_size: Pixels, color: Hsla) -> Self {
		Self { laid, em: text_size * MATH_SCALE, color, clip_width: None }
	}

	/// `laid`, sized to fit inside `max_width`: scales `em` smoothly down to `MIN_INLINE_SCALE`
	/// while keeping its baseline accurate, and clips inside a horizontal scroll box if still wider.
	pub(crate) fn fitting(laid: Laid, text_size: Pixels, max_width: Pixels, color: Hsla, owner: u64, place: usize) -> Self {
		let base_em = text_size * MATH_SCALE;
		let natural = base_em * laid.width();
		if max_width <= Pixels::ZERO || natural <= max_width {
			return Self { laid, em: base_em, color, clip_width: None };
		}
		let ratio = f32::from(max_width) / f32::from(natural);
		let scale = ratio.clamp(MIN_INLINE_SCALE, 1.0);
		let em = base_em * scale;
		let clip_width = (em * laid.width() > max_width).then_some((owner, place, max_width));
		Self { laid, em, color, clip_width }
	}

	/// Whole-pixel height of the formula box. Rounding up keeps a zero-depth formula's measured
	/// height at or above its baseline, so the text view never rejects it back to raw LaTeX.
	pub(crate) fn box_height(&self) -> Pixels {
		(self.em * (self.laid.ascent().max(0.) + self.laid.descent().max(0.))).ceil().max(gpui_kit::px(1.))
	}

	/// From the top of the formula's box to its baseline, guaranteed within `0..=box_height()`.
	pub(crate) fn baseline(&self) -> Pixels {
		(self.em * self.laid.ascent().max(0.)).min(self.box_height())
	}
}

impl RenderOnce for Formula {
	fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
		let height = self.box_height();
		let Self { laid, em, color, clip_width } = self;
		let area = size((em * laid.width()).ceil().max(gpui_kit::px(1.)), height);
		// A text to the layout rules, so a formula drawn wider than the box it sits in is caught.
		let drawn = div().id("txt:math").flex_none().w(area.width).h(area.height).test_support().child(
			canvas(
				|_, _, _| {},
				move |bounds, (), window, cx| paint(&laid, bounds.origin, em, color, window, cx),
			)
			.size_full(),
		);
		match clip_width {
			Some((owner, place, max_width)) => sideways(&format!("math-{owner}-{place}")).flex_none().w(max_width).h(area.height).child(drawn).test_support().into_any_element(),
			None => drawn.into_any_element(),
		}
	}
}

/// A box a wide formula scrolls sideways in, named by `name`. An up-and-down swipe over it is the
/// page's.
pub(crate) fn sideways(name: &str) -> Stateful<Div> {
	div().id(ElementId::Name(format!("reg:sideways:{name}").into())).min_w_0().overflow_x_scroll().restrict_scroll_to_axis()
}

/// A formula in its own size on a line of its own, which it scrolls along when it is wider.
pub(crate) fn on_its_own_line(name: &str, formula: Formula) -> AnyElement {
	// Its direct child: a box scrolls only as far as those reach.
	sideways(name).child(formula).test_support().into_any_element()
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use gpui_kit::component::ActiveTheme as _;
	use gpui_kit::component::v_flex;
	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{Context, px};

	use super::*;
	use crate::headless;
	use crate::math::{Placement, lay_out};

	/// About twenty formulas that between them use each kind of thing KaTeX draws.
	const SHEET: [(&str, Placement); 22] = [
		(r"\frac{a+b}{c-d} = \frac{1}{2}", Placement::Display),
		(r"\sum_{i=1}^{n} i^2 = \frac{n(n+1)(2n+1)}{6}", Placement::Display),
		(r"\int_0^1 x^2\,dx = \frac{1}{3} \qquad \oint_C \mathbf{F}\cdot d\mathbf{r}", Placement::Display),
		(r"\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix} \begin{bmatrix} a & b & c \\ d & e & f \\ g & h & i \end{bmatrix}", Placement::Display),
		(r"f(x) = \begin{cases} x^2 & \text{if } x \ge 0 \\ -x & \text{otherwise} \end{cases}", Placement::Display),
		(r"\begin{aligned} a &= b + c \\ d + e &= f - g \end{aligned}", Placement::Display),
		(r"\sqrt{x^2 + y^2} \quad \sqrt[3]{8} = 2 \quad \sqrt{\frac{1}{1+\sqrt{x}}}", Placement::Display),
		(r"\alpha\,\beta\,\gamma\,\delta\,\epsilon\,\theta\,\lambda\,\pi\,\sigma\,\omega\;\Gamma\,\Delta\,\Theta\,\Sigma\,\Omega", Placement::Display),
		(r"\text{if } n \text{ is even, then } n^2 \text{ is even}", Placement::Display),
		(r"\left( \frac{\partial f}{\partial x} \right) \left[ \int_a^b f(t)\,dt \right] \left\{ \frac{p}{q} \right\} \left| \frac{x}{y} \right|", Placement::Display),
		(r"\binom{n}{k} = \frac{n!}{k!\,(n-k)!}", Placement::Display),
		(r"\mathbb{R}^n \quad \mathcal{L} \quad \mathfrak{g} \quad \mathbf{v} \quad \mathrm{d}x \quad \mathtt{code}", Placement::Display),
		(r"x_{i,j}^{2} + a_1^{b_2^{c_3}} + e^{-x^2/2}", Placement::Display),
		(r"\overline{AB} \quad \hat{x} \quad \vec{v} \quad \tilde{n} \quad \underbrace{a + \cdots + a}_{n \text{ times}}", Placement::Display),
		(r"A \xrightarrow{f} B \Rightarrow C \iff D \quad \overrightarrow{PQ}", Placement::Display),
		(r"P(A \mid B) = \frac{P(A \cap B)}{P(B)}", Placement::Display),
		(r"\lfloor x \rfloor + \lceil y \rceil + |x| + \|v\| \le \langle u, v \rangle", Placement::Display),
		(r"\lim_{n \to \infty} \left(1 + \frac{1}{n}\right)^n = e \quad e^{i\pi} + 1 = 0", Placement::Display),
		(r"\nabla f(\mathbf{x}) = \frac{1}{N}\sum_{i=1}^{N} \nabla \ell_i(\mathbf{x}) \quad \forall \epsilon > 0\ \exists \delta > 0", Placement::Display),
		(r"\text{中文 日本語 한국어 } x^2", Placement::Display),
		(r"\sum_{i=1}^{n} \frac{1}{i} \approx \ln n", Placement::Inline),
		(r"\int_0^1 x\,dx = \tfrac{1}{2}", Placement::Inline),
	];

	struct Sheet(Vec<Laid>);

	impl Render for Sheet {
		fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			v_flex().size_full().p_4().gap_3().bg(cx.theme().background).text_color(cx.theme().foreground).children(
				self.0.iter().enumerate().map(|(row, laid)| {
					div().id(("formula", row)).test_support().child(Formula::new(laid.clone(), px(16.), cx.theme().foreground))
				}),
			)
		}
	}

	#[test]
	fn every_formula_on_the_sheet_paints_ink_inside_its_own_box() {
		let mut cx = headless::context();
		let sheet: Vec<Laid> = SHEET.iter().map(|(latex, placement)| lay_out(latex, *placement).unwrap()).collect();
		let (window, _) = headless::open(&mut cx, size(px(900.), px(1500.)), |_, cx| cx.new(|_| Sheet(sheet)));
		let boxes: Vec<_> = cx
			.update_window(window, |_, window, cx| {
				window.render_frame(cx);
				(0..SHEET.len()).map(|row| window.find(("formula", row)).bounds()).collect()
			})
			.unwrap();
		let picture = headless::picture(&mut cx, window, "formulas");
		for (row, bounds) in boxes.iter().enumerate() {
			assert!(headless::ink_in(&picture, *bounds) > 0, "formula {row} ({}) drew nothing", SHEET[row].0);
		}
	}
}
