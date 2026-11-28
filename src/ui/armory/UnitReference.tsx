import { useEffect, useRef, useState, type ReactNode } from "react";
import {
  maxUnitLevel,
  type PatchData,
  type PatchTech,
} from "../../core/contracts/patch";
import { matchup } from "../../core/counters";
import {
  referenceSources,
  armoryUnits,
  type ArmoryUnit,
} from "../../core/game-data/armory";
import { unitStrategy } from "../../core/game-data/unit-strategy";
import { TechnologyIcon, UnitIcon } from "../icons";
import { mechReference } from "../board/mechReference";
import { UnitMark, UnitPicker } from "./UnitPicker";
import "./armory.css";

function techEffects(tech: PatchTech) {
  const signed = (value: number) => (value < 0 ? `−${-value}` : `+${value}`);
  const rate = (value: number) => `${signed(Math.round(value * 100))}%`;
  return [
    tech.statModifiers.range && `${signed(tech.statModifiers.range)} m range`,
    tech.statModifiers.speed && `${signed(tech.statModifiers.speed)} m/s speed`,
    tech.combatModifier?.hpRate && `${rate(tech.combatModifier.hpRate)} HP`,
    tech.combatModifier?.damageRate &&
      `${rate(tech.combatModifier.damageRate)} damage`,
    ...tech.addedRoles.map((role) => role.replaceAll("-", " ")),
  ]
    .filter(Boolean)
    .join(", ");
}

