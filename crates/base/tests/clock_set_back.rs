//! The computer's clock is set back while waits run. One test in its own file, because the clock is
//! shared by the whole binary.

use gs_base::clock;

const DAY_MS: i64 = 24 * 60 * 60_000;

#[tokio::test]
#[expect(clippy::disallowed_methods, reason = "a real wait, which the app clock under test cannot stretch")]
async fn a_wait_of_some_length_ends_on_time_and_one_for_a_time_of_day_waits_for_it() {
	let length = gs_base::tasks::spawn("test", clock::sleep(100));
	let time_of_day = gs_base::tasks::spawn("test", clock::sleep_until(clock::now_ms() + 10_000));
	// Lets both start before the clock moves.
	tokio::time::sleep(std::time::Duration::from_millis(20)).await;
	clock::advance(-DAY_MS);
	tokio::time::timeout(std::time::Duration::from_secs(10), length).await.expect("the sleep waits for the old time").unwrap();
	assert!(!time_of_day.is_finished(), "that time is a day off now");
	clock::advance(DAY_MS + 10_000);
	time_of_day.await.unwrap();
}
