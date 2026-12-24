//! Test windows drawn for real and off screen: the Mac's text system shapes the glyphs and Metal
//! paints the frame into an image. No window shows on screen.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{
	AnyWindowHandle, App, Bounds, DevicePixels, Entity, HeadlessAppContext, Hsla, Pixels, PlatformAtlas, PlatformHeadlessRenderer, PlatformTextSystem as _, Render, Rgba, Scene, Size, Window,
	WindowBounds, WindowOptions, point, px,
};
use image::RgbaImage;

use crate::kit::icons::AppAssets;

type SharedRenderer = Rc<RefCell<Box<dyn PlatformHeadlessRenderer>>>;

/// Wraps one Metal headless renderer shared across tests on this worker thread so shaders and
/// pipelines compile once per thread instead of on every window open.
struct SharedHeadlessRenderer {
	inner: SharedRenderer,
}

impl PlatformHeadlessRenderer for SharedHeadlessRenderer {
	fn render_scene_to_image(&mut self, scene: &Scene, size: Size<DevicePixels>) -> gpui_kit::Result<RgbaImage> {
		self.inner.borrow_mut().render_scene_to_image(scene, size)
	}

	fn render_scene(&mut self, scene: &Scene, size: Size<DevicePixels>) -> gpui_kit::Result<()> {
		if std::env::var_os(crate::layout_check::GS_PERF_MS).is_some() {
			return self.inner.borrow_mut().render_scene(scene, size);
		}
		Ok(())
	}

	fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
		self.inner.borrow().sprite_atlas()
	}
}

fn shared_text_system() -> Arc<gpui_apple::AppleTextSystem> {
	thread_local! {
		static TEXT_SYSTEM: Arc<gpui_apple::AppleTextSystem> = {
			let system = Arc::new(gpui_apple::AppleTextSystem::new());
			let mut fonts = crate::look::fonts::files();
			fonts.extend(crate::math::font_files().unwrap());
			system.add_fonts(fonts).unwrap();
			system
		};
	}
	TEXT_SYSTEM.with(Arc::clone)
}

fn shared_headless_renderer() -> gpui_kit::Result<Option<Box<dyn PlatformHeadlessRenderer>>> {
	thread_local! {
		static RENDERER: RefCell<Option<SharedRenderer>> = const { RefCell::new(None) };
	}
	let inner = RENDERER.with(|slot| -> gpui_kit::Result<Option<SharedRenderer>> {
		if let Some(existing) = slot.borrow().as_ref() {
			return Ok(Some(Rc::clone(existing)));
		}
		let Some(built) = gpui_kit::platform::current_headless_renderer()? else {
			return Ok(None);
		};
		let shared = Rc::new(RefCell::new(built));
		*slot.borrow_mut() = Some(Rc::clone(&shared));
		Ok(Some(shared))
	})?;
	Ok(inner.map(|inner| Box::new(SharedHeadlessRenderer { inner }) as Box<dyn PlatformHeadlessRenderer>))
}

/// An app as it is before startup has run: no GPUI Kit, keys, look or renderer in place yet.
pub(crate) fn bare() -> HeadlessAppContext {
	HeadlessAppContext::with_platform(Arc::new(gpui_apple::AppleTextSystem::new()), Arc::new(AppAssets), || Ok(None))
}

/// An app with GPUI Kit, the app's keys and icons, the first look and the KaTeX fonts in place.
pub(crate) fn context() -> HeadlessAppContext {
	let mut cx = HeadlessAppContext::with_platform(shared_text_system(), Arc::new(AppAssets), shared_headless_renderer);
	cx.update(|cx| {
		gpui_kit::init(cx);
		crate::kit::keymap::bind(cx);
		crate::os::menus::bind_menu_keys(cx);
		crate::look::start_with_fonts_ready(cx);
	});
	cx
}

pub(crate) fn open<V: Render>(
	cx: &mut HeadlessAppContext,
	size: Size<Pixels>,
	build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> (AnyWindowHandle, Entity<V>) {
	let bounds = WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), size));
	let options = WindowOptions { window_bounds: Some(bounds), focus: false, show: false, ..Default::default() };
	let (window, view) = cx.update(|cx| gpui_kit::open_window(options, cx, build)).unwrap();
	// Every page is drawn as for a screen reader, so the rules read what it would hear.
	cx.update_window(window, |_, window, _| window.activate_a11y()).unwrap();
	(window, view)
}

