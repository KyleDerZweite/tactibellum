import referenceData from "../../../data/unit-reference/2.0.0.5.2340.json";
import type { PatchData, PatchUnit } from "../contracts/patch";

interface UnitReference {
  members: number;
  rotationSpeed: number;
  damage?: number;
  intervalSeconds?: number;
  splashRadius: number;
  upgradeXp: number[];
  upgradeCost?: number;
}

export type ArmoryUnit = Omit<PatchUnit, "tier" | "footprint" | "combat"> & {
  reference?: UnitReference;
  combat?: Pick<NonNullable<PatchUnit["combat"]>, "hp" | "source">;
  wikiOnly?: true;
  rare?: boolean;
  techNotes?: Record<string, string>;
};

export const referenceSources = referenceData.sources;
const referenceUnits: Record<string, UnitReference> = referenceData.units;

const deathKnell: ArmoryUnit = {
  id: "death-knell",
  name: "Death Knell",
  cost: 800,
  unlockCost: 350,
  isAir: false,
  canTargetAir: true,
  canTargetGround: true,
  roles: ["titan", "single-target"],
  range: 115,
  speed: 6,
  wikiOnly: true,
  combat: {
    hp: 125512,
    source: "https://wiki.mbxmas.com/units/ground/death-knell/",
  },
  reference: {
    members: 1,
    rotationSpeed: 60,
    damage: 207,
    intervalSeconds: 0.2,
    splashRadius: 3,
    upgradeXp: [3200],
  },
  techs: Object.fromEntries(
    (
      [
        ["Energy Diffraction", 500],
        ["Range Enhancement", 500],
        ["Steel Ball Production", 450],
        ["Barrier", 700],
        ["Energy Absorption", 400],
        ["Electromagnetic Bomb", 500],
      ] as const
    ).map(([name, cost]) => [
      name,
      { name, cost, statModifiers: {}, addedRoles: [] },
    ]),
  ),
  techNotes: {
    "Energy Diffraction":
      "Trades 30 m of range for 15 beams at 6% damage each.",
    "Range Enhancement": "Adds 40 m of range.",
    "Steel Ball Production":
      "Deploys a Steel Ball every 6.5 s, up to 11 times.",
    Barrier: "Projects a shield that gains 120,000 HP per rank.",
    "Energy Absorption": "Adds 60% HP and heals the unit as it deals damage.",
    "Electromagnetic Bomb":
      "Fires periodic shots that damage shields, slow units and disable tech.",
  },
};

export function armoryUnits(patch: PatchData): Record<string, ArmoryUnit> {
  // The community reference has no replay ID in this build. Keep its slug
  // out of the replay and scenario catalogs.
  if (patch.version !== "2.0.0.5.2340") return patch.units;
  const units = Object.fromEntries(
    Object.entries(patch.units).map(([id, unit]) => [
      id,
      { ...unit, reference: referenceUnits[id], rare: id === "22" },
    ]),
  );
  return { ...units, [deathKnell.id]: deathKnell };
}
