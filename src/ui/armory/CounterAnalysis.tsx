import { useRef, useState } from "react";
import type { PatchData } from "../../core/contracts/patch";
import { counterReport, encodeCounters } from "../../core/counters";
import { maxSquads, type Composition } from "../../core/counters/composition";
import { armoryUnits, type ArmoryUnit } from "../../core/game-data/armory";
import { UnitMark, UnitPicker } from "./UnitPicker";
import "./armory.css";

export interface CounterSession {
  patch: PatchData;
  army: Composition;
  notice?: string;
}

const number = (value: number) => value.toLocaleString("en-US");
const sizeKey = "tactibellum.counter.text";

function readPreference(key: string) {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function savePreference(key: string, value: string) {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Keep the choice for this view if browser storage is unavailable.
  }
}

function Feedback({
  signature,
  unit,
}: {
  signature: string;
  unit: ArmoryUnit;
}) {
  const key = `tactibellum.counter.feedback:${signature}:${unit.id}`;
  const [rating, setRating] = useState(() => readPreference(key));

  return (
    <div className="armory-feedback">
      <span>Helpful?</span>
      {["Yes", "No"].map((reply) => (
        <button
          key={reply}
          type="button"
          aria-label={`${unit.name} recommendation helpful: ${reply.toLowerCase()}`}
          aria-pressed={rating === reply}
          onClick={() => {
            setRating(reply);
            savePreference(key, reply);
          }}
        >
          {reply}
        </button>
      ))}
    </div>
  );
}

