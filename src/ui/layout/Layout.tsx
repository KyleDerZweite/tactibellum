import type { ReactNode } from "react";
import type { PatchData } from "../../core/contracts/patch";
import { useWorkspace, type ReplayView } from "../workspace/store";
import { WorkspaceSearch } from "./WorkspaceSearch";

type ViewEntry = readonly [ReplayView, string];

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

function ViewTabs({
  label,
  className,
  views,
  view,
  onNavigate,
}: {
  label: string;
  className: string;
  views: readonly ViewEntry[];
  view: ReplayView;
  onNavigate: (view: ReplayView) => void;
}) {
  return (
    <nav aria-label={label} className={className}>
      <ul>
        {views.map(([id, name]) => (
          <li key={id}>
            <a
              href="#main"
              aria-current={view === id ? "page" : undefined}
              onClick={(event) => {
                event.preventDefault();
                onNavigate(id);
              }}
            >
              {name}
            </a>
          </li>
        ))}
      </ul>
    </nav>
  );
}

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
      <header className="masthead">
        <div className="topbar" data-view={view}>
          <a className="brand" href={import.meta.env.BASE_URL}>
            <span className="brand-name">Tactibellum</span>
            <span className="brand-tagline">Mechabellum analysis</span>
          </a>
          <ViewTabs
            label="Workspace views"
            className="primary-tabs"
            views={workspaceViews}
            view={view}
            onNavigate={navigate}
          />
          <div className="topbar-actions">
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
        </div>
        {replayName && (
          <div className="subbar" data-view={view}>
            <ViewTabs
              label="Replay views"
              className="secondary-tabs"
              views={replayViews}
              view={view}
              onNavigate={navigate}
            />
            <div className="subbar-replay">
              <span className="replay-name" title={replayName}>
                {replayName}
                {patch && ` · Patch ${patch}`}
              </span>
              {view !== "overview" && (
                <a
                  className="board-change-replay"
                  href="#replay-upload"
                  onClick={() => setView("overview")}
                >
                  Change replay
                </a>
              )}
            </div>
          </div>
        )}
      </header>
      <main id="main" tabIndex={-1} className="main-content" data-view={view}>
        {children}
      </main>
    </>
  );
}
