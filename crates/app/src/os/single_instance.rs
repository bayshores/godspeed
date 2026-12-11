//! Per-data-dir single-instance handoff for `Mode::Shown`:
//! - Unix: binds a Unix domain socket at `<data>/app.sock` (falling back to a short hashed socket
//!   under the temp dir when `<data>/app.sock` would exceed the 96-byte socket path safety margin).
//! - Windows: binds a localhost TCP port (`127.0.0.1:0`) with a random per-launch token stored in
//!   `<data>/app.instance`.
//!
//! Callers check `try_handoff` (read-only; never unlinks or overwrites) before and after failing
//! `data_lock::lock`, and call `bind` only once they own the data lock. `bind` starts accepting
//! immediately on a background thread and latches any wakeup arriving before GPUI attaches its
//! window-activation callback via `InstanceHandle::attach`.
//!
//! On Unix the same socket takes a chat from the learner's terminal (`connect_chat`): the line
//! `chat` instead of `show`, after which the connection stays open and is handed to
//! `InstanceHandle::attach_chat`. Only the learner's own account can open the socket.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The files in the data folder that tell a second launch where the running app listens.
pub(crate) const SOCKET_FILE: &str = "app.sock";
pub(crate) const MARKER_FILE: &str = "app.instance";

#[cfg(unix)]
const WAKE_MESSAGE: &str = "show\n";
#[cfg(unix)]
const CHAT_MESSAGE: &str = "chat\n";
#[cfg(unix)]
const ACK: &[u8] = b"ok\n";
const IO_TIMEOUT: Duration = Duration::from_millis(500);

type ShowCallback = Arc<dyn Fn() + Send + Sync>;
/// A terminal's open connection, after its `chat` line was answered.
#[cfg(unix)]
pub(crate) type ChatStream = std::os::unix::net::UnixStream;
#[cfg(unix)]
type ChatCallback = Arc<dyn Fn(ChatStream) + Send + Sync>;

#[derive(Default)]
struct WakeState {
	pending: bool,
	on_show: Option<ShowCallback>,
	/// Terminals that connected before the services were up.
	#[cfg(unix)]
	waiting_chats: Vec<ChatStream>,
	#[cfg(unix)]
	on_chat: Option<ChatCallback>,
}

/// Handle keeping the single-instance background listener and cleanup active until app exit.
pub(crate) struct InstanceHandle {
	stop: Arc<AtomicBool>,
	wake: Arc<Mutex<WakeState>>,
	path: PathBuf,
	#[cfg(not(unix))]
	port: u16,
	#[cfg(not(unix))]
	token: String,
}

impl InstanceHandle {
	/// Attaches the GPUI window-activation callback. If a wakeup arrived before GPUI finished
	/// starting, invokes `on_show` immediately.
	pub(crate) fn attach(&self, on_show: impl Fn() + Send + Sync + 'static) {
		let cb: ShowCallback = Arc::new(on_show);
		let had_pending = {
			let mut state = gs_base::locks::lock(&self.wake);
			state.on_show = Some(cb.clone());
			std::mem::take(&mut state.pending)
		};
		if had_pending {
			cb();
		}
	}

