import type { ReactNode } from "react";
import type { PlanViewState } from "../usePlanView";
import type { View } from "@/lib/api/plans";

export type PlanRecordColumnProps = {
  view: View;
  state: PlanViewState;
  head: ReactNode;
  wrapUp: ReactNode;
  visible: boolean;
  shortcutsActive: boolean;
  onUnreadChange?: (unread: boolean) => void;
};

/** Stub from the seed commit; the Plan record column replaces this body. */
export function PlanRecordColumn({ head, wrapUp }: PlanRecordColumnProps) {
  return (
    <section
      className="plan-record-column"
      data-testid="plan-record-column"
      aria-label="Plan record"
    >
      {head}
      {wrapUp}
    </section>
  );
}
