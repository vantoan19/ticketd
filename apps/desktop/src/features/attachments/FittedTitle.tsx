import { useRef, type ReactElement, type ReactNode } from "react";
import { Tooltip } from "@/components/ui/tooltip";
import { fitTitle } from "./file-name";
import { useFilenameMeasure } from "./use-filename-measure";

/**
 * The viewer header's name: one line that gives way in the middle, as a card's
 * name does, so its end and extension stay visible. The full name is the
 * tooltip while it is cut and stays the accessible name.
 */
export function FittedTitle({
  name,
  heading,
}: {
  name: string;
  /** The heading element (dialog title or pane h2) that holds the text. */
  heading: (text: ReactNode) => ReactElement;
}) {
  const host = useRef<HTMLSpanElement>(null);
  const { width, measure } = useFilenameMeasure(host);
  const fitted = measure ? fitTitle(name, width, measure) : null;
  const shown = fitted?.cut ? (
    <>
      <span aria-hidden="true">{fitted.text}</span>
      <span className="sr-only">{name}</span>
    </>
  ) : (
    name
  );
  return (
    <span ref={host} className="attachment-preview-title">
      <Tooltip content={name} side="bottom" disabled={!fitted?.cut}>
        {heading(shown)}
      </Tooltip>
    </span>
  );
}