	/// Attaches what serves a terminal's chat, and hands it every terminal that connected before.
	#[cfg(unix)]
	pub(crate) fn attach_chat(&self, on_chat: impl Fn(ChatStream) + Send + Sync + 'static) {
		let cb: ChatCallback = Arc::new(on_chat);
		let waiting = {
			let mut state = gs_base::locks::lock(&self.wake);
			state.on_chat = Some(cb.clone());
			std::mem::take(&mut state.waiting_chats)
		};
		for stream in waiting {
			cb(stream);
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

/// Attempts to wake an already-running primary instance for `data_dir`. Never creates, unlinks,
/// or overwrites `<data>/app.sock` or `<data>/app.instance`.
pub(crate) fn try_handoff(data_dir: &Path) -> bool {
	#[cfg(unix)]
	{
		try_handoff_unix(data_dir)
	}
	#[cfg(not(unix))]
	{
		try_handoff_tcp(data_dir)
	}
}

/// Binds the single-instance listener for `data_dir` and immediately starts accepting wakeups on
/// a background thread. Call only after acquiring `data_lock::lock`.
pub(crate) fn bind(data_dir: &Path) -> Result<InstanceHandle, String> {
	std::fs::create_dir_all(data_dir).map_err(|err| format!("cannot prepare {}: {err}", data_dir.display()))?;
	#[cfg(unix)]
	{
		bind_unix(data_dir)
	}
	#[cfg(not(unix))]
	{
		bind_tcp(data_dir)
	}
}

fn dispatch_wake(wake: &Mutex<WakeState>) {
	let cb = {
		let mut state = gs_base::locks::lock(wake);
		if let Some(cb) = state.on_show.clone() {
			Some(cb)
		} else {
			state.pending = true;
			None
		}
	};
	if let Some(cb) = cb {
		cb();
	}
}

/// Hands a terminal's connection to the chat server, or keeps it until one attaches.
#[cfg(unix)]
fn dispatch_chat(wake: &Mutex<WakeState>, stream: ChatStream) {
	// A chat stays open for as long as the terminal does.
	let _ = stream.set_read_timeout(None);
	let _ = stream.set_write_timeout(None);
	let cb = {
		let mut state = gs_base::locks::lock(wake);
		match state.on_chat.clone() {
			Some(cb) => cb,
			None => {
				state.waiting_chats.push(stream);
				return;
			}
		}
	};
	cb(stream);
}

/// Opens a terminal's chat with the app running on `data_dir`. None when no app answers there, or
/// when the socket belongs to another account than the data folder does.
#[cfg(unix)]
pub(crate) fn connect_chat(data_dir: &Path) -> Option<ChatStream> {
	use std::io::Read as _;
	use std::os::unix::fs::MetadataExt as _;

	let sock = socket_path_for(data_dir);
	// The fallback path sits in a shared temp folder, where another account could leave a socket.
	if std::fs::metadata(&sock).ok()?.uid() != std::fs::metadata(data_dir).ok()?.uid() {
		eprintln!("[chat] {} belongs to another account, so it is not used", sock.display());
		return None;
	}
	let mut stream = ChatStream::connect(&sock).ok()?;
	let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
	let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
	stream.write_all(CHAT_MESSAGE.as_bytes()).ok()?;
	// Exactly the answer's bytes, so nothing the app sends after it is read here and lost.
	let mut ack = [0u8; ACK.len()];
	stream.read_exact(&mut ack).ok().filter(|()| ack == ACK)?;
	let _ = stream.set_read_timeout(None);
	let _ = stream.set_write_timeout(None);
	Some(stream)
}

#[cfg(unix)]
fn socket_path_for(data_dir: &Path) -> PathBuf {
	let direct = data_dir.join(SOCKET_FILE);
	// macOS Unix socket paths cap at 104 bytes; fall back to a short hashed path under tmp when deep.
	if direct.as_os_str().len() < 96 {
		return direct;
	}
	let key = gs_base::fsx::real_path(data_dir).unwrap_or_else(|| data_dir.to_path_buf());
	let digest = gs_base::hash::sha256_text(&key.to_string_lossy());
	std::env::temp_dir().join(format!("gs-inst-{}.sock", &digest[..16]))
}

#[cfg(unix)]
fn try_handoff_unix(data_dir: &Path) -> bool {
	let sock = socket_path_for(data_dir);
	let Ok(mut stream) = std::os::unix::net::UnixStream::connect(&sock) else {
		return false;
	};
	let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
	let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
	if stream.write_all(WAKE_MESSAGE.as_bytes()).is_err() {
		return false;
	}
	let mut ack = String::new();
	BufReader::new(&stream).read_line(&mut ack).is_ok() && ack.trim() == "ok"
}

#[cfg(unix)]
fn bind_unix(data_dir: &Path) -> Result<InstanceHandle, String> {
	let sock = socket_path_for(data_dir);
	if sock.exists() {
		gs_base::fsx::remove_leftover(&sock);
	}
	let listener = std::os::unix::net::UnixListener::bind(&sock).map_err(|err| format!("cannot bind instance socket {}: {err}", sock.display()))?;
	// A chat reads and writes the learner's lessons, so no other account may connect.
	{
		use std::os::unix::fs::PermissionsExt as _;
		if let Err(err) = std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o600)) {
			gs_base::fsx::remove_leftover(&sock);
			return Err(format!("cannot make instance socket {} private: {err}", sock.display()));
		}
	}
	let stop = Arc::new(AtomicBool::new(false));
	let wake = Arc::new(Mutex::new(WakeState::default()));
	let stop_flag = stop.clone();
	let wake_ref = wake.clone();
	std::thread::spawn(move || {
		for stream in listener.incoming() {
			if stop_flag.load(Ordering::SeqCst) {
				break;
			}
			let Ok(mut stream) = stream else { continue };
			let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
			let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
			let mut line = String::new();
			// A caller sends its one line and waits for the answer, so the reader holds nothing more.
			if BufReader::new(&stream).read_line(&mut line).is_err() {
				continue;
			}
			match line.trim() {
				"show" => {
					let _ = stream.write_all(ACK);
					dispatch_wake(&wake_ref);
				}
				"chat" if stream.write_all(ACK).is_ok() => dispatch_chat(&wake_ref, stream),
				_ => {}
			}
		}
	});
	Ok(InstanceHandle { stop, wake, path: sock })
}

#[cfg(not(unix))]
fn try_handoff_tcp(data_dir: &Path) -> bool {
	let marker = data_dir.join(MARKER_FILE);
	let Ok(contents) = std::fs::read_to_string(&marker) else {
		return false;
	};
	let Some((port_str, token)) = contents.trim().split_once(' ') else {
		return false;
	};
	let Ok(port) = port_str.parse::<u16>() else {
		return false;
	};
	let Ok(mut stream) = std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), IO_TIMEOUT) else {
		return false;
	};
	let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
	let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
	if stream.write_all(format!("{token}\n").as_bytes()).is_err() {
		return false;
	}
	let mut ack = String::new();
	BufReader::new(&stream).read_line(&mut ack).is_ok() && ack.trim() == "ok"
}

