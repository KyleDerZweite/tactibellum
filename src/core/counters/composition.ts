import type { PatchData } from "../contracts/patch";
import { patchUnit } from "../game-data";

export const maxSquads = 99;
export const countersPrefix = "#counters=";

export type Composition = Record<string, number>;

export function countSquads(
  units: readonly { unitId: string }[],
  patch: PatchData,
) {
  const army: Composition = {};
  let skipped = 0;
  for (const { unitId } of units) {
    if (!patchUnit(patch, unitId) || (army[unitId] ?? 0) >= maxSquads) {
      skipped++;
      continue;
    }
    army[unitId] = (army[unitId] ?? 0) + 1;
  }
  return { army, skipped };
}
