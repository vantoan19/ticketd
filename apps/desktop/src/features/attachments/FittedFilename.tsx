import { useMemo, useRef } from "react";
import { SearchHighlight } from "@/components/ui/search-highlight";
import { Tooltip } from "@/components/ui/tooltip";
import { breakable, fitName } from "./file-name";
import { useFilenameMeasure } from "./use-filename-measure";

/**
 * The parts of a one-line name: `cut` parts give way with an ellipsis, `keep` parts
 * never do. While searching, the name is cut around the match, so it stays in view.
 */
function oneLine(name: string, query: string) {
  const at = query ? name.toLowerCase().indexOf(query.toLowerCase()) : -1;
  const dot = name.lastIndexOf(".");
  const part = (text: string, cut: boolean) =>
    text && (
      <span data-part={cut && text.length > 4 ? "cut" : "keep"}>{text}</span>
    );
  if (at < 0) {
    if (name.length < 16) return part(name, true);
    const end =
      dot > 0 && name.length - dot < 7 ? Math.max(6, dot - 5) : name.length - 7;
    return (
      <>
        {part(name.slice(0, end), true)}
        {part(name.slice(end), false)}
      </>
    );
  }
  const tail = Math.max(at + query.length, dot - (at > 0 && at < 10 ? 2 : 4));
  return (
    <>
      {part(name.slice(0, at), at > 9)}
      <mark className="ui-search-match">
        {name.slice(at, at + query.length)}
      </mark>
      {part(name.slice(at + query.length, tail), true)}
      {part(name.slice(tail), false)}
    </>
  );
}

/** A Files row or contact sheet tile can show a longer ending than a Ticket file card. */
export function FittedFilename({
  name,
  className,
  query = "",
  single = false,
  wrap = false,
}: {
  name: string;
  className: string;
  query?: string;
  /** One line, cut in the middle so the ending stays. */
  single?: boolean;
  /** With `single`: a name that fits two lines whole is shown on both (the open row). */
  wrap?: boolean;
}) {
  const element = useRef<HTMLSpanElement>(null);
  const { width, measure } = useFilenameMeasure(element, false);
  const lines = useMemo(
    () =>
      measure && width > 2
        ? fitName(name, measure, width - 2, 28).lines
        : undefined,
    [name, width, measure],
  );
  const highlight = (text: string) =>
    query ? <SearchHighlight text={text} terms={[query]} /> : breakable(text);
  if (single) {
    const whole =
      wrap &&
      !query &&
      measure !== null &&
      width > 2 &&
      measure(name) > width - 2 &&
      !fitName(name, measure, width - 2).cut;
    return (
      <Tooltip content={name}>
        <span
          ref={element}
          className={whole ? className : `${className} attachment-name-line`}
        >
          {whole ? name : oneLine(name, query)}
        </span>
      </Tooltip>
    );
  }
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