#[cfg(not(unix))]
fn bind_tcp(data_dir: &Path) -> Result<InstanceHandle, String> {
	let marker = data_dir.join(MARKER_FILE);
	let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|err| format!("cannot bind single-instance port: {err}"))?;
	let port = listener.local_addr().map_err(|err| format!("cannot read instance port: {err}"))?.port();
	let token = gs_base::ids::uuid();
	gs_base::fsx::write_text_atomic(&marker, &format!("{port} {token}\n"))
		.map_err(|err| format!("cannot write instance marker {}: {err}", marker.display()))?;
	let stop = Arc::new(AtomicBool::new(false));
	let wake = Arc::new(Mutex::new(WakeState::default()));
	let stop_flag = stop.clone();
	let wake_ref = wake.clone();
	let expected = token.clone();
	std::thread::spawn(move || {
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
				dispatch_wake(&wake_ref);
			}
		}
	});
	Ok(InstanceHandle { stop, wake, path: marker, port, token })
}

#[cfg(test)]
mod tests {
	use std::sync::mpsc;

	use super::*;

	#[test]
	fn primary_hands_off_second_launch_and_reclaims_after_drop() {
		let dir = std::env::temp_dir().join(format!("gs-inst-test-{}", gs_base::ids::uuid()));
		assert!(!try_handoff(&dir), "no primary running yet");
		let handle = bind(&dir).unwrap();
		let (tx, rx) = mpsc::channel();
		handle.attach(move || {
			let _ = tx.send(());
		});

		assert!(try_handoff(&dir), "second launch should hand off to primary");
		rx.recv_timeout(Duration::from_secs(2)).expect("primary did not receive show signal");

		drop(handle);
		std::thread::sleep(Duration::from_millis(50));
		assert!(!try_handoff(&dir), "dropped primary should no longer answer handoff");
		let next = bind(&dir).unwrap();
		drop(next);
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[test]
	fn wakeup_before_attach_is_accepted_immediately_and_latched_until_callback_attaches() {
		let dir = std::env::temp_dir().join(format!("gs-inst-latch-{}", gs_base::ids::uuid()));
		let handle = bind(&dir).unwrap();

		// Handoff succeeds immediately even before GPUI attaches its callback.
		assert!(try_handoff(&dir), "bound listener must accept immediately before attach");

		let (tx, rx) = mpsc::channel();
		handle.attach(move || {
			let _ = tx.send(());
		});
		rx.recv_timeout(Duration::from_secs(2)).expect("latched wakeup must fire on attach");

		// Subsequent handoffs continue firing the attached callback.
		assert!(try_handoff(&dir));
		rx.recv_timeout(Duration::from_secs(2)).expect("subsequent wakeup must fire");

		drop(handle);
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[cfg(unix)]
	#[test]
	fn the_socket_is_private_to_its_owner() {
		use std::os::unix::fs::PermissionsExt as _;

		let dir = std::env::temp_dir().join(format!("gs-inst-private-{}", gs_base::ids::uuid()));
		let handle = bind(&dir).unwrap();
		let mode = std::fs::metadata(socket_path_for(&dir)).unwrap().permissions().mode();
		assert_eq!(mode & 0o777, 0o600);
		drop(handle);
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[cfg(unix)]
	#[test]
	fn a_terminals_chat_stays_open_and_waits_for_its_server() {
		use std::io::Read as _;

		let dir = std::env::temp_dir().join(format!("gs-inst-chat-{}", gs_base::ids::uuid()));
		assert!(connect_chat(&dir).is_none(), "no app runs there yet");
		let handle = bind(&dir).unwrap();

		// Before the services are up the terminal is answered at once and kept.
		let mut early = connect_chat(&dir).expect("the bound listener answers a chat");
		let (tx, rx) = mpsc::channel();
		handle.attach_chat(move |stream| {
			let _ = tx.send(stream);
		});
		let mut served = rx.recv_timeout(Duration::from_secs(2)).expect("the kept terminal reaches the server");
		early.write_all(b"hello\n").unwrap();
		let mut heard = String::new();
		BufReader::new(&served).read_line(&mut heard).unwrap();
		assert_eq!(heard, "hello\n");
		served.write_all(b"hi").unwrap();
		let mut back = [0u8; 2];
		early.read_exact(&mut back).unwrap();
		assert_eq!(&back, b"hi", "nothing sent after the answer is lost");

		// A later terminal goes straight to the server, and a show still wakes the window.
		let _late = connect_chat(&dir).expect("a second terminal");
		rx.recv_timeout(Duration::from_secs(2)).expect("the second terminal is served");
		assert!(try_handoff(&dir));

		drop(handle);
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[cfg(unix)]
	#[test]
	fn try_handoff_never_unlinks_socket_when_peer_closes_without_ok_ack() {
		let dir = std::env::temp_dir().join(format!("gs-inst-noack-{}", gs_base::ids::uuid()));
		std::fs::create_dir_all(&dir).unwrap();
		let sock = socket_path_for(&dir);
		let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
		listener.set_nonblocking(true).unwrap();
		let accepted = Arc::new(AtomicBool::new(false));
		let accepted_peer = accepted.clone();
		let peer = std::thread::spawn(move || {
			let deadline = std::time::Instant::now() + Duration::from_secs(2);
			while std::time::Instant::now() < deadline {
				match listener.accept() {
					Ok((stream, _)) => {
						accepted_peer.store(true, Ordering::SeqCst);
						drop(stream);
						break;
					}
					Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
						std::thread::sleep(Duration::from_millis(5));
					}
					Err(_) => break,
				}
			}
		});
		assert!(!try_handoff(&dir), "closing peer without ok ack must not claim handoff");
		assert!(sock.exists(), "try_handoff must never unlink an existing socket");
		let _ = peer.join();
		assert!(accepted.load(Ordering::SeqCst), "try_handoff must actually connect to the peer socket");

		// Once data_lock is held, bind reclaims the stale socket cleanly.
		let handle = bind(&dir).unwrap();
		drop(handle);
		let _ = std::fs::remove_dir_all(&dir);
	}
}
