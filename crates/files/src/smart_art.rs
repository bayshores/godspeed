//! The words of a SmartArt diagram. PowerPoint and Word keep them in a part of its own: a list of
//! points in the order they were made, and the connections that say which point stands under which.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::LazyLock;

use gs_base::html_attr::attr;
use gs_base::re::Re;

static POINT: LazyLock<Re> = LazyLock::new(|| Re::new(r"<dgm:pt\b([^>]*[^\/>])>([\s\S]*?)<\/dgm:pt>", "g"));
static CONNECTION: LazyLock<Re> = LazyLock::new(|| Re::new(r"<dgm:cxn\b[^>]*>", "g"));

struct Point {
	id: String,
	kind: String,
	xml: String,
}

/// The ids of the points right under each point, in the order the diagram shows them.
fn points_under(data: &str) -> HashMap<String, Vec<(u32, String)>> {
	let mut under: HashMap<String, Vec<(u32, String)>> = HashMap::new();
	for m in CONNECTION.captures_iter(data) {
		let tag = m.as_string();
		// The other kinds tie a point to the shapes that draw it.
		if attr(&tag, "type").is_some_and(|kind| kind != "parOf") {
			continue;
		}
		let (Some(from), Some(to)) = (attr(&tag, "srcId"), attr(&tag, "destId")) else { continue };
		let place = attr(&tag, "srcOrd").and_then(|place| place.parse().ok()).unwrap_or_default();
		under.entry(from).or_default().push((place, to));
	}
	for points in under.values_mut() {
		points.sort_by_key(|(place, _)| *place);
	}
	under
}

/// The XML of each point that can hold the author's words, in the order the diagram shows them.
/// `data` is the diagram's data part.
pub(crate) fn shown_points(data: &str) -> Vec<String> {
	let mut points: Vec<Point> = POINT
		.captures_iter(data)
		.iter()
		.filter_map(|m| {
			let tag = m.get(1)?;
			Some(Point { id: attr(&tag, "modelId")?, kind: attr(&tag, "type").unwrap_or_default(), xml: m.get(2)? })
		})
		.collect();
	let under = points_under(data);
	let mut places: HashMap<String, usize> = HashMap::new();
	let mut waiting: Vec<String> = points.iter().filter(|point| point.kind == "doc").map(|point| point.id.clone()).collect();
	while let Some(id) = waiting.pop() {
		let next = places.len();
		let Entry::Vacant(place) = places.entry(id.clone()) else { continue };
		place.insert(next);
		waiting.extend(under.get(&id).into_iter().flatten().rev().map(|(_, id)| id.clone()));
	}
	points.retain(|point| !matches!(point.kind.as_str(), "pres" | "parTrans" | "sibTrans"));
	// A point that no connection leads to comes last, in the order of the list.
	points.sort_by_key(|point| places.get(&point.id).copied().unwrap_or(usize::MAX));
	points.into_iter().map(|point| point.xml).collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	fn point(id: &str, kind: &str) -> String {
		format!(r#"<dgm:pt modelId="{id}"{kind}><dgm:t>{id}</dgm:t></dgm:pt>"#)
	}

	fn connection(from: &str, to: &str, place: u32, kind: &str) -> String {
		format!(r#"<dgm:cxn modelId="{from}{to}"{kind} srcId="{from}" destId="{to}" srcOrd="{place}" destOrd="0"/>"#)
	}

	fn shown(points: &[String], connections: &[String]) -> Vec<String> {
		let data = format!("<dgm:dataModel><dgm:ptLst>{}</dgm:ptLst><dgm:cxnLst>{}</dgm:cxnLst></dgm:dataModel>", points.concat(), connections.concat());
		shown_points(&data).iter().map(|xml| xml.replace("<dgm:t>", "").replace("</dgm:t>", "")).collect()
	}

	#[test]
	fn points_come_in_the_order_the_diagram_shows() {
		let empty = r#"<dgm:pt modelId="E"/>"#.to_owned();
		let points = [point("Root", r#" type="doc""#), empty, point("Mitosis", ""), point("G1", r#" type="node""#), point("Grows", ""), point("Between", r#" type="sibTrans""#), point("Shape", r#" type="pres""#), point("Loose", "")];
		let connections = [
			connection("Root", "Mitosis", 1, ""),
			connection("Root", "G1", 0, r#" type="parOf""#),
			connection("G1", "Grows", 0, ""),
			connection("Mitosis", "Shape", 0, r#" type="presOf""#),
			// A damaged file may lead back to where it came from.
			connection("Grows", "Root", 0, ""),
		];
		assert_eq!(shown(&points, &connections), ["Root", "G1", "Grows", "Mitosis", "Loose"]);
		assert_eq!(shown(&points, &[]), ["Root", "Mitosis", "G1", "Grows", "Loose"]);
	}
}
