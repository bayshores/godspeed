//! web_fetch edge cases that the golden pages do not cover: what is sent, the reader's rules, and
//! the redirect limit.

use crate::fetch::{USER_AGENT, extract, is_http_url, is_pdf_url};
use crate::test_server::{Route, serve};

const SCRIPT_PAGE: &str = "<html><head><title>App</title></head><body><div id=root></div><script src=app.js></script></body></html>";

#[test]
fn pdf_addresses_are_told_by_the_path() {
	assert!(is_pdf_url("https://x.org/a/Paper.PDF"));
	assert!(is_pdf_url("https://x.org/a.pdf?download=1"));
	assert!(is_pdf_url("https://x.org/a.pdf#page=2"));
	assert!(!is_pdf_url("https://x.org/pdf"));
	assert!(!is_pdf_url("https://x.org/a.pdf/view"));
	assert!(!is_pdf_url("https://x.org/?file=a.pdf"));
	assert!(!is_pdf_url("not a url"));
}

#[test]
fn only_http_addresses_are_fetched() {
	assert!(is_http_url("http://x.org"));
	assert!(is_http_url("https://x.org/a"));
	assert!(!is_http_url("file:///etc/passwd"));
	assert!(!is_http_url("ftp://x.org/a"));
	assert!(!is_http_url("x.org"));
}

#[tokio::test]
async fn the_page_request_looks_like_a_browser() {
	let server = serve(|_| Some(Route::ok("text/plain", b"hi"))).await;
	extract(&format!("{}/a", server.origin), "http://127.0.0.1:1/").await.unwrap();
	let seen = &server.requests()[0];
	assert_eq!(seen.header("user-agent"), Some(USER_AGENT));
	assert_eq!(seen.header("accept"), Some("text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"));
	assert_eq!(seen.header("accept-language"), Some("en-US,en;q=0.9"));
	assert_eq!(seen.header("sec-fetch-mode"), Some("cors"));
}

#[tokio::test]
async fn the_source_line_names_the_address_after_redirects_without_its_fragment() {
	let server = serve(|path| match path {
		"/old" => Some(Route::redirect("/new#section")),
		"/new" => Some(Route::ok("text/plain", b"body")),
		_ => None,
	})
	.await;
	let text = extract(&format!("{}/old#top", server.origin), "http://127.0.0.1:1/").await.unwrap();
	assert_eq!(text, format!("Source: {}/new (HTTP 200)\n\nbody", server.origin));
}

#[tokio::test]
async fn bad_addresses_fail_the_way_node_words_them() {
	let nowhere = "http://127.0.0.1:1/";
	assert_eq!(extract("not a url", nowhere).await.unwrap_err(), "Failed to parse URL from not a url");
	assert_eq!(
		extract("http://user:pw@127.0.0.1/", nowhere).await.unwrap_err(),
		"Request cannot be constructed from a URL that includes credentials: http://user:pw@127.0.0.1/"
	);
}

#[tokio::test]
async fn twenty_redirects_are_followed_and_the_twenty_first_fails() {
	let server = serve(|path| {
		let hop: u32 = path.strip_prefix("/hop/")?.parse().ok()?;
		Some(if hop < 21 { Route::redirect(&format!("/hop/{}", hop + 1)) } else { Route::ok("text/plain", b"arrived") })
	})
	.await;
	// 20 redirects from /hop/1 reach /hop/21.
	let text = extract(&format!("{}/hop/1", server.origin), "http://127.0.0.1:1/").await.unwrap();
	assert!(text.ends_with("arrived"), "{text}");
	assert_eq!(extract(&format!("{}/hop/0", server.origin), "http://127.0.0.1:1/").await.unwrap_err(), "fetch failed");
}

#[tokio::test]
async fn the_reader_is_asked_for_markdown_without_a_cache() {
	let reply = format!("Title: App\n\nMarkdown Content:\n{}", "word ".repeat(60));
	let server = serve(move |path| match path.strip_prefix("/__jina/") {
		Some(_) => Some(Route::ok("text/markdown", reply.as_bytes())),
		None => Some(Route::ok("text/html", SCRIPT_PAGE.as_bytes())),
	})
	.await;
	let url = format!("{}/app", server.origin);
	let text = extract(&url, &format!("{}/__jina/", server.origin)).await.unwrap();
	assert_eq!(text, "word ".repeat(60).trim());

	let seen = &server.requests()[1];
	assert_eq!(seen.path, format!("/__jina/{url}"));
	assert_eq!(seen.header("user-agent"), Some("node"));
	assert_eq!(seen.header("accept"), Some("text/markdown"));
	assert_eq!(seen.header("x-no-cache"), Some("true"));
	// Node's fetch fills these in.
	assert_eq!(seen.header("accept-language"), Some("*"));
	assert_eq!(seen.header("sec-fetch-mode"), Some("cors"));
}

