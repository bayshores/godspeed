import { useEffect } from "react";
import { useGuardedAction } from "@/frontend/components/use-guarded-action";
import { jsonInit, send } from "@/frontend/lib/api";

/** Stop a running chat turn, shared by Activity's "You asked" rows and Follow's slip.
 *  Resets any prior error when `chatId` changes or the turn stops being active. */
export function useStopTurn(chatId: string | null, active = true) {
	const { busy, error, run, reset } = useGuardedAction();
	useEffect(() => {
		if (!active) reset();
	}, [active, chatId, reset]);
	const stop = () => {
		if (!chatId) return;
		void run(async () => {
			const { error: failed, status } = await send("/api/activity/abort", jsonInit("POST", { kind: "turn", id: chatId }));
			// Not found / not running: it already ended, which is what Stop wants.
			return status === 404 || status === 409 ? null : failed;
		});
	};
	return { busy, error, stop };
}