/// Whether `window` is dirty, and how many next-frame callbacks it holds.
pub(crate) fn frame_flags(window: AnyWindowHandle, cx: &App) -> (bool, u64) {
	let id = window.window_id().as_u64();
	let state = cx.debug_state();
	state["windows"]
		.as_array()
		.and_then(|windows| windows.iter().find(|each| each["id"].as_u64() == Some(id)))
		.map(|shown| {
			let dirty = shown["frame"]["dirty"].as_bool().unwrap_or(false);
			let callbacks = shown["frame"]["next_frame_callbacks"].as_u64().unwrap_or(0);
			(dirty, callbacks)
		})
		.unwrap_or((false, 0))
}

/// A drawn frame and how many of its pixels make one point.
pub(crate) struct Picture {
	pub(crate) image: RgbaImage,
	pub(crate) scale: f32,
}

/// Environment variable that enables writing layout screenshots to disk.
pub(crate) const GS_LAYOUT_PICTURES: &str = "GS_LAYOUT_PICTURES";

/// Whether test pictures should be written to disk. Opt-in via `GS_LAYOUT_PICTURES` so local runs
/// do not spend time or disk space writing gigabytes of PNGs.
fn saving_pictures() -> bool {
	std::env::var_os(GS_LAYOUT_PICTURES).is_some()
}

/// Draws `window` and keeps the picture (`keep`).
#[must_use = "use save_picture when the test only saves a PNG and does not inspect pixels"]
pub(crate) fn picture(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) -> Picture {
	let picture = capture(cx, window);
	keep(&picture.image, name);
	picture
}

/// Draws `window` without keeping the picture: every test's one way to take one.
pub(crate) fn capture(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Picture {
	let width = cx.update_window(window, |_, window, _| window.viewport_size().width).unwrap();
	let image = cx.capture_screenshot(window).unwrap();
	let scale = image.width() as f32 / f32::from(width);
	Picture { image, scale }
}

/// Draws `window` and keeps the picture (`keep`) when `GS_LAYOUT_PICTURES` is set, so tests that
/// only save a PNG avoid capturing a frame too.
pub(crate) fn save_picture(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) {
	if saving_pictures() {
		let _ = picture(cx, window, name);
	}
}

/// Keeps `image` as `<name>.png` in `gs-app-pictures/<checkout>` in the temporary folder, so a
/// person can look at it. Each checkout has its own folder, so worktrees testing at once never mix
/// their pictures. Skipped unless `GS_LAYOUT_PICTURES` is set.
pub(crate) fn keep(image: &RgbaImage, name: &str) {
	if !saving_pictures() {
		return;
	}
	let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).and_then(Path::file_name).unwrap();
	let folder = std::env::temp_dir().join("gs-app-pictures").join(checkout);
	std::fs::create_dir_all(&folder).unwrap();
	let file: PathBuf = folder.join(format!("{name}.png"));
	image.save(&file).unwrap();
}

/// How many pixels inside `bounds` differ from the picture's top left corner, its background.
pub(crate) fn ink_in(picture: &Picture, bounds: Bounds<Pixels>) -> usize {
	differing(picture, bounds, *picture.image.get_pixel(0, 0), 48)
}

/// How many pixels inside `bounds` differ from `tone` by more than `by` levels in some channel.
pub(crate) fn differing(picture: &Picture, bounds: Bounds<Pixels>, tone: image::Rgba<u8>, by: u8) -> usize {
	let to_pixel = |at: Pixels| (f32::from(at) * picture.scale).round() as u32;
	let (left, top) = (to_pixel(bounds.left()), to_pixel(bounds.top()));
	let right = to_pixel(bounds.right()).min(picture.image.width());
	let bottom = to_pixel(bounds.bottom()).min(picture.image.height());
	(top..bottom)
		.flat_map(|y| (left..right).map(move |x| (x, y)))
		.filter(|&(x, y)| {
			let pixel = picture.image.get_pixel(x, y);
			pixel.0.iter().zip(tone.0).any(|(a, b)| a.abs_diff(b) > by)
		})
		.count()
}

/// `color` as a picture writes it.
pub(crate) fn pixel_of(color: Hsla) -> image::Rgba<u8> {
	let rgba = Rgba::from(color);
	let level = |share: f32| (share * 255.).round() as u8;
	image::Rgba([level(rgba.r), level(rgba.g), level(rgba.b), 255])
}
