/** Follow: whether the window goes where the agent works. The learner's
 *  choice is kept in browser storage; while it is on, typing or an open
 *  dialog makes it wait. */

import { useCallback, useEffect, useRef, useState } from "react";
import { readStorage, writeStorage } from "@/frontend/lib/storage";
import { FOLLOW_DEFAULT, FOLLOW_KEY, followReducer, parseFollow, type FollowEvent, type FollowState } from "./follow";
import { dialogOpen } from "./dom";

export function useFollow() {
	// Read browser storage synchronously so the first paint matches the learner's choice.
	const [followOn, setFollowOn] = useState(() => parseFollow(readStorage(FOLLOW_KEY)));
	// The tour reads the state between renders, so it lives in a ref.
	const followRef = useRef<FollowState>({ ...FOLLOW_DEFAULT, on: followOn });
	const dispatchFollow = useCallback((e: FollowEvent) => {
		const next = followReducer(followRef.current, e);
		followRef.current = next;
		setFollowOn(next.on);
	}, []);
	const setFollow = useCallback(
		(on: boolean) => {
			writeStorage(FOLLOW_KEY, on ? "1" : "0");
			dispatchFollow({ type: "toggle", on });
		},
		[dispatchFollow],
	);
	// While Follow is on, note when the learner types or opens/closes a dialog.
	useEffect(() => {
		if (!followOn) return;
		const typed = () => dispatchFollow({ type: "busy", at: Date.now(), why: "type" });
		document.addEventListener("input", typed, true);
		let wasOpen = dialogOpen();
		if (wasOpen) dispatchFollow({ type: "busy", at: Date.now(), why: "dialog" });
		const observer =
			typeof MutationObserver === "function" && document.body
				? new MutationObserver(() => {
						const nowOpen = dialogOpen();
						if (nowOpen || wasOpen) dispatchFollow({ type: "busy", at: Date.now(), why: "dialog" });
						wasOpen = nowOpen;
					})
				: null;
		observer?.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["role"] });
		return () => {
			document.removeEventListener("input", typed, true);
			observer?.disconnect();
		};
	}, [followOn, dispatchFollow]);
	return { followRef, followOn, dispatchFollow, setFollow };
}
