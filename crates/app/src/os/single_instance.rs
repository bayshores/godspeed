//! Per-data-dir single-instance handoff for `Mode::Shown`:
//! - Unix: binds a Unix domain socket at `<data>/app.sock` (falling back to a short hashed socket
//!   under the temp dir when `<data>/app.sock` would exceed the 96-byte socket path safety margin).
//! - Windows: binds a localhost TCP port (`127.0.0.1:0`) with a random per-launch token stored in
//!   `<data>/app.instance`.
//!
//! A second launch targeting the same data folder signals the primary instance to bring its window
//! forward and returns `InstanceRole::HandedOff` so `main` exits 0 cleanly instead of failing with
//! `data_lock::HeldElsewhere`. Hidden `--self-test` / `--measure` runs skip this module.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[cfg(unix)]
const WAKE_MESSAGE: &str = "show\n";
const IO_TIMEOUT: Duration = Duration::from_millis(500);

/// Result of attempting to claim the single-instance slot for a data directory.
pub(crate) enum InstanceRole {
	/// This process owns the single-instance listener and should keep `InstanceGuard` alive.
	Primary(InstanceGuard),
	/// An existing instance was running and has been asked to bring its window forward.
	HandedOff,
}

/// Active single-instance listener held before GPUI starts watching wakeups.
pub(crate) struct InstanceGuard {
	#[cfg(unix)]
	listener: std::os::unix::net::UnixListener,
	#[cfg(not(unix))]
	listener: std::net::TcpListener,
	#[cfg(not(unix))]
	token: String,
	path: Option<PathBuf>,
}

/// Handle keeping the single-instance background listener and cleanup active until app exit.
pub(crate) struct InstanceHandle {
	stop: Arc<AtomicBool>,
	path: PathBuf,
	#[cfg(not(unix))]
	port: u16,
	#[cfg(not(unix))]
	token: String,
}

impl Drop for InstanceGuard {
	fn drop(&mut self) {
		if let Some(path) = self.path.take() {
			gs_base::fsx::remove_leftover(&path);
		}
	}
}

impl Drop for InstanceHandle {
	fn drop(&mut self) {
		self.stop.store(true, Ordering::SeqCst);
		#[cfg(unix)]
		{
			// Poke the listener once so a blocking accept wakes and exits cleanly.
			let _ = std::os::unix::net::UnixStream::connect(&self.path);
		}
		#[cfg(not(unix))]
		{
			if let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", self.port)) {
				let _ = stream.write_all(format!("bye {}\n", self.token).as_bytes());
			}
		}
		gs_base::fsx::remove_leftover(&self.path);
	}
}

/// Claims the single-instance slot for `data_dir`, or wakes the running instance and returns
/// `InstanceRole::HandedOff`.
pub(crate) fn acquire(data_dir: &Path) -> Result<InstanceRole, String> {
	std::fs::create_dir_all(data_dir).map_err(|err| format!("cannot prepare {}: {err}", data_dir.display()))?;
	#[cfg(unix)]
	{
		acquire_unix(data_dir)
	}
	#[cfg(not(unix))]
	{
		acquire_tcp(data_dir)
	}
}

impl InstanceGuard {
	/// Moves the listener onto a background thread that invokes `on_show` whenever another launch
	/// asks this instance to come forward.
	pub(crate) fn watch(mut self, on_show: impl Fn() + Send + 'static) -> InstanceHandle {
		let stop = Arc::new(AtomicBool::new(false));
		let path = self.path.take().unwrap_or_default();
		#[cfg(unix)]
		{
			let listener = self.listener.try_clone();
			let stop_flag = stop.clone();
			std::thread::spawn(move || {
				let Ok(listener) = listener else { return };
				for stream in listener.incoming() {
					if stop_flag.load(Ordering::SeqCst) {
						break;
					}
					let Ok(mut stream) = stream else { continue };
					let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
					let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
					let mut line = String::new();
					if BufReader::new(&stream).read_line(&mut line).is_ok() && line.trim() == "show" {
						let _ = stream.write_all(b"ok\n");
						on_show();
					}
				}
			});
			InstanceHandle { stop, path }
		}
		#[cfg(not(unix))]
		{
			let port = self.listener.local_addr().map_or(0, |a| a.port());
			let token = std::mem::take(&mut self.token);
			let listener = self.listener.try_clone();
			let stop_flag = stop.clone();
			let expected = token.clone();
			std::thread::spawn(move || {
				let Ok(listener) = listener else { return };
				for stream in listener.incoming() {
					if stop_flag.load(Ordering::SeqCst) {
						break;
					}
					let Ok(mut stream) = stream else { continue };
					let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
					let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
					let mut line = String::new();
					if BufReader::new(&stream).read_line(&mut line).is_ok() && line.trim() == expected {
						let _ = stream.write_all(b"ok\n");
						on_show();
					}
				}
			});
			InstanceHandle { stop, path, port, token }
		}
	}
}

