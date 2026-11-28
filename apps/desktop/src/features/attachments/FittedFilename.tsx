import { useMemo, useRef } from "react";
import { SearchHighlight } from "@/components/ui/search-highlight";
import { Tooltip } from "@/components/ui/tooltip";
import { breakable, fitName } from "./file-name";
import { useFilenameMeasure } from "./use-filename-measure";

/** A Files row or contact sheet tile can show a longer ending than a Ticket file card. */
export function FittedFilename({
  name,
  className,
  query = "",
}: {
  name: string;
  className: string;
  query?: string;
}) {
  const element = useRef<HTMLSpanElement>(null);
  const { width, measure } = useFilenameMeasure(element, false);
  const lines = useMemo(
    () =>
      measure && width > 2
        ? fitName(name, measure, { width: width - 2, keep: 28 }).lines
        : undefined,
    [name, width, measure],
  );
  const highlight = (text: string) =>
    query ? <SearchHighlight text={text} terms={[query]} /> : breakable(text);
  return (
    <Tooltip content={name} disabled={!lines}>
      <span ref={element} className={className}>
        {lines
          ? lines.map((line, index) => (
              <span key={index} className="attachment-fitted-name-line">
                {highlight(line)}
              </span>
            ))
          : highlight(name)}
      </span>
    </Tooltip>
  );
}
