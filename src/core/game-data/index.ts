import { patchDataSchema } from "../contracts/patch";
import type { PatchData, PatchTech, PatchUnit } from "../contracts/patch";

export type CatalogKind =
  | "unit"
  | "tech"
  | "item"
  | "device"
  | "spell"
  | "specialist"
  | "tower"
  | "blueprint"
  | "reinforcement";

type Entry = { name: string; cost: number | null };
type Known<T extends Entry> = T & { id: string; isUnknown: false };
export interface UnknownCatalogEntry {
  id: string;
  name: string;
  cost: null;
  isUnknown: true;
}

const labels = {
  unit: "Unit",
  tech: "Tech",
  item: "Item",
  device: "Device",
  spell: "Spell",
  specialist: "Specialist",
  tower: "Tower Skill",
  blueprint: "Blueprint",
  reinforcement: "Reinforcement",
} satisfies Record<CatalogKind, string>;

function entry<T extends Entry>(
  kind: CatalogKind,
  id: string,
  value?: T,
): Known<T> | UnknownCatalogEntry {
  return value
    ? { ...value, id, isUnknown: false }
    : {
        id,
        name: `Unknown ${labels[kind]} #${id}`,
        cost: null,
        isUnknown: true,
      };
}

function own<T>(
  record: Record<string, T> | undefined,
  id: string,
): T | undefined {
  return record && Object.hasOwn(record, id) ? record[id] : undefined;
}

export function patchUnit(patch: PatchData | undefined, unitId: string) {
  return own(patch?.units, unitId);
}

export function patchTech(
  patch: PatchData | undefined,
  unitId: string,
  techId: string,
) {
  return own(patchUnit(patch, unitId)?.techs, techId);
}

export function loadPatchData(data: unknown): PatchData {
  return patchDataSchema.parse(data);
}

export function createGameCatalog(patch?: PatchData) {
  const modeNames = {
    "1001": "Larva",
    "1002": "Spider Mine",
    "2001": "Death Knell",
    "4001": "Experimental Death Knell",
    "5101": "Larva",
    "5102": "Spider Mine",
    "5201": "Death Knell",
    "5202": "Mountain",
    "5203": "Experimental Death Knell",
  };
  const unit = (id: string) => {
    const result = entry<PatchUnit>("unit", id, patchUnit(patch, id));
    if (!result.isUnknown) return result;
    const baseId = /^50(?:0[1-9]|[12][0-9]|3[0-2])$/.test(id)
      ? id.slice(2).replace(/^0/, "")
      : undefined;
    const name =
      own<string>(modeNames, id) ?? (baseId && patchUnit(patch, baseId)?.name);
    return name ? { ...result, name: `${name} (ID ${id})` } : result;
  };
  const tech = (unitId: string, id: string) =>
    entry<PatchTech>("tech", id, patchTech(patch, unitId, id));
  const reinforcementSources = {
    item: patch?.items,
    spell: patch?.spells,
    specialist: patch?.specialists,
  };
  function reinforcementKind(id: string) {
    if (id === "0") return undefined;
    return (["item", "spell", "specialist"] as const).find((kind) =>
      Object.hasOwn(reinforcementSources[kind] ?? {}, id),
    );
  }
  function lookup(kind: CatalogKind, id: string, unitId?: string) {
    switch (kind) {
      case "unit":
        return unit(id);
      case "tech":
        return tech(unitId ?? "", id);
      case "item":
        return entry(kind, id, own(patch?.items, id));
      case "device":
        return entry(kind, id, own(patch?.devices, id));
      case "spell":
        return entry(kind, id, own(patch?.spells, id));
      case "specialist":
        return entry(kind, id, own(patch?.specialists, id));
      case "tower":
        return entry(kind, id, own(patch?.towers, id));
      case "blueprint":
        return entry(kind, id, own(patch?.blueprints, id));
      case "reinforcement": {
        const source = reinforcementKind(id);
        return entry(
          kind,
          id,
          id === "0"
            ? { name: "Skip", cost: null }
            : source && own(reinforcementSources[source], id),
        );
      }
    }
  }
  return { version: patch?.version, unit, tech, lookup, reinforcementKind };
}
