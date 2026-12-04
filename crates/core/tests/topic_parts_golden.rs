//! Topic parts match the recorded cases: every case of tests/golden/topic_parts.json is
//! `{ args, result }`, and the Rust output must print the same JSON.

use gs_core::study::topic_parts::topic_parts;
use gs_json::{Json, parse, stringify};

#[test]
fn topic_pages_match_the_window() {
	let cases = parse(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/topic_parts.json")).unwrap()).unwrap();
	for case in cases.as_arr().unwrap() {
		let args = &case["output"]["args"];
		let got = Json::from(topic_parts(args["messages"].as_arr().unwrap(), args["firstTopic"].as_str()));
		assert_eq!(stringify(&got), stringify(&case["output"]["result"]), "{}", case["name"].as_str().unwrap());
	}
}
