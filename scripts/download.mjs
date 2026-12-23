/**
 * download.mjs: downloads one file for the fetch and packaging scripts, and tries again when the network or the server fails.
 */

/** The waits between tries, long enough together to sit out a server's short outage. After the last one the download has failed. */
const WAITS_MS = [2_000, 5_000, 10_000, 30_000, 60_000];

/**
 * The bytes at `url`, or an error that names it. A network error and a 429 or 5xx answer are tried
 * again, with a line in the log under `tag`. Any other answer would be the same the next time.
 * @param {string} tag
 * @param {string} url
 */
export async function download(tag, url) {
	for (let tries = 0; ; tries += 1) {
		let problem;
		let mayPass = true;
		try {
			const res = await fetch(url);
			if (res.ok) return Buffer.from(await res.arrayBuffer());
			problem = `HTTP ${res.status}`;
			mayPass = res.status === 429 || res.status >= 500;
		} catch (error) {
			// fetch says only "fetch failed" and keeps the reason in its cause, which may hold just a code.
			problem = error.cause?.message || error.cause?.code || error.message;
		}
		const wait = WAITS_MS[tries];
		if (!mayPass || wait === undefined) throw new Error(`${url}: ${problem}`);
		console.log(`[${tag}] ${url}: ${problem}. Trying again in ${wait / 1000} seconds.`);
		await new Promise((resolve) => setTimeout(resolve, wait));
	}
}
