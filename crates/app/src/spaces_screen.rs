//! The spaces screen: every space by name, closed ones included, as `GET /api/spaces` lists them.
//! It reads them again whenever a space changes.

use std::sync::Arc;

use gpui_kit::component::label::Label;
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, IntoElement, Task, TestSupportExt as _, Window, div};
use gs_base::events::EventKind;

use crate::bridge;
use crate::records::Space;

pub(crate) enum Listing {
	Reading,
	Listed(Vec<Space>),
	Failed(String),
}

pub(crate) struct SpacesScreen {
	app: Arc<gs_services::App>,
	listing: Listing,
	reading: Task<()>,
	_changes: Task<()>,
}

impl SpacesScreen {
	pub(crate) fn new(app: Arc<gs_services::App>, cx: &mut Context<Self>) -> Self {
		let changes = bridge::on_event(&app.events, EventKind::SpacesChanged, cx, |screen, cx| screen.reading = read_spaces(&screen.app, cx));
		let reading = read_spaces(&app, cx);
		SpacesScreen { app, listing: Listing::Reading, reading, _changes: changes }
	}

	pub(crate) fn listing(&self) -> &Listing {
		&self.listing
	}
}

/// The route also starts the linked-folder scanner, which can start agent work; this screen only reads.
fn read_spaces(app: &Arc<gs_services::App>, cx: &mut Context<SpacesScreen>) -> Task<()> {
	let app = app.clone();
	bridge::read(cx, "spaces", move || app.stores.spaces.list_spaces(), |screen, read, cx| {
		screen.listing = match read {
			Ok(summaries) => Listing::Listed(summaries.iter().map(Space::from_summary).collect()),
			Err(err) => Listing::Failed(err),
		};
		cx.notify();
	})
}

impl Render for SpacesScreen {
	fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let theme = cx.theme();
		let page = v_flex().size_full().p_4().gap_1().bg(theme.background).text_color(theme.foreground);
		match &self.listing {
			Listing::Reading => page,
			Listing::Listed(spaces) if spaces.is_empty() => page.child(Label::new("No spaces yet")),
			Listing::Listed(spaces) => page.children(spaces.iter().map(row)),
			Listing::Failed(why) => page.child(Label::new(format!("The spaces could not be read: {why}"))),
		}
	}
}

/// A row's element id, which a UI test finds it by.
fn row_id(space_id: &str) -> String {
	format!("space-{space_id}")
}

fn row(space: &Space) -> impl IntoElement {
	div().id(row_id(&space.id)).test_support().px_3().py_2().child(Label::new(space.name.clone()))
}

#[cfg(test)]
mod tests {
	use std::path::PathBuf;
	use std::sync::LazyLock;

	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{AnyWindowHandle, Bounds, Entity, Pixels, Size, TestAppContext, WindowBounds, WindowOptions, point, px, size};
	use gs_base::config::Paths;
	use gs_base::ids;
	use gs_json::json;

	use super::*;

