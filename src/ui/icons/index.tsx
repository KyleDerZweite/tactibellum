import type { SVGProps } from "react";
import { technologyPaths } from "./technologyPaths";
import { unitPaths, unknownPath } from "./unitPaths";

type IconProps = Omit<SVGProps<SVGSVGElement>, "children" | "viewBox"> & {
  size?: number | string;
};

function SchematicIcon({
  path,
  size = 24,
  ...props
}: IconProps & { path: string }) {
  return (
    <svg
      viewBox="-11 -11 22 22"
      width={size}
      height={size}
      fill="none"
      stroke="currentColor"
      strokeWidth={1.4}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      {...props}
    >
      <path d={path} />
    </svg>
  );
}

export function UnitIcon({ unitId, ...props }: IconProps & { unitId: string }) {
  return (
    <SchematicIcon path={unitPaths.get(unitId) ?? unknownPath} {...props} />
  );
}

// Board units already have an SVG and use its coordinate system and team color.
export function UnitIconPath({
  unitId,
  ...props
}: Omit<SVGProps<SVGPathElement>, "d"> & { unitId: string }) {
  return (
    <path
      d={unitPaths.get(unitId) ?? unknownPath}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      {...props}
    />
  );
}

export function TechnologyIcon({
  name,
  ...props
}: IconProps & { name: string }) {
  return (
    <SchematicIcon
      path={technologyPaths.get(name.trim().toLowerCase()) ?? unknownPath}
      {...props}
    />
  );
}
