import type { ReactNode } from "react";
import type { PatchData } from "../../core/contracts/patch";
import { useWorkspace, type ReplayView } from "../workspace/store";
import { WorkspaceSearch } from "./WorkspaceSearch";

const workspaceViews = [
  ["overview", "Overview"],
  ["planner", "Analysis Board"],
  ["units", "Unit reference"],
  ["counters", "Counter analysis"],
] as const;

const replayViews = [
  ["board", "Tactical Board"],
  ["charts", "Economy & Graphs"],
  ["findings", "Rule Findings"],
  ["action-log", "Action Log"],
  ["raw-json", "Raw JSON"],
] as const;

export function Layout({
  children,
  replayName,
  patch,
  searchPatch,
}: {
  children: ReactNode;
  replayName?: string;
  patch?: string;
  searchPatch?: PatchData;
}) {
  const view = useWorkspace((state) => state.view);
  const setView = useWorkspace((state) => state.setView);
  const views = replayName
    ? [...workspaceViews, ...replayViews]
    : workspaceViews;

  function navigate(next: ReplayView) {
    setView(next);
    document.getElementById("main")?.focus();
  }

  return (
    <>
      <a className="skip-link" href="#main">
        Skip to content
      </a>
      <header className="topbar" data-view={view}>
        <a className="brand" href={import.meta.env.BASE_URL}>
          Tactibellum
        </a>
        {replayName && (
          <span className="replay-name" title={replayName}>
            {replayName}
            {patch && ` · Patch ${patch}`}
          </span>
        )}
        <div className="topbar-actions">
          {view !== "overview" && replayName && (
            <a
              className="board-change-replay"
              href="#replay-upload"
              onClick={() => setView("overview")}
            >
              Change replay
            </a>
          )}
          <WorkspaceSearch
            views={views}
            patch={searchPatch}
            onNavigate={navigate}
          />
          <a
            className="source-link"
            href="https://github.com/KyleDerZweite/tactibellum"
          >
            GitHub
          </a>
        </div>
      </header>
      <div className="workspace">
        <aside className="sidebar">
          <nav aria-label="Workspace views">
            <ul className="view-list">
              {views.map(([id, label]) => (
                <li key={id}>
                  <a
                    href="#main"
                    aria-current={view === id ? "page" : undefined}
                    onClick={(event) => {
                      event.preventDefault();
                      navigate(id);
                    }}
                  >
                    {label}
                  </a>
                </li>
              ))}
            </ul>
          </nav>
        </aside>
        <main id="main" tabIndex={-1} className="main-content" data-view={view}>
          {children}
        </main>
      </div>
    </>
  );
}