export function CounterAnalysis({
  session: { patch, army, notice },
  onChange,
  onInspect,
}: {
  session: CounterSession;
  onChange: (army: Composition) => void;
  onInspect: (id: string, patch: PatchData) => void;
}) {
  const [largeText, setLargeText] = useState(
    () => readPreference(sizeKey) === "large",
  );
  const [clearArmed, setClearArmed] = useState(false);
  const [shared, setShared] = useState<{ signature: string; status: string }>();
  const results = useRef<HTMLElement>(null);
  const editor = useRef<HTMLElement>(null);
  const units = Object.values(armoryUnits(patch));
  const report = counterReport(patch, army);
  const signature = encodeCounters(army, patch);
  const shareStatus =
    shared?.signature === signature ? shared.status : undefined;
  const selected = units.filter(({ id }) => army[id] > 0);
  const shareUrl = new URL(location.pathname, location.origin);
  shareUrl.hash = signature;

  function change(next: Composition) {
    setShared(undefined);
    setClearArmed(false);
    onChange(next);
  }

  function adjust(id: string, delta: number) {
    const count = Math.max(0, Math.min(maxSquads, (army[id] ?? 0) + delta));
    change({ ...army, [id]: count });
  }

  async function share() {
    const request = { signature, status: "" };
    setShared(request);
    let status: string;
    try {
      await navigator.clipboard.writeText(shareUrl.href);
      status = "Counter link copied.";
    } catch {
      status = "Select and copy the link below.";
    }
    setShared((current) =>
      current === request ? { signature, status } : current,
    );
  }

  return (
    <div
      className="armory counter-desk"
      data-text-size={largeText ? "large" : "standard"}
    >
      <header className="armory-header">
        <div>
          <h1>Counter analysis</h1>
          <p>Build an enemy army and check which units cover its threats.</p>
        </div>
        <div className="armory-header-tools">
          <details className="armory-patch">
            <summary className="numeric">Catalog {patch.version}</summary>
            <div>
              <p>
                Stats come from the bundled game build. Matchups use
                Tactibellum's base-stat rules.
              </p>
              <a
                href="https://store.steampowered.com/news/app/669330"
                target="_blank"
                rel="noreferrer"
              >
                Official patch notes ↗
              </a>
              <a
                href="https://wiki.mbxmas.com/"
                target="_blank"
                rel="noreferrer"
              >
                Community wiki ↗
              </a>
              <a
                href="https://mechabellum-companion.netlify.app/"
                target="_blank"
                rel="noreferrer"
              >
                Companion patch history ↗
              </a>
            </div>
          </details>
          <button
            type="button"
            className="armory-secondary"
            aria-pressed={largeText}
            onClick={() => {
              setLargeText(!largeText);
              savePreference(sizeKey, largeText ? "standard" : "large");
            }}
          >
            Large text
          </button>
        </div>
      </header>

      {notice && (
        <p className="armory-notice" role="status">
          {notice}
        </p>
      )}

      <div className="armory-layout">
        <section
          className="armory-panel armory-enemy"
          ref={editor}
          tabIndex={-1}
          aria-label="Enemy army editor"
        >
          <div className="armory-section-heading">
            <h2>Enemy army</h2>
            {report.squads > 0 && (
              <button
                type="button"
                className="armory-secondary"
                onBlur={() => setClearArmed(false)}
                onClick={() => {
                  if (clearArmed) change({});
                  else setClearArmed(true);
                }}
              >
                {clearArmed ? "Confirm clear" : "Clear army"}
              </button>
            )}
          </div>
          <p className="armory-army-total" aria-live="polite">
            <span className="numeric">{report.squads}</span>{" "}
            {report.squads === 1 ? "squad" : "squads"}
            {" · "}
            <span className="numeric">{number(report.supply)}</span> supply
          </p>
          {selected.length > 0 ? (
            <ul className="armory-army">
              {selected.map((unit) => (
                <li key={unit.id}>
                  <span>
                    <span className="numeric">×{army[unit.id]}</span>{" "}
                    {unit.name}
                  </span>
                  <button
                    type="button"
                    aria-label={`Remove one ${unit.name}`}
                    onClick={() => adjust(unit.id, -1)}
                  >
                    −
                  </button>
                  <button
                    type="button"
                    aria-label={`Add one ${unit.name}`}
                    disabled={army[unit.id] >= maxSquads}
                    onClick={() => adjust(unit.id, 1)}
                  >
                    +
                  </button>
                  <button
                    type="button"
                    aria-label={`Remove all ${unit.name}`}
                    onClick={() => change({ ...army, [unit.id]: 0 })}
                  >
                    ×
                  </button>
                </li>
              ))}
            </ul>
          ) : (
            <p className="armory-muted">
              Select a unit to add a squad. Use the army controls to adjust
              quantities.
            </p>
          )}
          <div className="armory-actions">
            {selected.length === 0 &&
              ["10", "16", "12"].every((id) =>
                Object.hasOwn(patch.units, id),
              ) && (
                <button
                  type="button"
                  className="armory-secondary"
                  onClick={() => change({ "10": 3, "16": 2, "12": 1 })}
                >
                  Try a mixed army
                </button>
              )}
            {selected.length > 0 && (
              <>
                <button
                  type="button"
                  className="armory-secondary"
                  onClick={() => void share()}
                >
                  Copy counter link
                </button>
                <button
                  type="button"
                  className="primary-button armory-jump"
                  onClick={() => {
                    results.current?.focus();
                    results.current?.scrollIntoView({ block: "start" });
                  }}
                >
                  View counters
                </button>
              </>
            )}
          </div>
          {shareStatus !== undefined && selected.length > 0 && (
            <label className="armory-share">
              Share URL
              <input
                readOnly
                value={shareUrl.href}
                onFocus={(event) => event.currentTarget.select()}
              />
            </label>
          )}
          {shareStatus && (
            <p role="status" className="armory-muted">
              {shareStatus}
            </p>
          )}
          <UnitPicker
            units={units}
            onSelect={(id) => adjust(id, 1)}
            onSubtract={(id) => adjust(id, -1)}
            quantity={(id) => army[id] ?? 0}
          />
        </section>

        <section
          className="armory-panel armory-detail"
          ref={results}
          tabIndex={-1}
          aria-label="Counter report"
        >
          <div className="armory-section-heading">
            <h2>Counter report</h2>
            <button
              type="button"
              className="armory-secondary armory-jump"
              onClick={() => {
                editor.current?.focus();
                editor.current?.scrollIntoView({ block: "start" });
              }}
            >
              Edit enemy army
            </button>
          </div>
          {selected.some((unit) => unit.wikiOnly) && (
            <p className="armory-muted">
              Death Knell uses community wiki stats. The rest of the army uses
              catalog {patch.version}.
            </p>
          )}
          <details className="armory-method">
            <summary>How rankings work</summary>
            <p>
              Matchups use level 1 targeting, roles and range at neutral
              positioning. Techs, items, economy, and interactions between
              squads are outside the estimate.
            </p>
            <p>
              Coverage is the share of enemy supply a unit matches well into.
              Net matchup fit weights the strengths and weaknesses by enemy
              supply. Value divides that fit by the recruit cost in hundreds of
              supply.
            </p>
            <p>Helpful ratings are saved on this device.</p>
            <p>
              The buy range budgets roughly 75% to 100% of the enemy supply
              covered, rounded to whole squads. Add unlock cost once if needed.
              Check positions and deployment slots in game.
            </p>
          </details>
          {report.squads === 0 ? (
            <div className="armory-empty">
              <p>Add enemy squads to see counters.</p>
            </div>
          ) : (
            <>
              {report.avoid.length > 0 && (
                <details className="armory-avoid">
                  <summary>Risky picks</summary>
                  <ul>
                    {report.avoid.map(({ unit, concerns, warnings }) => (
                      <li key={unit.id}>
                        <button
                          type="button"
                          className="armory-link"
                          onClick={() => onInspect(unit.id, patch)}
                        >
                          {unit.name}
                        </button>
                        {" · "}
                        {concerns[0].reason} against {concerns[0].unit.name}.
                        {warnings[0] && (
                          <p className="armory-warning">{warnings[0]}</p>
                        )}
                      </li>
                    ))}
                  </ul>
                </details>
              )}
              {report.screens.length > 0 && (
                <div className="armory-screens">
                  <h3>Screen to absorb fire</h3>
                  <div>
                    {report.screens.map((unit) => (
                      <button
                        key={unit.id}
                        type="button"
                        className="armory-secondary"
                        onClick={() => onInspect(unit.id, patch)}
                      >
                        {unit.name}
                      </button>
                    ))}
                  </div>
                </div>
              )}
              {report.counters.length === 0 && (
                <p>
                  No clear base-stat counters for this mix. Check individual
                  threats in the unit reference.
                </p>
              )}
              <ol className="armory-results">
                {report.counters.map(
                  ({
                    unit,
                    answers,
                    concerns,
                    share: coverage,
                    fit,
                    value,
                    low,
                    high,
                    warnings,
                  }) => (
                    <li className="armory-result" key={unit.id}>
                      <div className="armory-result-heading">
                        <UnitMark unit={unit} />
                        <div>
                          <h3>
                            <button
                              type="button"
                              className="armory-link"
                              onClick={() => onInspect(unit.id, patch)}
                            >
                              {unit.name}
                            </button>
                          </h3>
                          <p>
                            {unit.isAir ? "Air" : "Ground"} ·{" "}
                            <span className="numeric">{unit.cost}</span> supply
                          </p>
                        </div>
                        <div className="armory-coverage">
                          <strong className="numeric">
                            {coverage > 0 && coverage < 0.5
                              ? "<1"
                              : coverage >= 99.5 && coverage < 100
                                ? "<100"
                                : Math.round(coverage)}
                            %
                          </strong>
                          <small>coverage</small>
                        </div>
                      </div>
                      <dl className="armory-result-stats">
                        <div>
                          <dt>Net fit</dt>
                          <dd className="numeric">{fit.toFixed(1)}</dd>
                        </div>
                        <div>
                          <dt>Value</dt>
                          <dd className="numeric">{value.toFixed(1)}</dd>
                        </div>
                        <div>
                          <dt>Buy estimate</dt>
                          <dd>
                            <span className="numeric">
                              {low === high ? low : `${low}–${high}`}
                            </span>{" "}
                            {high === 1 ? "squad" : "squads"}
                          </dd>
                        </div>
                      </dl>
                      <p>
                        <span className="numeric">
                          {low === high
                            ? number(low * unit.cost)
                            : `${number(low * unit.cost)}–${number(high * unit.cost)}`}
                        </span>{" "}
                        supply
                        {unit.unlockCost ? (
                          <>
                            {" "}
                            ·{" "}
                            <span className="numeric">
                              +{unit.unlockCost}
                            </span>{" "}
                            to unlock
                          </>
                        ) : null}
                      </p>
                      {unit.rare && (
                        <p className="armory-warning">
                          Available through a specialist or unit drop.
                        </p>
                      )}
                      <details className="armory-result-reasons">
                        <summary>Matchups</summary>
                        <ul>
                          {answers.map((answer) => (
                            <li key={answer.unit.id}>
                              <strong>{answer.unit.name}</strong> ·{" "}
                              {answer.reason}
                            </li>
                          ))}
                          {concerns.map((answer) => (
                            <li key={answer.unit.id}>
                              <strong>{answer.unit.name}</strong> ·{" "}
                              {answer.reason}
                            </li>
                          ))}
                        </ul>
                      </details>
                      <p className="armory-answers">
                        Answers{" "}
                        {answers
                          .slice(0, 3)
                          .map((answer) => answer.unit.name)
                          .join(", ")}
                        {answers.length > 3 &&
                          ` and ${answers.length - 3} more`}
                        .
                      </p>
                      {concerns.length > 0 && (
                        <p className="armory-warning">
                          Watch for{" "}
                          {concerns
                            .slice(0, 3)
                            .map((answer) => answer.unit.name)
                            .join(", ")}
                          .
                        </p>
                      )}
                      {warnings.map((warning) => (
                        <p className="armory-warning" key={warning}>
                          {warning}
                        </p>
                      ))}
                      <Feedback
                        key={signature}
                        signature={signature}
                        unit={unit}
                      />
                    </li>
                  ),
                )}
              </ol>
            </>
          )}
        </section>
      </div>
    </div>
  );
}
