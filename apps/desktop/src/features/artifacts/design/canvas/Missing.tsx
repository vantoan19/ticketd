/**
 * What an imported canvas asks for and does not get: a notice, the files behind it,
 * and the names on each screen.
 */
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Tooltip } from "@/components/ui/tooltip";
import type { DesignMissing } from "@/lib/api/bindings/DesignMissing";
import { CanvasNotice, CanvasPanel } from "./floats";

const WORDS = ["Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine"];

function counted(count: number, one: string, many: string) {
  return count === 1
    ? `One ${one}`
    : `${WORDS[count - 2] ?? count} ${many}`;
}

function listed(names: string[]) {
  return names.length === 2
    ? `${names[0]} and ${names[1]}`
    : (names[0] ?? "");
}

/** Every file or component that is missing, with the screens that ask for it. */
function byName(missing: DesignMissing[], key: "files" | "components") {
  const found = new Map<string, string[]>();
  for (const each of missing)
    for (const name of each[key])
      found.set(name, [...(found.get(name) ?? []), each.screen]);
  return [...found];
}

export function MissingParts({
  missing,
  screens,
  zip,
  shown,
  onShown,
  onClose,
}: {
  missing: DesignMissing[];
  /** Every screen's title by its ID. */
  screens: Map<string, string>;
  /** Shown from the ZIP itself, not from its converted files. */
  zip: boolean;
  shown: boolean;
  onShown: (shown: boolean) => void;
  onClose: () => void;
}) {
  const files = byName(missing, "files");
  const components = byName(missing, "components");
  const lacking = new Set(missing.map((each) => each.screen));
  const whole = [...screens].filter(([id]) => !lacking.has(id));
  if (shown) {
    const where = (ids: string[]) =>
      ids.length > 2
        ? `On ${ids.length} screens`
        : `On ${ids.map((id) => screens.get(id) ?? id).join(" and ")}`;
    return (
      <CanvasPanel title="Missing" onClose={() => onShown(false)}>
        <ul className="design-left-out">
          {files.map(([name, ids]) => (
            <li key={name}>
              <p>{name}</p>
              <small>{where(ids)}</small>
            </li>
          ))}
          {components.map(([name, ids]) => (
            <li key={name}>
              <p>{name}</p>
              <small>Component. {where(ids)}</small>
            </li>
          ))}
        </ul>
      </CanvasPanel>
    );
  }
  const from = zip ? "ZIP" : "Design";
  const title = files.length
    ? `${counted(files.length, "file is", "files are")} missing from this ${from}`
    : `${counted(components.length, "component", "components")} can’t be shown`;
  const sentence = !whole.length
    ? "Every screen opens, with those parts left empty."
    : whole.length <= 2
      ? `${listed(whole.map(([, name]) => name))} ${whole.length === 1 ? "is" : "are"} ready.`
      : `The other ${whole.length} screens are ready.`;
  return (
    <CanvasNotice
      title={title}
      sentence={sentence}
      actions={[{ label: "Show files", run: () => onShown(true) }]}
      onClose={onClose}
    />
  );
}

/** On a screen: the names of what it does not get. */
export function ScreenMissing({ missing }: { missing: DesignMissing }) {
  const names = [...missing.files, ...missing.components];
  const more = names.length - 2;
  return (
    <Tooltip content={`Missing: ${names.join(", ")}`}>
      <span className="design-screen-missing" data-keep-size="" data-float="">
        <DesktopIcon name="FileQuestion" size={13} />
        <span>
          Missing {names.slice(0, 2).join(", ")}
          {more > 0 && ` +${more}`}
        </span>
      </span>
    </Tooltip>
  );
}