function UnitDetails({
  unit,
  catalog,
  target,
  onSelect,
  onAnalyze,
}: {
  unit: ArmoryUnit;
  target?: { techId?: string };
  catalog: ArmoryUnit[];
  onSelect: (id: string) => void;
  onAnalyze: (id: string) => void;
}) {
  const [level, setLevel] = useState(1);
  const selectedTechId = target?.techId;
  const requestedTech = useRef<HTMLLIElement>(null);
  useEffect(() => {
    if (target && requestedTech.current) {
      requestedTech.current.focus({ preventScroll: true });
      requestedTech.current.scrollIntoView({ block: "nearest" });
    }
  }, [target]);
  const source = unit.wikiOnly
    ? unit.combat?.source
    : mechReference(unit.id)?.url;
  const ref = unit.reference;
  const combat = unit.combat;
  const stats: [string, ReactNode][] = [
    ["Recruit", unit.cost],
    ["Unlock", unit.unlockCost],
    ["Upgrade", ref?.upgradeCost],
    ["Squad size", ref?.members],
    ["HP per member", combat && combat.hp * level],
    [
      unit.roles.includes("control")
        ? "Control strength per tick"
        : "Base attack per member",
      ref?.damage != null ? ref.damage * level : undefined,
    ],
    [
      "Attack interval",
      ref?.intervalSeconds != null && `${ref.intervalSeconds} s`,
    ],
    ["Splash radius", ref && `${ref.splashRadius} m`],
    ["Range", unit.range == null ? null : `${unit.range} m`],
    ["Speed", unit.speed == null ? null : `${unit.speed} m/s`],
    ["Rotation", ref && `${ref.rotationSpeed}°/s`],
    [
      "XP to next level",
      level < maxUnitLevel ? ref?.upgradeXp[level - 1] : "Max level",
    ],
    [
      "Targets",
      [unit.canTargetGround && "Ground", unit.canTargetAir && "Air"]
        .filter(Boolean)
        .join(" + "),
    ],
  ];
  const otherUnits = catalog.filter(
    (other) => other.id !== unit.id && !other.wikiOnly,
  );
  const strengths = otherUnits
    .map((other) => ({ unit: other, ...matchup(unit, other) }))
    .filter(({ fit }) => fit >= 2)
    .sort((a, b) => b.fit - a.fit || b.unit.cost - a.unit.cost)
    .slice(0, 5);
  const vulnerabilities = otherUnits
    .map((other) => ({ unit: other, ...matchup(other, unit) }))
    .filter(({ fit }) => fit >= 2)
    .sort((a, b) => b.fit - a.fit || a.unit.cost - b.unit.cost)
    .slice(0, 5);
  const roles = [
    { role: "chaff", label: "Screen" },
    { role: "chaff-clear", label: "Chaff clear" },
    {
      role: unit.canTargetAir ? "single-target" : "anti-air",
      label: unit.canTargetAir ? "Heavy damage" : "Air cover",
    },
  ];
  const paired = new Set([unit.id]);
  const partners = roles.flatMap(({ role, label }) => {
    if (unit.roles.includes(role)) return [];
    const partner = otherUnits
      .filter(
        (other) =>
          other.roles.includes(role) &&
          !paired.has(other.id) &&
          (!unit.isAir || !other.isAir),
      )
      .sort((a, b) => a.cost - b.cost || (b.range ?? 0) - (a.range ?? 0))[0];
    if (!partner) return [];
    paired.add(partner.id);
    return [{ label, partner }];
  });
  const note = unitStrategy(unit.id);

  return (
    <>
      <div className="armory-unit-heading">
        <UnitMark unit={unit} />
        <div>
          <h2>{unit.name}</h2>
          <p>
            {unit.isAir ? "Air" : "Ground"} ·{" "}
            {unit.roles.map((role) => role.replaceAll("-", " ")).join(" · ")}
          </p>
        </div>
      </div>
      {unit.rare && (
        <p className="armory-notice">
          Rare unit. Available through a specialist or unit drop.
        </p>
      )}
      {unit.wikiOnly && (
        <p className="armory-notice">
          Wiki reference. This unit can be added to an enemy army by hand. The
          bundled build has no verified replay ID for it.
        </p>
      )}
      <div className="armory-actions">
        <button
          type="button"
          className="primary-button"
          onClick={() => onAnalyze(unit.id)}
        >
          Find counters
        </button>
        {source && (
          <a href={source} target="_blank" rel="noreferrer">
            Read Wiki ↗
          </a>
        )}
      </div>
      <div className="armory-section-heading">
        <h3>Unit stats</h3>
        {!unit.wikiOnly && (
          <label className="armory-inline">
            Level
            <select
              value={level}
              onChange={(event) => setLevel(Number(event.currentTarget.value))}
            >
              {Array.from({ length: maxUnitLevel }, (_, rank) => (
                <option key={rank + 1}>{rank + 1}</option>
              ))}
            </select>
          </label>
        )}
      </div>
      <dl className="armory-stats">
        {stats.map(([label, value]) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd className="numeric">
              {value === false || value == null || value === ""
                ? "—"
                : typeof value === "number"
                  ? value.toLocaleString("en-US")
                  : value}
            </dd>
          </div>
        ))}
      </dl>
      <p className="armory-muted">
        Base attack is the main weapon's configured value. Bursts, beams and
        secondary weapons can deal different damage.
      </p>

      <h3>Technologies</h3>
      <ul className="armory-techs">
        {Object.entries(unit.techs).map(([id, tech]) => {
          const effect = unit.techNotes?.[id] || techEffects(tech);
          return (
            <li
              key={id}
              ref={selectedTechId === id ? requestedTech : undefined}
              tabIndex={selectedTechId === id ? -1 : undefined}
              data-selected={selectedTechId === id}
            >
              <TechnologyIcon
                className="catalog-icon"
                name={tech.name}
                size={20}
              />
              <strong>{tech.name}</strong>
              <span className={tech.cost == null ? "armory-muted" : "numeric"}>
                {tech.cost ?? "Cost unverified"}
              </span>
              {effect && <small>{effect}</small>}
            </li>
          );
        })}
      </ul>
      <p className="armory-muted">
        Research prices are base supply before the surcharge for previous techs.
      </p>

      {note && (
        <>
          <h3>Strategy</h3>
          <p>{note}</p>
        </>
      )}
      <div className="armory-matchups">
        {(
          [
            ["Good matchups", strengths],
            ["Threats", vulnerabilities],
          ] as const
        ).map(([label, rows]) => (
          <div key={label}>
            <h3>{label}</h3>
            {rows.length ? (
              <ul>
                {rows.map(({ unit: other, reason }) => (
                  <li key={other.id}>
                    <button
                      type="button"
                      className="armory-link"
                      onClick={() => onSelect(other.id)}
                    >
                      <UnitIcon
                        unitId={other.id}
                        size="1.05em"
                        className="catalog-icon"
                      />{" "}
                      {other.name}
                    </button>
                    <small>{reason}</small>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="armory-muted">No clear matchups from base stats.</p>
            )}
          </div>
        ))}
      </div>
      {partners.length > 0 && (
        <div>
          <h3>Composition</h3>
          <p className="armory-muted">Fill roles around {unit.name}.</p>
          <ul className="armory-partners">
            {partners.map(({ label, partner }) => (
              <li key={partner.id}>
                <button
                  type="button"
                  className="armory-link"
                  onClick={() => onSelect(partner.id)}
                >
                  <UnitIcon
                    unitId={partner.id}
                    size="1.05em"
                    className="catalog-icon"
                  />{" "}
                  {partner.name}
                </button>
                <small>{label}</small>
              </li>
            ))}
          </ul>
        </div>
      )}
      {ref && !unit.wikiOnly && (
        <details className="armory-method">
          <summary>Unit data sources</summary>
          <ul>
            {combat && (
              <li>
                <a href={combat.source} target="_blank" rel="noreferrer">
                  Extracted unit configuration ↗
                </a>
              </li>
            )}
            <li>
              <a href={referenceSources[0]} target="_blank" rel="noreferrer">
                Upgrade experience ↗
              </a>
            </li>
            <li>
              <a href={referenceSources[1]} target="_blank" rel="noreferrer">
                Unit prices ↗
              </a>
            </li>
          </ul>
        </details>
      )}
      {combat && !unit.wikiOnly && !ref && (
        <a
          className="armory-muted"
          href={combat.source}
          target="_blank"
          rel="noreferrer"
        >
          Patch data source ↗
        </a>
      )}
    </>
  );
}

function focusDetails(panel: HTMLElement | null) {
  panel?.focus({ preventScroll: true });
  if (window.matchMedia?.("(max-width: 1050px)").matches)
    panel?.scrollIntoView({ block: "start" });
  else panel?.scrollIntoView({ block: "nearest" });
}

export function UnitReference({
  patch,
  selectedId,
  target,
  onSelect,
  onAnalyze,
}: {
  patch: PatchData;
  selectedId: string;
  target?: { techId?: string };
  onSelect: (id: string) => void;
  onAnalyze: (id: string) => void;
}) {
  const details = useRef<HTMLElement>(null);
  const roster = useRef<HTMLElement>(null);
  useEffect(() => {
    if (target && !target.techId) focusDetails(details.current);
  }, [target]);
  const catalog = armoryUnits(patch);
  const units = Object.values(catalog);
  const selected = Object.hasOwn(catalog, selectedId)
    ? catalog[selectedId]
    : [...units].sort(
        (a, b) => a.cost - b.cost || a.name.localeCompare(b.name),
      )[0];

  function select(id: string) {
    onSelect(id);
    focusDetails(details.current);
  }

  return (
    <div className="armory">
      <header className="armory-header">
        <h1>Unit reference</h1>
      </header>
      <div className="armory-layout">
        <section
          className="armory-panel"
          ref={roster}
          tabIndex={-1}
          aria-label="Roster"
        >
          <h2>Roster</h2>
          <UnitPicker
            units={units}
            selected={selected?.id ?? selectedId}
            onSelect={select}
          />
        </section>
        <section
          className="armory-panel armory-detail"
          ref={details}
          tabIndex={-1}
          aria-label="Unit details"
        >
          <button
            type="button"
            className="armory-secondary armory-jump armory-back"
            onClick={() => roster.current?.focus()}
          >
            Back to roster
          </button>
          {selected ? (
            <UnitDetails
              key={selected.id}
              target={target}
              unit={selected}
              catalog={units}
              onSelect={select}
              onAnalyze={onAnalyze}
            />
          ) : (
            <p>No units are available for this catalog.</p>
          )}
        </section>
      </div>
    </div>
  );
}
