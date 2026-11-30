import { useLocation } from "react-router";
import { KeyboardShortcuts } from "@/frontend/components/keyboard-shortcuts";
import { RuleNotice } from "@/frontend/components/rule-notice";
import { SpaceNotice } from "@/frontend/components/space-notice";
import { FilesNotice } from "@/frontend/components/files-notice";
import { VaultNotice } from "@/frontend/components/vault/vault-notice";
import { Travel } from "@/frontend/components/travel/travel";
import { pagePlace } from "@/frontend/components/travel/travel-model";
import { useSpaces } from "@/frontend/components/space-context";
import { ActiveSpaceRecordProvider } from "@/frontend/components/files/space-record";
import { FileTreeProvider } from "@/frontend/components/files/file-tree-context";
import { FileTreeDrawer } from "@/frontend/components/files/file-tree-drawer";
import { ProgressProvider } from "@/frontend/components/use-progress";
import { ActiveSpaceSheetsProvider } from "@/frontend/components/cheat-sheet/space-sheets";
import { TeacherProvider } from "@/frontend/components/teacher/teacher-provider";
import { Welcome } from "@/frontend/components/welcome/welcome";
import { AppBar } from "@/frontend/components/app-bar";
import { Strip } from "@/frontend/components/strip/strip";
import { FollowSlip } from "@/frontend/components/teacher/follow-slip";
import { BarSlotsProvider } from "@/frontend/components/top-bar/bar-slots";
import { SearchLessons } from "@/frontend/components/search-lessons";
import { ReadNotice } from "@/frontend/components/work/read-notice";
import { MagnifiedPage, MagnifierProvider } from "@/frontend/components/magnifier/magnifier";

/** The window's page: a page change travels (travel.tsx). */
function PageTravel({ children }: { children: React.ReactNode }) {
	const { pathname } = useLocation();
	const { spaces, active } = useSpaces();
	return <Travel place={pagePlace(pathname, active, spaces)}>{children}</Travel>;
}

/** The app frame: the top bar over the page, and the welcome screen over
 *  everything at launch. Rendered once by src/frontend/routes/root.tsx. */
export function AppShell({
	children,
	welcome,
	whatsNewSince,
}: {
	children: React.ReactNode;
	welcome: boolean;
	whatsNewSince: string | null;
}) {
	return (
		<>
			{/* The active space's record, progress and sheets, read once for every page that shows
			    them, so a page opens with them drawn. */}
			<ActiveSpaceRecordProvider>
				<ProgressProvider>
					<ActiveSpaceSheetsProvider>
						{/* Around the welcome screen and the notices too: they say the teacher's name. */}
						<TeacherProvider>
							<FileTreeProvider>
								<Welcome initialOpen={welcome} whatsNewSince={whatsNewSince} />
								{/* The page puts its own words into the top bar. */}
								<BarSlotsProvider>
									<a href="#lh-page" className="lh-btn sr-only focus:not-sr-only focus:fixed focus:top-1.5 focus:left-1.5 focus:z-(--lh-z-dialog)">
										Skip to the page
									</a>
									<MagnifierProvider>
										<AppBar />
										{/* The strip keeps the window's right edge, the teacher's open panel pushes the page further left
										    (teacher-panel.tsx sets the var), the file tree drawer pushes it right (file-tree-drawer.tsx),
										    and Follow's slip lifts its foot (follow-slip.tsx). */}
										<main
											id="lh-page"
											tabIndex={-1}
											className="lh-dots min-h-0 min-w-0 flex-1 pl-[var(--lh-left-dock-push,0px)] pr-[calc(var(--lh-dock-push,0px)+var(--lh-strip))] pb-[var(--lh-follow-push,0px)] transition-[padding] duration-(--lh-dur) ease-(--lh-ease-out)"
										>
											<MagnifiedPage>
												<PageTravel>{children}</PageTravel>
											</MagnifiedPage>
										</main>
									</MagnifierProvider>
								</BarSlotsProvider>
								<FileTreeDrawer />
								<ReadNotice />
								<SpaceNotice />
								<RuleNotice />
								<FilesNotice />
								<VaultNotice />
								{/* Outside the page, so a pinch never magnifies it. */}
								<FollowSlip />
								{/* Last, so the keyboard goes from it into its peek, which root.tsx draws next. */}
								<Strip />
							</FileTreeProvider>
						</TeacherProvider>
					</ActiveSpaceSheetsProvider>
				</ProgressProvider>
			</ActiveSpaceRecordProvider>
			{/* The single document-level keydown listener: window-level, so its
			    place in the tree only matters for the events it dispatches. */}
			<KeyboardShortcuts />
			<SearchLessons />
		</>
	);
}
