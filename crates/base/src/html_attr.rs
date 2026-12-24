//! The attributes of an HTML or XML tag.

use std::sync::LazyLock;

use crate::entities::decode_html;
use crate::re::Re;

static ATTR: LazyLock<Re> = LazyLock::new(|| Re::new(r#"([\w:.-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')"#, "g"));

/// An attribute's value in a tag, entities decoded.
pub fn attr(tag: &str, name: &str) -> Option<String> {
	let m = ATTR.captures_iter(tag).into_iter().find(|m| m.get(1).as_deref() == Some(name))?;
	m.get(2).or_else(|| m.get(3)).map(|value| decode_html(&value))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn attributes_match_by_their_whole_name() {
		let tag = r#"<item xml:id="x" data-id="y" id='b' media-type="application/xhtml+xml"/>"#;
		assert_eq!((attr(tag, "id").as_deref(), attr(tag, "media-type").as_deref(), attr(tag, "href")), (Some("b"), Some("application/xhtml+xml"), None));
	}
}
