import type { ReactNode } from "react";
import { WaitingImmediateContext } from "@/lib/waiting-context";

/**
 * Renders placeholders only once `when` is true (after the shared 300 ms clock),
 * marks nested `<Skeleton />` elements immediate so they never double-delay, and
 * emits a single `role="status"` announcement when `label` is provided.
 */
export function WaitingGate({
  when,
  label,
  children,
}: {
  when: boolean;
  label?: string | undefined;
  children: ReactNode;
}) {
  if (!when) return null;
  return (
    <WaitingImmediateContext value={true}>
      {label ? (
        <div role="status" aria-label={label}>
          {children}
        </div>
      ) : (
        children
      )}
    </WaitingImmediateContext>
  );
}