	/// One runtime for every test here, since `gs_base::tasks` keeps the first runtime it is given.
	static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
		let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
		runtime.block_on(async { gs_base::tasks::set_runtime() });
		runtime
	});

	/// A data folder of its own under the temp folder, removed when the test ends.
	struct Scratch(PathBuf);

	impl Drop for Scratch {
		fn drop(&mut self) {
			let _ = std::fs::remove_dir_all(&self.0);
		}
	}

	fn app_with_spaces(names: &[&str]) -> (Scratch, Arc<gs_services::App>) {
		LazyLock::force(&RUNTIME);
		let root = Scratch(std::env::temp_dir().join(format!("gs-app-{}", ids::uuid())));
		let [data, home, tmp, res] = ["data", "home", "tmp", "res"].map(|name| root.0.join(name));
		for dir in [&data, &home, &tmp, &res] {
			std::fs::create_dir_all(dir).unwrap();
		}
		let app = gs_services::App::new(Paths::new(data, home, tmp, res), None);
		for name in names {
			app.stores.spaces.create_space(&json!({ "name": *name })).unwrap();
		}
		(root, app)
	}

	/// The window the app opens, this size, at the screen's corner.
	fn open(cx: &mut TestAppContext, app: Arc<gs_services::App>, window: Size<Pixels>) -> (AnyWindowHandle, Entity<SpacesScreen>) {
		// The services answer from tokio's threads, which wake this test's executor from outside it.
		cx.executor().allow_parking();
		cx.update(|cx| {
			gpui_kit::init(cx);
			let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), window))), ..Default::default() };
			gpui_kit::open_window(options, cx, |_, cx| cx.new(|cx| SpacesScreen::new(app, cx))).unwrap()
		})
	}

	fn listed(screen: &SpacesScreen) -> Option<&[Space]> {
		match screen.listing() {
			Listing::Listed(spaces) => Some(spaces),
			_ => None,
		}
	}

	/// Each row's box in a freshly drawn frame, top row first, and whether any of it shows.
	fn rows(cx: &mut TestAppContext, window: AnyWindowHandle, screen: &Entity<SpacesScreen>) -> Vec<(Bounds<Pixels>, bool)> {
		let ids: Vec<String> = cx.read_entity(screen, |screen, _| listed(screen).unwrap().iter().map(|space| row_id(&space.id)).collect());
		cx.update_window(window, |_, window, cx| {
			window.render_frame(cx);
			ids.into_iter()
				.map(|id| {
					let row = window.find(id);
					(row.bounds(), row.visible())
				})
				.collect()
		})
		.unwrap()
	}

	#[gpui_kit::test]
	async fn each_space_gets_a_row_of_its_own_inside_the_window(cx: &mut TestAppContext) {
		let (_scratch, app) = app_with_spaces(&["Calculus", "Spanish"]);
		let window_size = size(px(640.), px(480.));
		let (window, screen) = open(cx, app, window_size);
		cx.condition(&screen, |screen, _| listed(screen).is_some()).await;

		let rows = rows(cx, window, &screen);
		assert_eq!(rows.len(), 2);
		let whole = Bounds::new(point(px(0.), px(0.)), window_size);
		for (row, visible) in &rows {
			assert!(*visible, "a row shows: {row:?}");
			assert!(row.size.width > px(0.) && row.size.height > px(0.), "a row has room: {row:?}");
			assert_eq!(row.intersect(&whole), *row, "a row lies inside the window");
		}
		assert!(!rows[0].0.intersects(&rows[1].0), "rows do not overlap: {rows:?}");
	}

	#[gpui_kit::test]
	async fn a_row_below_the_window_counts_as_not_visible(cx: &mut TestAppContext) {
		let (_scratch, app) = app_with_spaces(&["Calculus", "Spanish"]);
		// At the theme's 16-point rem, the page's top padding, the first row's own padding and the gap
		// take 36 points, so the second row starts below this window's foot whatever the text measures.
		let (window, screen) = open(cx, app, size(px(640.), px(30.)));
		cx.condition(&screen, |screen, _| listed(screen).is_some()).await;

		let rows = rows(cx, window, &screen);
		assert!(rows[0].1, "the first row shows in part: {:?}", rows[0].0);
		assert!(!rows[1].1, "the second row lies past the window's foot: {:?}", rows[1].0);
	}

	#[gpui_kit::test]
	async fn a_space_made_elsewhere_shows_without_asking(cx: &mut TestAppContext) {
		let (_scratch, app) = app_with_spaces(&["Calculus"]);
		let (_, screen) = open(cx, app.clone(), size(px(640.), px(480.)));
		cx.condition(&screen, |screen, _| listed(screen).is_some_and(|spaces| spaces.len() == 1)).await;
		app.stores.spaces.create_space(&json!({ "name": "Spanish" })).unwrap();
		cx.condition(&screen, |screen, _| listed(screen).is_some_and(|spaces| spaces.len() == 2)).await;
	}
}
