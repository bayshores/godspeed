//! The data-folder lock is held from the start, waits out a process that is still stopping, then
//! gives up. Works on Unix (directory lock) and Windows (`<data>/.lock` exclusive lock).

use std::fs::File;
#[cfg(windows)]
use std::fs::OpenOptions;

use gs_base::config::Paths;
use gs_base::{clock, data_lock, ids};

fn open_lock_handle(paths: &Paths) -> File {
	#[cfg(unix)]
	{
		File::open(&paths.data).unwrap()
	}
	#[cfg(windows)]
	{
		OpenOptions::new().read(true).write(true).create(true).truncate(false).open(paths.data.join(data_lock::LOCK_FILE)).unwrap()
	}
}

#[tokio::test]
async fn waits_for_a_stopping_server_then_gives_up() {
	let dir = std::env::temp_dir().join(format!("gs-data-lock-{}", ids::uuid()));
	let paths = Paths::new(dir.join("data"), dir.join("home"), dir.join("tmp"), dir.clone());
	let first = data_lock::lock(&paths).await.unwrap().expect("a missing folder is made and locked");
	assert!(open_lock_handle(&paths).try_lock().is_err(), "a second process starting at once finds it locked");
	drop(first);

	let other = open_lock_handle(&paths);
	other.lock().unwrap();
	let waiting = gs_base::tasks::spawn("test", {
		let paths = paths.clone();
		async move { data_lock::lock(&paths).await }
	});
	clock::sleep(300).await;
	assert!(!waiting.is_finished(), "waits while the other process holds it");
	drop(other);
	let held = waiting.await.unwrap().unwrap().expect("taken once the other process exits");

	let waiting = gs_base::tasks::spawn("test", {
		let paths = paths.clone();
		async move { data_lock::lock(&paths).await }
	});
	clock::sleep(300).await;
	clock::advance(3000);
	assert!(waiting.await.unwrap().is_err(), "gives up on a process that keeps it");
	drop(held);
	std::fs::remove_dir_all(&dir).unwrap();
}
