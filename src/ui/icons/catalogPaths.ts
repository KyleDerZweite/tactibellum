// Original silhouettes use the primary effect or the unit deployed by the entry.
const shield = "M4 4l8-2 8 2v7c0 5-4 8-8 11-4-3-8-6-8-11z";
const bolt = "m13 2-8 12h6l-1 8 9-12h-6z";
const sight =
  "M12 3v4m0 10v4M3 12h4m10 0h4 M12 6a6 6 0 1 0 0 12 6 6 0 1 0 0-12";
const armor = "M3 9l9-5 9 5-9 5z M3 14l9 5 9-5";
const core = "M12 3l8 5v8l-8 5-8-5V8z";
const bomb = "M12 8a6 6 0 1 0 0 12 6 6 0 1 0 0-12 M12 8V5l3-2";
const burst = "m12 2 2 7 7-2-5 5 6 3-7 1-3 6-2-6-7 1 5-5-4-4 6 1z";
const missile = "M4 20 8 10l7-7 6 1-1 6-7 7z M10 12l3 3";
const arrowUp = "M12 20V4m-5 5 5-5 5 5";
const plus = "M8 12h8m-4-4v8";
const beacon =
  "M5 20h14m-7-1V7m-3 6a5 5 0 0 1 0-6m6 0a5 5 0 0 1 0 6m-9 2a8 8 0 0 1 0-10m12 0a8 8 0 0 1 0 10";
const recovery = "M6 19a8 8 0 1 0-2-7 M4 17v-6h6 M9 12h6m-3-3v6";
const oil = `${bomb} M10 13l2-3 2 3a2 2 0 1 1-4 0z`;
const drop = "M4 6h16l-3 6H7z M7 12l2 5h6l2-5 M9 17v4h6v-4";
const speed = "m3 7 6 5-6 5m5-10 6 5-6 5m5-10 6 5-6 5";
const flame = "M12 2c2 6 7 8 7 13a7 7 0 1 1-14 0c0-3 2-5 4-7 0 4 2 4 3 2z";
const training = "m3 16 5-5 3 3 8-9m-5 0h5v5 M4 21h16";
const interference = "M3 14c3-9 5-9 9 0s6 9 9 0 M5 4l14 16";
const factory = "M3 15V7h5l4 4 4-4h5v8 M3 16h18v5H3z";

export const itemPaths = new Map<string, string>([
  ["1305001", "M5 20 15 4l4-1v5L9 22z M7 15l4 2"],
  ["1305002", "M5 20 15 4l4-1v5L9 22z M12 14l7 1m-2-1 2-4"],
  ["1305003", `${armor} M12 1v4m-2-2h4`],
  ["1306001", `${factory} M7 18h10`],
  ["1306002", `${factory} M8 18h2m4 0h2`],
  ["1306003", `${factory} M12 16v5`],
  ["1307001", `${shield} M6 9h12`],
  ["1308001", interference],
  [
    "1309001",
    "M4 4v5m0-5h5m11 0h-5m5 0v5 M4 20v-5m0 5h5m11 0h-5m5 0v-5 M8 8l4 4 4-4m-4 4v5",
  ],
  ["13010001", `${shield} M9 8h6v7H9z`],
  ["13020001", `M4 6h16v13H4z ${plus}`],
  ["13030001", sight],
  ["13030002", armor],
  ["13030003", "M4 4h16v16H4z M8 8h8v8H8z M3 9h2m14 6h2"],
  ["13030004", `${core} ${plus}`],
  ["13030005", speed],
  ["13030006", `${armor} M4 18l8 4 8-4`],
  ["13030007", `${core} M7 12h10m-5-5v10m-3-8 6 6`],
  ["13030008", "M3 3h18v18H3z M7 7h10v10H7z M10 10h4v4h-4z"],
  ["13030009", `${core} M10 12h4m-2-2v4`],
  ["13030010", `${core} M8 15l-1-6 5 3 5-3-1 6z`],
  ["13030521", `${sight} M17 4l3-2`],
  ["13030522", "M6 6h12v12H6z M2 10h4m12 4h4 M9 9h6v6H9z"],
  ["13030523", `${armor} M10 10h4`],
  ["13040001", drop],
  ["13150101", "M4 20 13 6l5-2 1 5-10 13z M4 8l2 2m0-7-1 3m3 0h3"],
]);

