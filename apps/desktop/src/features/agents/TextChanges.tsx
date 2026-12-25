import { DesktopIcon } from "@/components/ui/desktop-icon";
import { textChanges } from "@/features/agents/text-changes";

const SAID = { removed: "Removed", added: "Added" } as const;
const MARK = { removed: "del", added: "ins" } as const;

/**
 * One text as it becomes another: kept words plain, the rest marked where it
 * stands in the running text, or as a block with a plus or minus beside it.
 */
export function TextChanges({
  before,
  after,
  marks = false,
}: {
  before: string;
  after: string;
  /** Each change as its own block with a plus or minus. */
  marks?: boolean;
}) {
  return (
    <div className="agent-text-changes" data-marks={marks || undefined}>
      {textChanges(before, after).map((piece, index) => {
        if (piece.kind === "same") return <p key={index}>{piece.text}</p>;
        const Mark = MARK[piece.kind];
        return marks ? (
          <p key={index} data-change={piece.kind}>
            <DesktopIcon
              name={piece.kind === "added" ? "Plus" : "Minus"}
              label={SAID[piece.kind]}
            />
            <span>{piece.text}</span>
          </p>
        ) : (
          <p key={index}>
            <Mark>
              <span className="sr-only">{SAID[piece.kind]}: </span>
              {piece.text}
            </Mark>
          </p>
        );
      })}
    </div>
  );
}
