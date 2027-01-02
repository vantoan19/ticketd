import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import type { TemplatePart } from "./api";
import type { DialogRow } from "./choice";

const ICONS: Partial<Record<TemplatePart, DesktopIconName>> = {
  types: "Shapes",
  workflows: "Workflow",
  fields: "SlidersHorizontal",
  tags: "Tag",
  instructions: "BookOpenText",
  agents: "Bot",
  automations: "Workflow",
};

/** One row for each part: what is new, and under it what you should know. */
export function AddsTable({ rows }: { rows: readonly DialogRow[] }) {
  return (
    <ul className="tpl-adds">
      {rows.map((row) => (
        <li key={row.part}>
          <DesktopIcon name={ICONS[row.part] ?? "FileText"} />
          <span>{row.label}</span>
          <span>
            {row.added}
            {row.notes.map((note) => (
              <small key={note}>{note}</small>
            ))}
          </span>
        </li>
      ))}
    </ul>
  );
}
