import { describe, expect, it } from "vitest";
import patchData from "../../../data/patches/latest.json";
import { loadPatchData, patchUnit } from "../game-data";
import { countSquads } from "./composition";
import { armoryUnits } from "../game-data/armory";
import { counterReport, decodeCounters, encodeCounters, matchup } from ".";

const patch = loadPatchData(patchData);
const roster = armoryUnits(patch);

describe("counter analysis", () => {
  it("checks targeting before offering an answer to an air swarm", () => {
    const wasp = roster["6"];
    expect(matchup(roster["15"], wasp).fit).toBe(-3);
    expect(matchup(roster["7"], wasp).fit).toBe(3);
    const report = counterReport(patch, { "6": 4 });
    expect(report).toMatchObject({ squads: 4, supply: 800 });
    expect(report.counters.some(({ unit }) => unit.id === "15")).toBe(false);
    expect(report.counters.find(({ unit }) => unit.id === "7")).toMatchObject({
      share: 100,
      low: 3,
      high: 4,
    });
  });

  it("adjusts rankings to the supply in a mixed army and reports weak targets", () => {
    const light = counterReport(patch, { "6": 1, "10": 6 });
    const heavy = counterReport(patch, { "6": 6, "10": 1 });
    const arclight = light.counters.find(({ unit }) => unit.id === "15");
    expect(arclight).toMatchObject({
      share: 75,
      concerns: [{ unit: { id: "6" } }],
    });
    expect(heavy.counters.some(({ unit }) => unit.id === "15")).toBe(false);
  });

  it("describes control separately from damage and preserves partial coverage", () => {
    expect(matchup(roster["14"], roster["5"]).reason).toMatch(/take control/);
    const report = counterReport(patch, { "17": 99, "10": 1 });
    const meltingPoint = report.counters.find(({ unit }) => unit.id === "4");
    expect(meltingPoint?.share).toBeGreaterThan(99.5);
    expect(meltingPoint?.share).toBeLessThan(100);
  });

  it("keeps manually shared wiki units outside the replay catalog", () => {
    const army = { "death-knell": 1, "6": 2 };
    const fragment = encodeCounters(army, patch);
    expect(decodeCounters(fragment, patch)).toEqual(army);
    expect(patchUnit(patch, "death-knell")).toBeUndefined();
    expect(
      counterReport(patch, { "death-knell": 1 }).counters[0].unit.name,
    ).toBe("Melting Point");
    expect(() => decodeCounters(`${fragment},6:7`, patch)).toThrow(
      /invalid unit or quantity/,
    );
    expect(() =>
      decodeCounters(fragment, { ...patch, version: "other" }),
    ).toThrow(/requires catalog/);
  });

  it("counts only supported replay squads and respects the share limit", () => {
    const units = [
      ...Array.from({ length: 100 }, () => ({ unitId: "10" })),
      { unitId: "9999" },
    ];
    expect(countSquads(units, patch)).toEqual({
      army: { "10": 99 },
      skipped: 2,
    });
  });
});
