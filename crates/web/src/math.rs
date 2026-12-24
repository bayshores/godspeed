//! A formula on a web page (MathML): the TeX it was made from, which most pages keep beside it, or
//! its text with fractions, powers and roots marked.

use gs_base::mathml::Formula;
use gs_base::re::collapse_spaces;
use gs_base::text::trim;
use htmd::element_handler::{HandlerResult, Handlers};
use htmd::{Element, Node};
use markup5ever_rcdom::NodeData;

use crate::dom::{attribute, find_in, name_of};

pub(crate) fn math(_: &dyn Handlers, element: Element) -> Option<HandlerResult> {
	if let Some(tex) = tex_of(element.node) {
		let sign = if attribute(element.node, "display").as_deref() == Some("block") { "$$" } else { "$" };
		return Some(format!("{sign}{tex}{sign}").into());
	}
	let mut formula = Formula::default();
	read(element.node, &mut formula);
	let text = trim(&collapse_spaces(&formula.finish())).to_owned();
	let named = || attribute(element.node, "alttext").map(|words| trim(&words).to_owned());
	Some(if text.is_empty() { named().unwrap_or_default() } else { text }.into())
}

fn tex_of(math: &Node) -> Option<String> {
	let written = |tex: String| Some(trim(&tex).to_owned()).filter(|tex| !tex.is_empty());
	let is_tex = |node: &Node| name_of(node) == Some("annotation") && attribute(node, "encoding").as_deref() == Some("application/x-tex");
	let annotation = find_in(math, &|node| if is_tex(node) { written(text_of(node)) } else { None });
	// Without a sign of TeX it can be words for a reader who cannot see the formula, and the formula says as much.
	annotation.or_else(|| written(attribute(math, "alttext")?).filter(|tex| tex.contains(['\\', '^', '_', '{'])))
}

fn text_of(node: &Node) -> String {
	let text = |child: &Node| if let NodeData::Text { contents } = &child.data { contents.borrow().to_string() } else { String::new() };
	node.children.borrow().iter().map(|child| text(child)).collect()
}

/// Hands an element to `formula` tag by tag. A note on the formula, such as its source in another
/// form, is no part of it.
fn read(node: &Node, formula: &mut Formula) {
	let NodeData::Element { attrs, .. } = &node.data else {
		if let NodeData::Text { contents } = &node.data {
			formula.push(&contents.borrow());
		}
		return;
	};
	let name = name_of(node).unwrap_or_default();
	if matches!(name, "annotation" | "annotation-xml") {
		return;
	}
	let set = |value: &str| value.replace('&', "&amp;").replace('"', "&quot;");
	let settings: String = attrs.borrow().iter().map(|attr| format!(" {}=\"{}\"", attr.name.local, set(&attr.value))).collect();
	formula.tag(name, &format!("{name}{settings}"));
	for child in node.children.borrow().iter() {
		read(child, formula);
	}
	formula.tag(name, &format!("/{name}"));
}
