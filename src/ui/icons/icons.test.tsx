import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { armoryUnits } from "../../core/game-data/armory";
import { patchFor } from "../workspace/patches";
import { TechnologyIcon, UnitIcon } from "./index";

function pathFrom(markup: string) {
  return markup.match(/<path d="([^"]+)"/)?.[1];
}

it("gives every bundled armory unit a distinct schematic", () => {
  const patch = patchFor();
  if (!patch) throw new Error("Bundled patch required");
  const ids = Object.keys(armoryUnits(patch));
  const fallback = pathFrom(
    renderToStaticMarkup(<UnitIcon unitId="unknown" />),
  );
  const paths = ids.map((unitId) =>
    pathFrom(renderToStaticMarkup(<UnitIcon unitId={unitId} />)),
  );

  expect(fallback).toBeTruthy();
  expect(paths).not.toContain(undefined);
  expect(paths).not.toContain(fallback);
  expect(new Set(paths).size).toBe(ids.length);
});

it("maps every bundled armory technology and normalizes catalog whitespace", () => {
  const patch = patchFor();
  if (!patch) throw new Error("Bundled patch required");
  const fallback = pathFrom(
    renderToStaticMarkup(<TechnologyIcon name="Unknown technology" />),
  );

  expect(fallback).toBeTruthy();
  for (const unit of Object.values(armoryUnits(patch))) {
    for (const { name } of Object.values(unit.techs)) {
      const path = pathFrom(
        renderToStaticMarkup(<TechnologyIcon name={name} />),
      );
      expect(path, name).toBeTruthy();
      expect(path, name).not.toBe(fallback);
    }
  }
});