export const spellPaths = new Map<string, string>([
  ["100002", flame],
  ["200001", `${bolt} M2 12h3m14 0h3`],
  ["200002", `${bolt} M4 4l3 3m10 10 3 3`],
  ["200003", "m12 2 2 8 8 2-8 2-2 8-2-8-8-2 8-2z M3 3l3 3m12 12 3 3"],
  ["300001", missile],
  ["300003", "M4 4h16 M8 7l2 11m4-11-2 11m6-11-4 11 M5 21h14"],
  ["300004", "M5 12a7 7 0 1 1 14 0z M10 12h4v6h3v3H7v-3h3z"],
  ["300005", `${bolt} M3 4h5m8 16h5`],
  ["300006", "M12 3a9 9 0 1 0 0 18 9 9 0 1 0 0-18 M3 12h5m8 0h5m-9-4v8"],
  ["300007", "M3 21 18 6m-7 1 10-4-4 10 M3 16l5 5"],
  ["300016", `${missile} M7 17l3 3m-5-5 3 3`],
  ["400002", oil],
  ["400003", `${bomb} M8 15h8m-6 2h4`],
  ["500002", "M12 2c3 6 7 9 7 13a7 7 0 1 1-14 0c0-4 4-7 7-13z M9 15h6m-3-2v4"],
  [
    "600002",
    "M3 17h18 M6 13a3 3 0 0 1 2-5 4 4 0 1 1 8 0 3 3 0 0 1 2 5 M8 21h8",
  ],
  ["800001", `${shield} M12 4v10m-3-3 3 3 3-3`],
  ["900001", recovery],
  ["1000001", "M4 7h16m-5-4 5 4-5 4M20 17H4m5-4-5 4 5 4"],
  ["1100001", training],
  [
    "1200001",
    "M2 10h20m-20 4h20 M6 20c0-4 3-6 6-6s6 2 6 6 M12 12V4m-3 3 3-3 3 3",
  ],
  ["1200002", "M5 15h14L12 5 9 10H5z M6 15v5m11-5v5 M3 13l3-4"],
  ["1200003", "m2 9 4-3 4 3-4-1z m8 6 4-3 4 3-4-1z m4-8 4-3 4 3-4-1z M3 20h18"],
  ["1200004", "M3 15 6 8h12l3 7-4 3H7z M8 11h8 M5 21h14"],
  ["1200005", `${flame} M2 22h20`],
  ["1500001", beacon],
  ["1500002", `${beacon} M10 22h4`],
]);

export const devicePaths = new Map([
  ["10001", `${shield} M7 12h10`],
  ["20001", `${missile} M3 22h17`],
  ["30001", `${missile} M4 7l3-3m9 13 3 3`],
]);

export const towerPaths = new Map([
  ["1", "M3 8h18v12H3z M7 6V3h10v3 M8 14h8m-4-4v8"],
  ["3", `M4 6h16v15H4z M6 13h3m2 0h3m2 0h3`],
  ["4", `M4 6h16v15H4z ${arrowUp}`],
  ["5", sight],
  ["6", speed],
]);

export const blueprintPaths = new Map([
  ["1", oil],
  ["2", recovery],
  ["3", beacon],
  ["4", "M4 19 19 4m-6 0h6v6 M6 7h4m-2-2v4"],
  ["5", `${shield} ${plus}`],
  ["401", "M4 19 19 4m-6 0h6v6 M5 7h5m-5 3h5"],
  ["501", `${shield} M8 10h8m-8 4h8`],
]);

export function specialistPath(name: string) {
  if (/supply|cost|manufacturing|recruitment/i.test(name))
    return towerPaths.get("1");
  if (/shield|defensi|fortified|armor/i.test(name)) return shield;
  if (/missile/i.test(name)) return missile;
  if (/range|laser|target|fire control/i.test(name)) return sight;
  if (/training|elite|research/i.test(name)) return training;
  if (/speed|teleport|cooldown/i.test(name)) return speed;
  if (/offensive|amplify|power/i.test(name)) return burst;
  if (/equipment|deployment/i.test(name)) return drop;
  return core;
}
