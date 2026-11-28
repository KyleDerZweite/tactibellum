import type { PatchData } from "../contracts/patch";
import { armoryUnits, type ArmoryUnit } from "../game-data/armory";
import { countersPrefix, maxSquads, type Composition } from "./composition";

export function encodeCounters(army: Composition, patch: PatchData) {
  const entries = Object.keys(armoryUnits(patch)).flatMap((id) =>
    validCount(army[id]) ? [`${id}:${army[id]}`] : [],
  );
  return `${countersPrefix}${patch.version};${entries.join(",")}`;
}

function validCount(n: number) {
  return Number.isInteger(n) && n >= 1 && n <= maxSquads;
}

export function decodeCounters(
  fragment: string,
  patch: PatchData,
): Composition {
  if (!fragment.startsWith(countersPrefix) || fragment.length > 4096)
    throw new Error("Invalid counter link.");
  const [version, army, ...extra] = fragment
    .slice(countersPrefix.length)
    .split(";");
  if (army === undefined || extra.length)
    throw new Error("Invalid counter link.");
  if (version !== patch.version)
    throw new Error(`Counter link requires catalog ${version}.`);
  const catalog = armoryUnits(patch);
  const entries = new Map<string, number>();
  for (const pair of army ? army.split(",") : []) {
    const match = /^([a-z0-9-]+):([1-9]\d?)$/.exec(pair);
    if (!match || entries.has(match[1]) || !Object.hasOwn(catalog, match[1]))
      throw new Error("Counter link contains an invalid unit or quantity.");
    entries.set(match[1], Number(match[2]));
  }
  return Object.fromEntries(entries);
}

const hasRole = (unit: ArmoryUnit, role: string) => unit.roles.includes(role);
const reaches = (attacker: ArmoryUnit, target: ArmoryUnit) =>
  target.isAir ? attacker.canTargetAir : attacker.canTargetGround;

export function matchup(candidate: ArmoryUnit, enemy: ArmoryUnit) {
  const result = (fit: number, reason: string) => ({ fit, reason });
  if (!reaches(candidate, enemy))
    return result(
      -3,
      `Base attack cannot target ${enemy.isAir ? "air" : "ground"}`,
    );
  if (candidate.id === enemy.id) return result(0, "Mirror matchup");

  const swarm = hasRole(enemy, "chaff") || (enemy.reference?.members ?? 0) >= 8;
  const clear = hasRole(candidate, "chaff-clear");
  const concentrated = hasRole(candidate, "single-target");
  const control = hasRole(candidate, "control");
  const heavy =
    enemy.roles.some((role) => role === "giant" || role === "titan") ||
    (enemy.combat?.hp ?? 0) >= 14_000;
  const range = (candidate.range ?? 0) - (enemy.range ?? 0);
  const unanswered = !reaches(enemy, candidate);

  if (swarm && clear) return result(3, "Clears groups of small units");
  if (swarm && concentrated)
    return result(
      unanswered ? 0 : -2,
      control
        ? "Many targets can tie up the control beam"
        : "Many targets can absorb single-target fire",
    );
  if (unanswered) return result(3, "Enemy base attack cannot return fire");
  if (hasRole(candidate, "chaff") && hasRole(enemy, "chaff-clear"))
    return result(-2, "Enemy is equipped to clear groups");
  if (heavy && control)
    return (enemy.combat?.hp ?? 0) > 20_000
      ? result(
          1,
          "Needs protection while the control beam builds on a high-HP target",
        )
      : result(3, "Can take control of a valuable target after chaff clears");
  if (heavy && concentrated) {
    if ((enemy.combat?.hp ?? 0) > 20_000) {
      if (["4", "8"].includes(candidate.id) && range >= -35)
        return result(
          3,
          "Ramping beam damage rewards staying on one large target",
        );
      return result(
        range >= 0 ? 2 : 1,
        "Needs a screen to sustain fire against a high-HP target",
      );
    }
    if ((candidate.combat?.hp ?? 0) < 3_000 && range < 25)
      return result(1, "Needs a screen to keep firing at a heavy target");
    return result(3, "Concentrates fire on high-HP targets");
  }
  if (heavy && clear && !concentrated)
    return result(-2, "Group damage can struggle against high HP");
  if (
    candidate.range != null &&
    enemy.range != null &&
    range >= 25 &&
    (enemy.speed ?? 0) <= (candidate.speed ?? 0) + 3
  )
    return result(2, `Opens fire ${range} m earlier at base range`);
  if (
    candidate.range != null &&
    enemy.range != null &&
    range <= -30 &&
    (candidate.speed ?? 0) <= (enemy.speed ?? 0) + 3
  )
    return result(-1, `Enemy outranges this unit by ${-range} m`);
  return result(0, "No clear base-stat advantage");
}