/// The error a script-drawn page gives when the reader has nothing usable.
const NOT_READABLE: &str = "Could not extract readable content (the page may be JavaScript-rendered)";

async fn script_page_with_reader(reply: String) -> Result<String, String> {
	let server = serve(move |path| match path.strip_prefix("/__jina/") {
		Some(_) => Some(Route::ok("text/markdown", reply.as_bytes())),
		None => Some(Route::ok("text/html", SCRIPT_PAGE.as_bytes())),
	})
	.await;
	extract(&format!("{}/app", server.origin), &format!("{}/__jina/", server.origin)).await
}

#[tokio::test]
async fn the_reader_needs_two_hundred_characters_after_its_marker() {
	let marked = |n: usize| format!("Markdown Content: {}", "x".repeat(n));
	assert_eq!(script_page_with_reader(marked(199)).await.unwrap_err(), NOT_READABLE);
	assert_eq!(script_page_with_reader(marked(200)).await.unwrap(), "x".repeat(200));
}

#[tokio::test]
async fn the_reader_must_have_a_marker_and_a_real_page() {
	let body = "y".repeat(300);
	assert_eq!(script_page_with_reader(body.clone()).await.unwrap_err(), NOT_READABLE);
	assert_eq!(script_page_with_reader(format!("Markdown Content: Loading... {body}")).await.unwrap_err(), NOT_READABLE);
	// The cut counts characters the way JavaScript does: two units for an emoji.
	assert_eq!(script_page_with_reader(format!("Markdown Content: {}", "\u{1F600}".repeat(100))).await.unwrap(), "\u{1F600}".repeat(100));
	assert_eq!(script_page_with_reader(format!("Markdown Content: {}", "\u{1F600}".repeat(99))).await.unwrap_err(), NOT_READABLE);
}

#[tokio::test]
async fn a_failing_reader_gives_the_same_error() {
	let server = serve(|path| if path.starts_with("/__jina/") { Some(Route::status(500, "Internal Server Error")) } else { Some(Route::ok("text/html", SCRIPT_PAGE.as_bytes())) }).await;
	let error = extract(&format!("{}/app", server.origin), &format!("{}/__jina/", server.origin)).await.unwrap_err();
	assert_eq!(error, NOT_READABLE);
}