#[cfg(unix)]
fn socket_path_for(data_dir: &Path) -> PathBuf {
	let direct = data_dir.join("app.sock");
	// macOS Unix socket paths cap at 104 bytes; fall back to a short hashed path under tmp when deep.
	if direct.as_os_str().len() < 96 {
		return direct;
	}
	let key = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
	let digest = gs_base::hash::sha256_text(&key.to_string_lossy());
	std::env::temp_dir().join(format!("gs-inst-{}.sock", &digest[..16]))
}

#[cfg(unix)]
fn acquire_unix(data_dir: &Path) -> Result<InstanceRole, String> {
	let sock = socket_path_for(data_dir);
	if let Ok(mut stream) = std::os::unix::net::UnixStream::connect(&sock) {
		let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
		let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
		if stream.write_all(WAKE_MESSAGE.as_bytes()).is_ok() {
			let mut ack = String::new();
			if BufReader::new(&stream).read_line(&mut ack).is_ok() && ack.trim() == "ok" {
				return Ok(InstanceRole::HandedOff);
			}
		}
	}
	if sock.exists() {
		gs_base::fsx::remove_leftover(&sock);
	}
	let listener = std::os::unix::net::UnixListener::bind(&sock).map_err(|err| format!("cannot bind instance socket {}: {err}", sock.display()))?;
	Ok(InstanceRole::Primary(InstanceGuard { listener, path: Some(sock) }))
}

#[cfg(not(unix))]
fn acquire_tcp(data_dir: &Path) -> Result<InstanceRole, String> {
	let marker = data_dir.join("app.instance");
	if let Ok(contents) = std::fs::read_to_string(&marker)
		&& let Some((port_str, token)) = contents.trim().split_once(' ')
		&& let Ok(port) = port_str.parse::<u16>()
		&& let Ok(mut stream) = std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), IO_TIMEOUT)
	{
		let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
		let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
		if stream.write_all(format!("{token}\n").as_bytes()).is_ok() {
			let mut ack = String::new();
			if BufReader::new(&stream).read_line(&mut ack).is_ok() && ack.trim() == "ok" {
				return Ok(InstanceRole::HandedOff);
			}
		}
	}
	let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|err| format!("cannot bind single-instance port: {err}"))?;
	let port = listener.local_addr().map_err(|err| format!("cannot read instance port: {err}"))?.port();
	let token = gs_base::ids::uuid();
	gs_base::fsx::write_text_atomic(&marker, &format!("{port} {token}\n"))
		.map_err(|err| format!("cannot write instance marker {}: {err}", marker.display()))?;
	Ok(InstanceRole::Primary(InstanceGuard { listener, token, path: Some(marker) }))
}

#[cfg(test)]
mod tests {
	use std::sync::mpsc;

	use super::*;

	#[test]
	fn primary_hands_off_second_launch_and_reclaims_after_drop() {
		let dir = std::env::temp_dir().join(format!("gs-inst-test-{}", gs_base::ids::uuid()));
		let first = match acquire(&dir).unwrap() {
			InstanceRole::Primary(guard) => guard,
			InstanceRole::HandedOff => panic!("first launch should be primary"),
		};
		let (tx, rx) = mpsc::channel();
		let handle = first.watch(move || {
			let _ = tx.send(());
		});

		match acquire(&dir).unwrap() {
			InstanceRole::HandedOff => {}
			InstanceRole::Primary(_) => panic!("second launch should hand off to primary"),
		}
		rx.recv_timeout(Duration::from_secs(2)).expect("primary did not receive show signal");

		drop(handle);
		// Give the background accept loop a moment to exit and unlink.
		std::thread::sleep(Duration::from_millis(50));
		match acquire(&dir).unwrap() {
			InstanceRole::Primary(guard) => drop(guard),
			InstanceRole::HandedOff => panic!("launch after primary exit should reclaim slot"),
		}
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[cfg(unix)]
	#[test]
	fn unix_reclaims_socket_when_peer_closes_without_ok_ack() {
		let dir = std::env::temp_dir().join(format!("gs-inst-noack-{}", gs_base::ids::uuid()));
		std::fs::create_dir_all(&dir).unwrap();
		let sock = socket_path_for(&dir);
		let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
		let peer = std::thread::spawn(move || {
			if let Ok((stream, _)) = listener.accept() {
				drop(stream);
			}
		});
		match acquire(&dir).unwrap() {
			InstanceRole::Primary(guard) => drop(guard),
			InstanceRole::HandedOff => panic!("closing peer without ok ack must not claim HandedOff"),
		}
		let _ = peer.join();
		let _ = std::fs::remove_dir_all(&dir);
	}
}
