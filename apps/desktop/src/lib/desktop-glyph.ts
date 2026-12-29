import { createElement, forwardRef } from "react";
import {
  Icon as LucideIconBase,
  type IconNode,
  type LucideIcon,
  type LucideIconData,
  type LucideProps,
} from "lucide-react";
import names from "@/assets/icons/icons.json";

const drawings = import.meta.glob<string>("../assets/icons/svg/*.svg", {
  eager: true,
  query: "?raw",
  import: "default",
});

export type DesktopIconName = keyof typeof names;

/** Raw checked-in SVG markup for a desktop icon drawing. */
export function desktopIconSvg(name: DesktopIconName): string | undefined {
  return drawings[`../assets/icons/${names[name]}`];
}

/** One drawing's elements, with attributes spelled as React takes them. */
function nodes(svg: string): IconNode {
  const body = svg.includes("<svg")
    ? svg.slice(svg.indexOf(">") + 1, svg.lastIndexOf("</svg>"))
    : svg;
  return [...body.matchAll(/<([a-z]+)([^>]*?)\/?>/g)].map((element, key) => [
    element[1] as IconNode[number][0],
    {
      key: String(key),
      ...Object.fromEntries(
        [...(element[2] ?? "").matchAll(/([a-z-]+)="([^"]*)"/g)].map(
          (attribute) => [
            (attribute[1] ?? "").replace(/-([a-z])/g, (dash) =>
              dash.charAt(1).toUpperCase(),
            ),
            attribute[2] ?? "",
          ],
        ),
      ),
    },
  ]);
}

const parsedIcons = new Map<DesktopIconName, LucideIconData>();

function iconData(name: DesktopIconName): LucideIconData {
  const cached = parsedIcons.get(name);
  if (cached) return cached;
  const kebab = (
    name
      .replace(/([a-z])([A-Z0-9])/g, "$1-$2")
      .toLowerCase()
      .match(/\d+[xX]\d+|[A-Z]?[a-z]+|[A-Z]|\d+/g) ?? []
  ).join("-");
  const data: LucideIconData = {
    name: kebab,
    size: 24,
    node: nodes(desktopIconSvg(name) ?? ""),
  };
  parsedIcons.set(name, data);
  return data;
}

/**
 * The desktop set's drawing under Lucide's own class and props, for a caller
 * that passes an icon component or styles by that class. Parses the SVG nodes
 * lazily on first render rather than at module evaluation time.
 */
export function desktopGlyph(name: DesktopIconName): LucideIcon {
  const Glyph = forwardRef<SVGSVGElement, Omit<LucideProps, "ref">>(
    function DesktopGlyph(props, ref) {
      return createElement(LucideIconBase, {
        ...props,
        ref,
        icon: iconData(name),
      });
    },
  );
  Glyph.displayName = name;
  return Glyph;
}