#[tokio::test]
async fn a_pdf_page_does_not_call_the_reader() {
	let server = serve(|_| Some(Route::ok("application/pdf", b"%PDF-1.4"))).await;
	let text = extract(&format!("{}/a", server.origin), "http://127.0.0.1:1/").await.unwrap();
	assert!(text.starts_with("web_fetch: this URL is a PDF document"), "{text}");
	assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn a_redirect_to_a_pdf_points_to_the_pdf_tool_and_one_to_a_viewer_page_is_read() {
	let viewer = format!("<html><head><title>Viewer</title></head><body><article><p>{}</p></article></body></html>", "Heaps keep the smallest key on top. ".repeat(20));
	let server = serve(move |path| match path {
		"/get" => Some(Route::redirect("/files/a.pdf")),
		"/files/a.pdf" => Some(Route::ok("application/octet-stream", b"%PDF-1.4")),
		"/open" => Some(Route::redirect("/viewer/a.pdf")),
		"/viewer/a.pdf" => Some(Route::ok("text/html", viewer.as_bytes())),
		_ => None,
	})
	.await;
	let pointer = extract(&format!("{}/get", server.origin), "http://127.0.0.1:1/").await.unwrap();
	assert!(pointer.starts_with("web_fetch: this URL is a PDF document"), "{pointer}");
	let page = extract(&format!("{}/open", server.origin), "http://127.0.0.1:1/").await.unwrap();
	assert!(page.contains("Heaps keep the smallest key on top."), "{page}");
}

#[tokio::test]
async fn a_page_is_read_in_the_encoding_it_names() {
	let words = |before: &[u8], word: &[u8]| -> Vec<u8> { [before, word, b" ", "and more plain words ".repeat(20).as_bytes(), b"</p></article></body></html>"].concat() };
	let by_tag = words(b"<html><head><meta charset=\"windows-1251\"><title>Page</title></head><body><article><p>", b"\xcf\xf0\xe8\xe2\xe5\xf2");
	let server = serve(move |path| match path {
		"/header" => Some(Route::ok("text/plain; charset=iso-8859-1", b"caf\xe9")),
		"/unnamed" => Some(Route::ok("text/plain", b"caf\xe9")),
		"/tag" => Some(Route::ok("text/html", &by_tag)),
		"/tag-and-unknown-header" => Some(Route::ok("text/html; charset=nonsense", &by_tag)),
		_ => None,
	})
	.await;
	let read = async |path: &str| extract(&format!("{}{path}", server.origin), "http://127.0.0.1:1/").await.unwrap();
	for path in ["/header", "/unnamed"] {
		assert!(read(path).await.ends_with("caf\u{e9}"), "{path}");
	}
	for path in ["/tag", "/tag-and-unknown-header"] {
		let page = read(path).await;
		assert!(page.contains("\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442} and more plain words"), "{path}: {page}");
	}
}

#[tokio::test]
async fn a_chunked_body_over_the_limit_stops_without_buffering_the_rest() {
	let mut route = Route::ok("text/plain", &vec![b'a'; 5 * 1024 * 1024 + 1]);
	route.chunked = true;
	let server = serve(move |_| Some(route.clone())).await;
	assert_eq!(extract(&format!("{}/big", server.origin), "http://127.0.0.1:1/").await.unwrap_err(), "Response too large");
}

/// The words "Heaps keep the smallest key on top." in gzip.
const PACKED_WORDS: &[u8] = b"\x1f\x8b\x08\x00\x00\x00\x00\x00\x02\xff\xf3\x48\x4d\x2c\x28\x56\xc8\x4e\x4d\x2d\x50\x28\xc9\x48\x55\x28\xce\x4d\xcc\xc9\x49\x2d\x2e\x01\x8a\x54\x2a\xe4\xe7\x29\x94\xe4\x17\xe8\x01\x00\xc4\xf4\x54\x97\x23\x00\x00\x00";
/// The start of a gzip stream of the letter a: each zero byte after it unpacks to 1,032 more.
const PACKED_LETTERS: &[u8] = b"\x1f\x8b\x08\x00\x00\x00\x00\x00\x02\xff\xec\xc1\x81\x00\x00\x00\x00\x80\x20\xd6\xfd\x25\x16\xa9\x0a";

#[tokio::test]
async fn a_compressed_answer_is_unpacked_and_its_unpacked_size_is_limited() {
	let packed = |body: &[u8]| {
		let mut route = Route::ok("text/plain", body);
		route.headers.push(("Content-Encoding".into(), "gzip".into()));
		route
	};
	let server = serve(move |path| match path {
		"/words" => Some(packed(PACKED_WORDS)),
		"/letters" => Some(packed(&[PACKED_LETTERS, &[0; 6000]].concat())),
		_ => None,
	})
	.await;
	let read = async |path: &str| extract(&format!("{}{path}", server.origin), "http://127.0.0.1:1/").await;
	assert_eq!(read("/words").await.unwrap(), format!("Source: {}/words (HTTP 200)\n\nHeaps keep the smallest key on top.", server.origin));
	assert_eq!(read("/letters").await.unwrap_err(), "Response too large", "6 KB that unpack to 6 MB");
}

#[tokio::test]
async fn a_file_that_is_no_text_is_refused_and_utf16_text_is_read() {
	let word = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
	let server = serve(move |path| match path {
		"/word" => Some(Route::ok(word, b"PK\x03\x04\x14\0\x06\0")),
		"/unnamed" => Some(Route { headers: Vec::new(), ..Route::ok("", b"PK\x03\x04\x14\0\x06\0") }),
		"/utf16" => Some(Route::ok("text/plain; charset=utf-16le", b"o\0k\0")),
		_ => None,
	})
	.await;
	let read = async |path: &str| extract(&format!("{}{path}", server.origin), "http://127.0.0.1:1/").await;
	assert_eq!(read("/word").await.unwrap_err(), format!("Unsupported content type: {word}"));
	assert_eq!(read("/unnamed").await.unwrap_err(), "Unsupported content type: unknown");
	assert!(read("/utf16").await.unwrap().ends_with("\n\nok"));
}

#[test]
fn the_fetch_future_can_move_between_threads() {
	fn assert_send<T: Send>(_: &T) {}
	assert_send(&extract("http://127.0.0.1:1/", "http://127.0.0.1:1/"));
	assert_send(&crate::download::download_pdf("http://127.0.0.1:1/", std::path::Path::new("/nonexistent")));
}
