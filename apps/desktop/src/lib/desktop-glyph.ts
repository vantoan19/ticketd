import { createLucideIcon, type IconNode, type LucideIcon } from "lucide-react";
import names from "@/assets/icons/icons.json";

const drawings = import.meta.glob<string>("../assets/icons/svg/*.svg", {
  eager: true,
  query: "?raw",
  import: "default",
});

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

/**
 * The desktop set's drawing under Lucide's own class and props, for a caller
 * that passes an icon component or styles by that class.
 */
export function desktopGlyph(name: keyof typeof names): LucideIcon {
  const kebab = name.replace(/([a-z])([A-Z0-9])/g, "$1-$2").toLowerCase();
  return createLucideIcon(
    kebab,
    nodes(drawings[`../assets/icons/${names[name]}`] ?? ""),
  );
}
