/** What of the list of screens is not used: a notice, and the entries behind it. */
import type { DesignOmission } from "@/lib/api/bindings/DesignOmission";
import { CanvasNotice, CanvasPanel } from "./floats";

const PLACE: Record<DesignOmission["list"], string> = {
  screens: "Screen",
  states: "State",
  flows: "Flow",
  pages: "Page",
  sections: "Section",
  notes: "Note",
  controls: "Control",
};

function headline(omitted: DesignOmission[]) {
  const [first] = omitted;
  const one = omitted.length === 1;
  if (omitted.some((each) => !each.left_out))
    return "Part of the list of screens is not used";
  const screens = omitted.every(
    (each) => each.list === "screens" || each.list === "states",
  );
  if (one)
    return screens && first
      ? "One screen was left out"
      : "One entry was left out";
  return `${omitted.length} ${screens ? "screens" : "entries"} were left out`;
}

function sentence(omitted: DesignOmission[], ready: number) {
  const names = omitted.map((each) => each.name);
  const said =
    omitted.length === 1
      ? omitted[0]!.problem
      : `${names.slice(0, 3).join(", ")}${names.length > 3 ? ` and ${names.length - 3} more` : ""}.`;
  const screens = omitted.some(
    (each) =>
      each.left_out && (each.list === "screens" || each.list === "states"),
  );
  if (!screens) return said;
  return `${said} ${ready === 1 ? "The other screen is ready." : `The other ${ready} screens are ready.`}`;
}

export function LeftOut({
  omitted,
  ready,
  shown,
  onShown,
  onClose,
}: {
  omitted: DesignOmission[];
  /** How many screens and states the canvas has. */
  ready: number;
  /** The entries are open in their panel, in place of the notice. */
  shown: boolean;
  onShown: (shown: boolean) => void;
  onClose: () => void;
}) {
  if (shown)
    return (
      <CanvasPanel
        title={omitted.length === 1 ? omitted[0]!.name : "Left out"}
        onClose={() => onShown(false)}
      >
        <ul className="design-left-out">
          {omitted.map((each, index) => (
            <li key={index}>
              <small>
                {each.place > 0 && `${PLACE[each.list]} ${each.place} · `}
                ticketd-design.json, line {each.line}
              </small>
              <p>{each.problem}</p>
              {each.fix && <p>{each.fix}</p>}
            </li>
          ))}
        </ul>
      </CanvasPanel>
    );
  return (
    <CanvasNotice
      title={headline(omitted)}
      sentence={sentence(omitted, ready)}
      actions={[
        {
          label: omitted.length === 1 ? "Show entry" : "Show entries",
          run: () => onShown(true),
        },
      ]}
      onClose={onClose}
    />
  );
}
