//! A panic, logged so it can be read after the window is gone: the desktop shell's and the gpui
//! app's logs both use this. Release builds carry no symbols, so the backtrace keeps raw addresses
//! and the load address; `docs/desktop-release.md` says how to turn them back into names.

/// Writes each panic's message, place, load address and backtrace with `write` before the
/// default hook runs.
pub fn log_panics(write: fn(&str)) {
	let default = std::panic::take_hook();
	std::panic::set_hook(Box::new(move |info| {
		let trace = std::backtrace::Backtrace::force_capture();
		write(&format!("uncaught: {info}\nload address {:#x}\n{trace:#}", load_address()));
		default(info);
	}));
}

/// Where this program's image starts in memory, from the symbol each linker defines for it.
#[expect(unsafe_code, reason = "the address of a symbol the linker defines can only be named in an extern block")]
fn load_address() -> usize {
	unsafe extern "C" {
		#[cfg(target_os = "macos")]
		#[link_name = "_mh_execute_header"]
		static IMAGE_START: u8;
		#[cfg(target_os = "linux")]
		#[link_name = "__executable_start"]
		static IMAGE_START: u8;
		#[cfg(windows)]
		#[link_name = "__ImageBase"]
		static IMAGE_START: u8;
	}
	// Only the symbol's address is taken; it is never read.
	(&raw const IMAGE_START) as usize
}
