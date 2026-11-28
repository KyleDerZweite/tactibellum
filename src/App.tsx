import { lazy, Suspense, useEffect, useMemo, useRef, useState } from "react";
import { analyzeMatch } from "./core/analytics";
import type { BoardHighlight } from "./core/contracts/board";
import { scenarioPrefix, type Scenario } from "./core/contracts/scenario";
import type { PatchData } from "./core/contracts/patch";
import {
  countSquads,
  countersPrefix,
  maxSquads,
  type Composition,
} from "./core/counters/composition";
import { hasStandardBoard } from "./core/geometry";
import { MAX_REPLAY_BYTES, parseRawReplay } from "./core/parser";
import { scenarioFromReplay } from "./core/scenario/fromReplay";
import { reconstructMatch } from "./core/state";
import type { CounterSession } from "./ui/armory/CounterAnalysis";
import { RuleFindings } from "./ui/findings/RuleFindings";
import { Layout } from "./ui/layout/Layout";
import { ReplayUpload } from "./ui/upload/ReplayUpload";
import { ActionLog, MatchOverview, RawJson } from "./ui/workspace/ReplayViews";
import { WinnerControl } from "./ui/workspace/WinnerControl";
import { patchFor } from "./ui/workspace/patches";
import { useWorkspace, type ReplayView } from "./ui/workspace/store";

const TacticalBoard = lazy(() =>
  import("./ui/board/TacticalBoard").then(({ TacticalBoard }) => ({
    default: TacticalBoard,
  })),
);

const AnalysisCharts = lazy(() =>
  import("./ui/charts/AnalysisCharts").then(({ AnalysisCharts }) => ({
    default: AnalysisCharts,
  })),
);

const PlannerWorkspace = lazy(() =>
  import("./ui/workspace/PlannerWorkspace").then(({ PlannerWorkspace }) => ({
    default: PlannerWorkspace,
  })),
);

const UnitReference = lazy(() =>
  import("./ui/armory/UnitReference").then(({ UnitReference }) => ({
    default: UnitReference,
  })),
);
const CounterAnalysis = lazy(() =>
  import("./ui/armory/CounterAnalysis").then(({ CounterAnalysis }) => ({
    default: CounterAnalysis,
  })),
);

