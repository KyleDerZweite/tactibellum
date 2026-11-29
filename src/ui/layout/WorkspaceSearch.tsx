import { useEffect, useId, useMemo, useRef, useState } from "react";
import type { PatchData } from "../../core/contracts/patch";
import type { ArmoryUnit } from "../../core/game-data/armory";
import { TechnologyIcon, UnitIcon } from "../icons";
import { useWorkspace, type ReplayView } from "../workspace/store";

type SearchResult =
  | { type: "view"; id: ReplayView; label: string }
  | { type: "unit"; unit: ArmoryUnit; label: string }
  | { type: "tech"; unit: ArmoryUnit; techId: string; label: string };

const normalize = (value: string) =>
  value
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, " ")
    .trim();

function search(
  units: ArmoryUnit[],
  views: readonly (readonly [ReplayView, string])[],
  query: string,
) {
  const needle = normalize(query);
  const entries: SearchResult[] = views.map(([id, label]) => ({
    id,
    label,
    type: "view",
  }));
  if (!needle) return entries;
  for (const unit of units) {
    entries.push({ type: "unit", unit, label: unit.name });
    for (const [techId, tech] of Object.entries(unit.techs)) {
      entries.push({ type: "tech", unit, techId, label: tech.name });
    }
  }
  return entries
    .map((entry) => {
      const label = normalize(entry.label);
      const terms =
        entry.type === "tech"
          ? `${label} ${normalize(entry.unit.name)}`
          : label;
      const match = needle.split(" ").every((word) => terms.includes(word));
      const score = !match
        ? 0
        : label === needle
          ? 3
          : label.startsWith(needle)
            ? 2
            : 1;
      return { entry, score };
    })
    .filter(({ score }) => score > 0)
    .sort(
      (a, b) => b.score - a.score || a.entry.label.localeCompare(b.entry.label),
    )
    .slice(0, 24)
    .map(({ entry }) => entry);
}

export function WorkspaceSearch({
  views,
  patch,
  onNavigate,
}: {
  views: readonly (readonly [ReplayView, string])[];
  patch?: PatchData;
  onNavigate: (view: ReplayView) => void;
}) {
  const [query, setQuery] = useState("");
  const [loader, setLoader] =
    useState<typeof import("../../core/game-data/armory")>();
  const [loadError, setLoadError] = useState(false);
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const results = useRef<HTMLUListElement>(null);
  const titleId = useId();
  const openReference = useWorkspace((state) => state.openUnitReference);
  const units = useMemo(
    () => (patch && loader ? Object.values(loader.armoryUnits(patch)) : []),
    [loader, patch],
  );
  const matches = search(units, views, query);

  useEffect(() => {
    const element = dialog.current;
    function shortcut(event: KeyboardEvent) {
      if (!(event.metaKey || event.ctrlKey) || event.key.toLowerCase() !== "k")
        return;
      if (!element || (!element.open && document.querySelector("dialog[open]")))
        return;
      event.preventDefault();
      if (!element.open) element.showModal();
      input.current?.focus();
    }
    window.addEventListener("keydown", shortcut);
    return () => window.removeEventListener("keydown", shortcut);
  }, []);

  function loadCatalog() {
    if (loader || !patch) return;
    setLoadError(false);
    void import("../../core/game-data/armory").then(setLoader, () =>
      setLoadError(true),
    );
  }

  function activate(result: SearchResult) {
    dialog.current?.close();
    if (result.type === "view") onNavigate(result.id);
    else {
      openReference(result.unit.id, patch, {
        techId: result.type === "tech" ? result.techId : undefined,
      });
      document.getElementById("main")?.focus();
    }
  }

  return (
    <>
      <button
        className="workspace-search-trigger"
        type="button"
        aria-haspopup="dialog"
        aria-keyshortcuts="Control+k Meta+k"
        title="Search workspace (Ctrl or ⌘ + K)"
        onClick={() => {
          dialog.current?.showModal();
          input.current?.focus();
        }}
      >
        <svg
          aria-hidden="true"
          viewBox="0 0 24 24"
          width="18"
          height="18"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.8"
        >
          <circle cx="10.5" cy="10.5" r="5.75" />
          <path d="m15 15 5 5" />
        </svg>
        Search
      </button>
      <dialog
        className="workspace-search"
        ref={dialog}
        aria-labelledby={titleId}
        onClose={() => setQuery("")}
        onClick={(event) => {
          if (event.target !== event.currentTarget) return;
          const { left, right, top, bottom } =
            event.currentTarget.getBoundingClientRect();
          if (
            event.clientX < left ||
            event.clientX > right ||
            event.clientY < top ||
            event.clientY > bottom
          )
            event.currentTarget.close();
        }}
        onKeyDown={(event) => {
          if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
          const buttons = Array.from(
            results.current?.querySelectorAll("button") ?? [],
          );
          const current = buttons.indexOf(
            document.activeElement as HTMLButtonElement,
          );
          const next =
            event.key === "ArrowDown"
              ? buttons[current + 1]
              : (buttons[current - 1] ?? input.current);
          if (next) {
            event.preventDefault();
            next.focus();
          }
        }}
      >
        <div className="workspace-search-heading">
          <h2 id={titleId}>Search workspace</h2>
          <button type="button" onClick={() => dialog.current?.close()}>
            Close
          </button>
        </div>
        <form
          role="search"
          onSubmit={(event) => {
            event.preventDefault();
            if (matches[0]) activate(matches[0]);
          }}
        >
          <input
            ref={input}
            aria-label="Search units, technologies and views"
            type="search"
            placeholder="Unit, technology or view"
            value={query}
            onFocus={loadCatalog}
            onChange={(event) => setQuery(event.currentTarget.value)}
          />
        </form>
        {loadError && (
          <p role="status">
            Unit search is unavailable. Reopen search to retry.
          </p>
        )}
        {!loadError && patch && !loader && query && (
          <p role="status">Loading units…</p>
        )}
        {(loader || !patch) && !matches.length && (
          <p role="status">No matches.</p>
        )}
        <ul ref={results} className="workspace-search-results">
          {matches.map((result) => {
            const key =
              result.type === "view"
                ? result.id
                : `${result.unit.id}/${result.type === "unit" ? "" : result.techId}`;
            return (
              <li key={key}>
                <button type="button" onClick={() => activate(result)}>
                  <span className="workspace-search-label">
                    {result.type === "unit" && (
                      <UnitIcon
                        className="catalog-icon"
                        unitId={result.unit.id}
                        size={20}
                      />
                    )}
                    {result.type === "tech" && (
                      <TechnologyIcon
                        className="catalog-icon"
                        name={result.label}
                        size={20}
                      />
                    )}
                    {result.label}
                  </span>
                  <small>
                    {result.type === "view"
                      ? "View"
                      : result.type === "tech"
                        ? result.unit.name
                        : "Unit"}
                  </small>
                </button>
              </li>
            );
          })}
        </ul>
      </dialog>
    </>
  );
}
