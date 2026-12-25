import { DesktopIcon } from "@/components/ui/desktop-icon";
import { textChanges } from "@/features/agents/text-changes";

const SAID = { removed: "Removed", added: "Added" } as const;

/** One text as it becomes another: kept words plain, the rest marked. */
export function TextChanges({
  before,
  after,
  marks = false,
}: {
  before: string;
  after: string;
  /** A plus or minus beside each change. */
  marks?: boolean;
}) {
  return (
    <div className="agent-text-changes">
      {textChanges(before, after).map((piece, index) =>
        piece.kind === "same" ? (
          <p key={index}>{piece.text}</p>
        ) : (
          <p key={index} data-change={piece.kind}>
            {marks && (
              <DesktopIcon name={piece.kind === "added" ? "Plus" : "Minus"} />
            )}
            <span className="sr-only">{SAID[piece.kind]}: </span>
            <span>{piece.text}</span>
          </p>
        ),
      )}
    </div>
  );
}