export function App() {
  const match = useWorkspace((state) => state.match);
  const patch = useWorkspace((state) => state.patch);
  const unitId = useWorkspace((state) => state.referenceUnitId);
  const referenceTarget = useWorkspace((state) => state.referenceTarget);
  const referencePatch = useWorkspace((state) => state.referencePatch);
  const openUnitReference = useWorkspace((state) => state.openUnitReference);
  const view = useWorkspace((state) => state.view);
  const selectedRound = useWorkspace((state) => state.selectedRound);
  const boardHighlight = useWorkspace((state) => state.boardHighlight);
  const openMatch = useWorkspace((state) => state.openMatch);
  const showBoardRound = useWorkspace((state) => state.showBoardRound);
  const setView = useWorkspace((state) => state.setView);
  const setWinner = useWorkspace((state) => state.setWinner);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const latestRequest = useRef(0);
  const replayName = match?.meta.fileName;
  const [defaultPatch] = useState(() => patchFor());
  const [counterSession, setCounterSession] = useState<
    CounterSession | undefined
  >(() => defaultPatch && { patch: defaultPatch, army: {} });
  const unitPatch = referencePatch ?? defaultPatch;
  const [scenario, setScenario] = useState<Scenario | undefined>(
    () =>
      defaultPatch && {
        version: 1,
        patchVersion: defaultPatch.version,
        units: [],
      },
  );
  const [plannerNotice, setPlannerNotice] = useState("");
  const [plannerSession, setPlannerSession] = useState(0);
  const [importError, setImportError] = useState("");
  const scenarioPatchVersion = scenario?.patchVersion;
  const scenarioPatch = useMemo(() => {
    if (!scenarioPatchVersion) return undefined;
    if (scenarioPatchVersion === defaultPatch?.version) return defaultPatch;
    const candidate = patchFor(scenarioPatchVersion);
    return candidate?.version === scenarioPatchVersion ? candidate : undefined;
  }, [defaultPatch, scenarioPatchVersion]);

  useEffect(() => {
    let active = true;
    async function receiveLink() {
      const fragment = location.hash;
      if (fragment.startsWith(countersPrefix)) {
        if (!defaultPatch) return;
        try {
          const version = fragment
            .slice(countersPrefix.length)
            .split(";", 1)[0];
          const linkedPatch =
            version === defaultPatch.version ? defaultPatch : patchFor(version);
          if (!linkedPatch || linkedPatch.version !== version)
            throw new Error(
              "This counter link requires a catalog that is unavailable.",
            );
          const { decodeCounters } = await import("./core/counters");
          if (!active || location.hash !== fragment) return;
          setCounterSession({
            patch: linkedPatch,
            army: decodeCounters(fragment, linkedPatch),
          });
        } catch (error) {
          if (!active || location.hash !== fragment) return;
          setCounterSession({
            patch: defaultPatch,
            army: {},
            notice:
              error instanceof Error
                ? error.message
                : "Could not open the counter link.",
          });
        }
        setView("counters");
        return;
      }
      if (!fragment.startsWith(scenarioPrefix)) return;
      try {
        const { decodeScenario } = await import("./core/scenario/share");
        if (!active || location.hash !== fragment) return;
        setScenario(decodeScenario(fragment));
        setPlannerNotice("");
        setPlannerSession((session) => session + 1);
      } catch (error) {
        if (!active || location.hash !== fragment) return;
        setPlannerNotice(
          error instanceof Error ? error.message : "Could not open board link.",
        );
      }
      setView("planner");
    }
    void receiveLink();
    window.addEventListener("hashchange", receiveLink);
    return () => {
      active = false;
      window.removeEventListener("hashchange", receiveLink);
    };
  }, [defaultPatch, setView]);
  const analysisView = view === "charts" || view === "findings";
  const report = useMemo(
    () =>
      analysisView && match && patch ? analyzeMatch(match, patch) : undefined,
    [analysisView, match, patch],
  );

  function showCounters(
    nextPatch: PatchData,
    army: Composition,
    notice?: string,
  ) {
    setCounterSession({ patch: nextPatch, army, notice });
    setView("counters");
    document.getElementById("main")?.focus();
  }

  function analyzeUnits(
    nextPatch: PatchData,
    units: readonly { unitId: string }[],
    source: string,
  ) {
    const { army, skipped } = countSquads(units, nextPatch);
    const note = skipped
      ? ` ${skipped} squads with unknown IDs or quantities over ${maxSquads} were skipped.`
      : "";
    showCounters(nextPatch, army, `Loaded ${source}.${note}`);
  }

  const replayRound = match?.rounds.find(
    ({ roundNumber }) => roundNumber === selectedRound,
  );

  function goToRound(roundNumber: number, highlight?: BoardHighlight) {
    showBoardRound(roundNumber, highlight);
    document.getElementById("main")?.focus();
  }

  function editReplayRound() {
    if (!match || !patch || selectedRound === undefined) return;
    try {
      const imported = scenarioFromReplay(match, selectedRound, patch.version);
      const skipped = imported.skipped
        ? ` ${imported.skipped} units with unsupported records were skipped.`
        : "";
      setScenario(imported.scenario);
      setPlannerNotice(
        `Copied round ${selectedRound} into an editable board using catalog ${patch.version}.${skipped}`,
      );
      setPlannerSession((session) => session + 1);
      setImportError("");
      setView("planner");
      document.getElementById("main")?.focus();
    } catch (error) {
      setImportError(
        error instanceof Error ? error.message : "Could not copy this round.",
      );
    }
  }

  async function load(
    fileName: string,
    read: () => Promise<string | Uint8Array>,
    destination?: ReplayView,
  ) {
    const request = ++latestRequest.current;
    setLoading(true);
    setError("");
    try {
      const input = await read();
      if (request !== latestRequest.current) return;
      const raw = parseRawReplay(input, fileName);
      const patch = patchFor(raw.version);
      openMatch(reconstructMatch(raw, patch), raw, patch, destination);
    } catch (cause) {
      if (request === latestRequest.current)
        setError(
          cause instanceof Error
            ? cause.message
            : "The replay could not be opened.",
        );
    } finally {
      if (request === latestRequest.current) setLoading(false);
    }
  }

  return (
    <Layout
      replayName={replayName}
      patch={match?.meta.gameVersion}
      searchPatch={defaultPatch}
    >
      {view === "units" && unitPatch ? (
        <Suspense fallback={<p role="status">Loading the unit reference…</p>}>
          <UnitReference
            patch={unitPatch}
            selectedId={unitId ?? ""}
            target={referenceTarget}
            onSelect={(id) => openUnitReference(id, unitPatch)}
            onAnalyze={(id) => showCounters(unitPatch, { [id]: 1 })}
          />
        </Suspense>
      ) : view === "counters" && counterSession ? (
        <Suspense fallback={<p role="status">Loading counter analysis…</p>}>
          <CounterAnalysis
            session={counterSession}
            onChange={(army) => setCounterSession({ ...counterSession, army })}
            onInspect={(id, nextPatch) => {
              openUnitReference(id, nextPatch, {});
              document.getElementById("main")?.focus();
            }}
          />
        </Suspense>
      ) : view === "planner" ? (
        scenario && scenarioPatch ? (
          <Suspense fallback={<p role="status">Loading the analysis board…</p>}>
            <PlannerWorkspace
              key={plannerSession}
              scenario={scenario}
              patch={scenarioPatch}
              onChange={setScenario}
              notice={plannerNotice}
              onAnalyze={(units) =>
                analyzeUnits(
                  scenarioPatch,
                  units,
                  `the ${units[0].side} side of the board`,
                )
              }
            />
          </Suspense>
        ) : (
          <section className="replay-section">
            <h1>Analysis Board</h1>
            <p role="alert">
              {scenario
                ? `Patch ${scenario.patchVersion} is unavailable.`
                : "No patch catalog is available."}
            </p>
            {defaultPatch && (
              <button
                type="button"
                className="primary-button"
                onClick={() => {
                  setScenario({
                    version: 1,
                    patchVersion: defaultPatch.version,
                    units: [],
                  });
                  setPlannerNotice("");
                  setPlannerSession((session) => session + 1);
                }}
              >
                Start a board on the bundled patch
              </button>
            )}
          </section>
        )
      ) : view === "board" && match ? (
        <>
          <Suspense fallback={<p role="status">Loading the tactical board…</p>}>
            <TacticalBoard highlight={boardHighlight} />
          </Suspense>
          {patch && replayRound && (
            <div
              className="mt-4 flex flex-wrap gap-3"
              role="group"
              aria-label="Analyze a replay army"
            >
              {match.meta.players.map(({ id, name }) => {
                const units = replayRound.players[id]?.units;
                return (
                  units &&
                  units.length > 0 && (
                    <button
                      key={id}
                      className="wiki-button"
                      type="button"
                      onClick={() =>
                        analyzeUnits(
                          patch,
                          units,
                          `round ${replayRound.roundNumber}, ${name}`,
                        )
                      }
                    >
                      Find counters for {name}
                    </button>
                  )
                );
              })}
            </div>
          )}
          {patch && selectedRound !== undefined && hasStandardBoard(match) && (
            <div className="mt-4 flex flex-wrap items-center gap-3">
              <button
                type="button"
                className="primary-button"
                onClick={editReplayRound}
              >
                Edit this round in Analysis Board
              </button>
              {importError && <p role="alert">{importError}</p>}
            </div>
          )}
        </>
      ) : view === "action-log" && match ? (
        <ActionLog match={match} />
      ) : view === "raw-json" && match ? (
        <RawJson match={match} />
      ) : view === "charts" && match && report ? (
        <Suspense fallback={<p role="status">Loading graphs…</p>}>
          <AnalysisCharts
            match={match}
            report={report}
            selectedRound={selectedRound}
            onGoToRound={goToRound}
          />
        </Suspense>
      ) : view === "findings" && match && report ? (
        <RuleFindings
          match={match}
          report={report}
          selectedRound={selectedRound}
          onGoToFinding={({ roundNumber, highlight }) =>
            goToRound(roundNumber, highlight)
          }
        />
      ) : (
        <>
          {match ? (
            <>
              <h1>Overview</h1>
              <MatchOverview match={match} />
              <div className="replay-section">
                <WinnerControl meta={match.meta} onWinnerChange={setWinner} />
              </div>
            </>
          ) : (
            <header className="replay-hero">
              <h1>Mechabellum analysis board</h1>
              <p>
                Arrange mechs, compare units and counters, or open a local
                replay to review a round.
              </p>
              <button
                type="button"
                className="primary-button justify-self-start"
                onClick={() => {
                  setView("planner");
                  document.getElementById("main")?.focus();
                }}
              >
                Open Analysis Board
              </button>
            </header>
          )}
          <ReplayUpload
            replayName={replayName}
            loading={loading}
            loadError={error}
            onDemoSelected={() =>
              void load(
                "flank-pressure.grbr",
                async () => {
                  const demo =
                    await import("../fixtures/replays/flank-pressure.grbr?raw");
                  return demo.default;
                },
                "board",
              )
            }
            onReplaySelected={(file) =>
              void load(file.name, async () => {
                if (file.size > MAX_REPLAY_BYTES)
                  throw new Error("The replay exceeds the 8 MiB limit.");
                return new Uint8Array(await file.arrayBuffer());
              })
            }
          />
        </>
      )}
    </Layout>
  );
}
