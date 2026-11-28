import type { CatalogKind } from "../../core/game-data";
import {
  blueprintPaths,
  devicePaths,
  itemPaths,
  specialistPath,
  spellPaths,
  towerPaths,
} from "./catalogPaths";

const symbols: Partial<Record<CatalogKind, string>> = {
  item: "M4 7h16v13H4z M8 7V4h8v3 M9 13h6 M12 10v6",
  device: "M3 6h18v12H3z M7 3v3m5-3v3m5-3v3M7 18v3m5-3v3m5-3v3 M8 12h8",
  spell: "m13 2-8 12h6l-1 8 9-12h-6z",
  tower: "M3 21h18 M7 21l3-12h4l3 12 M7 9h10V5H7z M12 5V2",
  specialist:
    "m12 3 2.6 5.4 6 .9-4.3 4.2 1 6-5.3-2.8-5.3 2.8 1-6-4.3-4.2 6-.9z",
  reinforcement: "M3 18v3h18v-3 M12 3v13 M7 11l5 5 5-5",
  blueprint: "M5 3h11l3 3v15H5z M15 3v5h4 M8 12h8 M8 16h8",
};

const entryPaths: Partial<Record<CatalogKind, Map<string, string>>> = {
  blueprint: blueprintPaths,
  device: devicePaths,
  item: itemPaths,
  spell: spellPaths,
  tower: towerPaths,
};

const unknownIcon = "M9 8a3 3 0 1 1 5 2.4c-1.5 0.9-2 1.6-2 3.6 M12 18v1";

export function CatalogIcon({
  kind,
  entry,
}: {
  kind: CatalogKind;
  entry?: { id: string; name: string; isUnknown?: boolean };
}) {
  const family =
    kind === "specialist" && entry ? specialistPath(entry.name) : undefined;
  const byId = entryPaths[kind];
  const path = entry?.isUnknown
    ? unknownIcon
    : ((entry && byId?.get(entry.id)) ?? family ?? symbols[kind]);
  if (!path) return null;
  return (
    <svg
      aria-hidden="true"
      className="catalog-icon"
      viewBox="0 0 24 24"
      width="18"
      height="18"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.6"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d={path} />
    </svg>
  );
}
