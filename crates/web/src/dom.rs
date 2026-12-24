//! What the converter's handlers read from a page's elements themselves.

use htmd::Node;
use markup5ever_rcdom::NodeData;

pub(crate) fn name_of(node: &Node) -> Option<&str> {
	let NodeData::Element { name, .. } = &node.data else { return None };
	Some(name.local.as_ref())
}

pub(crate) fn attribute(node: &Node, name: &str) -> Option<String> {
	let NodeData::Element { attrs, .. } = &node.data else { return None };
	attrs.borrow().iter().find(|attr| attr.name.local.as_ref() == name).map(|attr| attr.value.to_string())
}

/// The first answer that `look` has for something inside `node`, in the page's order.
pub(crate) fn find_in<T>(node: &Node, look: &dyn Fn(&Node) -> Option<T>) -> Option<T> {
	node.children.borrow().iter().find_map(|child| look(child).or_else(|| find_in(child, look)))
}