export function techCaveat(unit: ArmoryUnit, enemy: ArmoryUnit) {
  if (!reaches(unit, enemy) && enemy.isAir) {
    const tech = Object.values(unit.techs).find((tech) =>
      tech.addedRoles.includes("anti-air"),
    );
    if (tech) return `${unit.name}'s ${tech.name} changes air coverage.`;
  }
  if (!reaches(enemy, unit) && unit.isAir) {
    const tech = Object.values(enemy.techs).find((tech) =>
      tech.addedRoles.includes("anti-air"),
    );
    if (tech) return `${enemy.name}'s ${tech.name} can answer air.`;
  }
  if ([unit, enemy].some(({ id }) => id === "12")) {
    const intercept = [unit, enemy]
      .flatMap((mech) => Object.values(mech.techs))
      .find((tech) => tech.addedRoles.includes("missile-interception"));
    if (intercept)
      return `${intercept.name} can reduce incoming missile damage.`;
  }
}

export function counterReport(patch: PatchData, army: Composition) {
  const catalog = Object.values(armoryUnits(patch));
  const enemies = catalog.flatMap((unit) =>
    validCount(army[unit.id])
      ? [{ unit, quantity: army[unit.id], spend: unit.cost * army[unit.id] }]
      : [],
  );
  const supply = enemies.reduce((sum, enemy) => sum + enemy.spend, 0);
  const squads = enemies.reduce((sum, enemy) => sum + enemy.quantity, 0);

  const ranked = catalog
    .filter(({ cost, wikiOnly }) => cost > 0 && !wikiOnly)
    .map((unit) => {
      const pairs = enemies.map((enemy) => ({
        ...enemy,
        ...matchup(unit, enemy.unit),
      }));
      const answers = pairs
        .filter(({ fit }) => fit > 0)
        .sort((a, b) => b.fit - a.fit || b.spend - a.spend);
      const concerns = pairs
        .filter(({ fit }) => fit < 0)
        .sort((a, b) => a.fit - b.fit || b.spend - a.spend);
      const covered = answers.reduce((sum, pair) => sum + pair.spend, 0);
      const exposed = concerns.reduce((sum, pair) => sum + pair.spend, 0);
      const fit = supply
        ? pairs.reduce((sum, pair) => sum + pair.fit * pair.spend, 0) / supply
        : 0;
      const share = supply ? (covered / supply) * 100 : 0;
      const low = Math.max(1, Math.floor((covered * 0.75) / unit.cost));
      const high = Math.max(low, Math.ceil(covered / unit.cost));
      const warnings = [
        ...new Set(
          pairs.flatMap((enemy) => techCaveat(unit, enemy.unit) ?? []),
        ),
      ];
      const soak =
        hasRole(unit, "chaff") &&
        enemies.some(
          ({ unit: enemy }) =>
            reaches(enemy, unit) &&
            hasRole(enemy, "single-target") &&
            !hasRole(enemy, "chaff-clear"),
        );
      return {
        unit,
        answers,
        concerns,
        exposed,
        fit,
        share,
        low,
        high,
        warnings,
        soak,
        value: (100 * Math.max(0, fit)) / unit.cost,
      };
    });

  const counters = ranked
    .filter(({ fit, answers }) => fit > 0 && answers.length)
    .sort(
      (a, b) =>
        b.fit - a.fit ||
        b.value - a.value ||
        a.unit.name.localeCompare(b.unit.name),
    )
    .slice(0, 10);
  const avoid = ranked
    .filter(
      ({ exposed, fit }) => exposed > 0 && exposed >= supply / 3 && fit < 0,
    )
    .sort((a, b) => a.fit - b.fit || b.unit.cost - a.unit.cost)
    .slice(0, 3);
  const screens = ranked
    .filter(({ soak, fit }) => soak && fit >= -1)
    .sort((a, b) => a.unit.cost - b.unit.cost || b.fit - a.fit)
    .slice(0, 3)
    .map(({ unit }) => unit);
  return { squads, supply, counters, avoid, screens };
}
