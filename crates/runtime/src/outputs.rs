//! Reading what a started program prints until it ends, though something it left running may hold
//! its outputs open for good.

use gs_base::clock;
use tokio::io::{AsyncRead, AsyncReadExt};

/// How long the outputs of a program that ended are still read from: what it left running outside
/// its own group may hold them open for good.
const LINGER_MS: i64 = 1000;

/// Gives `take` each piece `pipe` gives, until it closes.
pub(crate) async fn drain(mut pipe: impl AsyncRead + Unpin, mut take: impl FnMut(&[u8])) {
	let mut chunk = vec![0u8; 16 * 1024];
	// A pipe that breaks has given what it had.
	while let Ok(read @ 1..) = pipe.read(&mut chunk).await {
		take(&chunk[..read]);
	}
}

/// What `ended` gives, with the program's outputs read by `read` meanwhile and for a moment after,
/// which is not counted against the limit. `ended` waits for the program's end and drops it, as
/// `AgentProcess::run_to_end` does. None when that took over `limit_ms`: `ended` is then dropped.
pub(crate) async fn until_ended<T>(limit_ms: i64, ended: impl Future<Output = T>, read: impl Future<Output = ()>) -> Option<T> {
	let mut read = std::pin::pin!(read);
	let status = clock::within(limit_ms, async {
		let mut ended = std::pin::pin!(ended);
		tokio::select! {
			status = &mut ended => (status, false),
			() = &mut read => (ended.await, true),
		}
	})
	.await;
	if matches!(status, Some((_, false))) {
		clock::within(LINGER_MS, &mut read).await;
	}
	status.map(|(status, _)| status)
}
