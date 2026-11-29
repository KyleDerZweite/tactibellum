import { UnitIconPath } from "../icons";
import type { DisplayUnit } from "./boardUnits";

export function MechGlyph({
  data: { unit },
  transform,
}: {
  data: DisplayUnit;
  transform?: string;
}) {
  return (
    <UnitIconPath
      unitId={unit.unitId}
      className="board-glyph"
      transform={transform}
    />
  );
}
