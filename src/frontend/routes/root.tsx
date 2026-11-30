import { useEffect, type ReactNode } from "react";
import { Outlet } from "react-router";
import type { BootInfo } from "@/shared/core";
import { showsWelcome, useBoot } from "@/frontend/components/boot";
import { DesktopEnv } from "@/frontend/components/desktop-env";
import { ServerEventsProvider } from "@/frontend/components/server-events";
import { SettingsProvider } from "@/frontend/components/settings-context";
import { TurnsRunningProvider } from "@/frontend/components/turns-running";
import { AppearanceProvider } from "@/frontend/components/settings/appearance";
import { SpaceProvider } from "@/frontend/components/space-context";
import { VaultProvider } from "@/frontend/components/vault/vault-context";
import { AgentFolderProvider } from "@/frontend/components/agent-folder/agent-folder-context";
import { AgentSetupProvider } from "@/frontend/components/agent-setup/agent-setup-context";
import { OpenDeadlinesProvider } from "@/frontend/components/use-open-deadlines";
import { ProposalsProvider } from "@/frontend/components/proposals/proposals-context";
import { AppShell } from "@/frontend/components/app-shell";
import { ActivityProvider } from "@/frontend/components/activity-dock";
import UpdateBanner from "@/frontend/components/update-banner";
import { UpdateStateProvider } from "@/frontend/components/settings/update-settings";
import { SoundProvider } from "@/frontend/components/sounds";
import { NoiseProvider } from "@/frontend/components/noise";
import { Onboarding } from "@/frontend/components/onboarding/onboarding";
import { RestartNotice } from "@/frontend/components/restart-notice";
import { PeekSheet } from "@/frontend/components/strip/peek-sheet";
import { WhatsNew } from "@/frontend/components/whats-new";
import { FolderNotice } from "@/frontend/components/agent-folder/folder-notice";
import { OldSetupNotice } from "@/frontend/components/agent-folder/old-setup";
import { PageTitle } from "./page-title";

/** Around every screen: what the app stands on, the app frame (or the onboarding on first launch)
 *  and the notices. */
export function Root() {
	const { boot } = useBoot();
	const welcome = showsWelcome(boot);
	// The desktop window stays hidden until this first real screen is drawn
	// (main.tsx renders only once /api/boot has answered). AppearanceProvider's
	// effect runs first, so the window shows with the saved colors.
	useEffect(() => window.lh?.showWindow?.(), []);
	return (
		<Providers boot={boot}>
			<UpdateStateProvider>
				<div className="flex h-dvh flex-col">
					<ActivityProvider>
						<SoundProvider>
							{boot.onboarding ? (
								<>
									<PageTitle />
									<Onboarding />
								</>
							) : (
								<NoiseProvider>
									<AppShell welcome={welcome} whatsNewSince={welcome ? boot.whatsNewSince : null}>
										<Outlet />
									</AppShell>
								</NoiseProvider>
							)}
						</SoundProvider>
					</ActivityProvider>
				</div>
				{/* Auto-update banner (pushed by the desktop shell) and the restart notice. */}
				<PeekSheet>
					<UpdateBanner />
					{boot.firstLoad === "restarted" && <RestartNotice />}
					{!boot.onboarding && <OldSetupNotice />}
				</PeekSheet>
				{/* "What's new" after an update (after the welcome screen when it
				    shows); Settings reopens it. */}
				{!boot.onboarding && <WhatsNew since={welcome ? null : boot.whatsNewSince} />}
				{boot.folderNotice && <FolderNotice agent={boot.folderNotice} afterWelcome={welcome} />}
			</UpdateStateProvider>
		</Providers>
	);
}

/** What the app stands on: the desktop marks, the server's events (the top bar, dock and pages all
 *  subscribe), settings, the turns running, the agent's folder and setup, spaces, the look, the
 *  notes folder and the open deadlines. */
function Providers({ boot, children }: { boot: BootInfo; children: ReactNode }) {
	return (
		<>
			<DesktopEnv />
			<ServerEventsProvider>
				<SettingsProvider boot={boot}>
					<TurnsRunningProvider>
						<AgentFolderProvider>
							<AgentSetupProvider>
								<SpaceProvider initialActive={boot.activeSpace} initialSpaces={boot.spaces}>
									<AppearanceProvider initial={boot.appearance}>
										<VaultProvider>
											<OpenDeadlinesProvider>
												<ProposalsProvider>{children}</ProposalsProvider>
											</OpenDeadlinesProvider>
										</VaultProvider>
									</AppearanceProvider>
								</SpaceProvider>
							</AgentSetupProvider>
						</AgentFolderProvider>
					</TurnsRunningProvider>
				</SettingsProvider>
			</ServerEventsProvider>
		</>
	);
}
