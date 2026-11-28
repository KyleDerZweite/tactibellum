import { useState } from "react";
import type { ArmoryUnit } from "../../core/game-data/armory";
import { UnitIcon } from "../icons";

export function UnitMark({ unit }: { unit: Pick<ArmoryUnit, "id" | "isAir"> }) {
  return (
    <span className="armory-mark" data-air={unit.isAir} aria-hidden="true">
      <UnitIcon unitId={unit.id} size={26} />
    </span>
  );
}

type PickerUnit = Pick<ArmoryUnit, "id" | "name" | "cost" | "isAir" | "roles"> &
  Partial<Pick<ArmoryUnit, "reference" | "wikiOnly" | "rare">>;

export function UnitPicker({
  units,
  selected,
  onSelect,
  onSubtract,
  quantity,
}: {
  units: PickerUnit[];
  selected?: string;
  onSelect: (id: string) => void;
  onSubtract?: (id: string) => void;
  quantity?: (id: string) => number;
}) {
  const [query, setQuery] = useState("");
  const [domain, setDomain] = useState("all");
  const [cost, setCost] = useState("all");
  const costs = [...new Set(units.map((unit) => unit.cost))].sort(
    (a, b) => a - b,
  );
  const needle = query.trim().toLowerCase();
  const matches = units.filter(
    (unit) =>
      (domain === "all" || unit.isAir === (domain === "air")) &&
      (cost === "all" || String(unit.cost) === cost) &&
      [unit.name, ...unit.roles].some((field) =>
        field.toLowerCase().includes(needle),
      ),
  );
  return (
    <div className="armory-picker">
      <div className="armory-filters">
        <label>
          Search units
          <input
            type="search"
            value={query}
            onChange={(event) => setQuery(event.currentTarget.value)}
          />
        </label>
        <label>
          Domain
          <select
            value={domain}
            onChange={(event) => setDomain(event.currentTarget.value)}
          >
            <option value="all">All</option>
            <option value="ground">Ground</option>
            <option value="air">Air</option>
          </select>
        </label>
        <label>
          Supply
          <select
            value={cost}
            onChange={(event) => setCost(event.currentTarget.value)}
          >
            <option value="all">All</option>
            {costs.map((value) => (
              <option key={value}>{value}</option>
            ))}
          </select>
        </label>
      </div>
      <div className="armory-unit-scroll">
        {matches.length === 0 && (
          <p role="status">No units match these filters.</p>
        )}
        {costs.map((cost) => {
          const group = matches
            .filter((unit) => unit.cost === cost)
            .sort((a, b) => a.name.localeCompare(b.name));
          if (!group.length) return null;
          return (
            <section key={cost} className="armory-tier">
              <h3>
                <span className="numeric">{cost}</span> Supply
              </h3>
              <ul className="armory-unit-grid">
                {group.map((unit) => {
                  const count = quantity?.(unit.id) ?? 0;
                  return (
                    <li key={unit.id}>
                      <button
                        type="button"
                        className="armory-unit"
                        aria-pressed={
                          selected === undefined
                            ? undefined
                            : unit.id === selected
                        }
                        aria-label={quantity ? `Add ${unit.name}` : undefined}
                        data-active={selected === unit.id || count > 0}
                        onClick={() => onSelect(unit.id)}
                        onContextMenu={
                          onSubtract
                            ? (event) => {
                                event.preventDefault();
                                onSubtract(unit.id);
                              }
                            : undefined
                        }
                      >
                        <UnitMark unit={unit} />
                        <span className="armory-unit-label">
                          <strong>{unit.name}</strong>
                          <small>
                            {unit.isAir ? "Air" : "Ground"}
                            {unit.reference && ` · ×${unit.reference.members}`}
                            {unit.wikiOnly && " · Wiki"}
                            {unit.rare && " · Rare"}
                          </small>
                        </span>
                        {count > 0 && (
                          <span
                            className="armory-quantity numeric"
                            aria-hidden="true"
                          >
                            {count}
                          </span>
                        )}
                      </button>
                    </li>
                  );
                })}
              </ul>
            </section>
          );
        })}
      </div>
    </div>
  );
}
