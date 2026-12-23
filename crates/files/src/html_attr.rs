//! The attributes of an HTML or XML tag.

use std::sync::LazyLock;

use gs_base::entities::decode_html;
use gs_base::re::Re;

static ATTR: LazyLock<Re> = LazyLock::new(|| Re::new(r#"([\w:.-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')"#, "g"));

/// An attribute's value in a tag, entities decoded.
pub(crate) fn attr(tag: &str, name: &str) -> Option<String> {
	let m = ATTR.captures_iter(tag).into_iter().find(|m| m.get(1).as_deref() == Some(name))?;
	m.get(2).or_else(|| m.get(3)).map(|value| decode_html(&value))
}
