/** What the last request brought, on the line above the field. */
import type { ReactNode } from "react";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { FieldLine } from "../comments/FieldLine";

export function BroughtLine({
  by,
  words,
  links,
  actions,
  onPoint,
}: {
  /** The harness that did it. */
  by: string;
  words: string;
  /** Leads to what changed. */
  links?: ReactNode;
  actions?: ReactNode;
  /** The pointer rests on the words, or has left them. */
  onPoint?: (resting: boolean) => void;
}) {
  return (
    <FieldLine
      mark={<HarnessMark harness={by} name={by} />}
      actions={actions}
    >
      <span
        onPointerEnter={onPoint && (() => onPoint(true))}
        onPointerLeave={onPoint && (() => onPoint(false))}
      >
        {words}
      </span>
      {links}
    </FieldLine>
  );
}
