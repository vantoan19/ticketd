/** What the last request brought, on the line above the field. */
import type { ReactNode } from "react";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { FieldLine } from "../comments/FieldLine";
import { useHarnessNamed } from "./use-harness-named";

export function BroughtLine({
  by,
  mark,
  words,
  links,
  actions,
  onPoint,
  short,
}: {
  /** The harness that did it, by name or id. */
  by: string;
  /** Instead of the harness's mark, such as a Personal Agent's face. */
  mark?: ReactNode;
  words: string | null;
  /** Leads to what changed. */
  links?: ReactNode;
  actions?: ReactNode;
  /** The pointer rests on the words, or has left them. */
  onPoint?: (resting: boolean) => void;
  short?: boolean;
}) {
  const harness = useHarnessNamed(by);
  return (
    <FieldLine
      mark={
        mark ?? (
          <HarnessMark
            harness={harness?.id ?? by}
            markId={harness?.mark_id}
            name={harness?.name ?? by}
          />
        )
      }
      actions={actions}
      {...(short && { short })}
    >
      <span
        className="design-brought-words"
        onPointerEnter={onPoint && (() => onPoint(true))}
        onPointerLeave={onPoint && (() => onPoint(false))}
      >
        {words}
      </span>
      {links}
    </FieldLine>
  );
}
