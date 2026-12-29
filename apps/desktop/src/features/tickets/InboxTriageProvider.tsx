import type { Entry } from "@/lib/api/inbox";
import { useStatusLine } from "@/components/ui/use-status-line";
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  InboxTriageContext,
  type TriageSelection,
} from "./inbox-triage-context";
export function InboxTriageProvider({
  active,
  preserveSelection = false,
  children,
  onSelectionChange,
  onDismiss,
}: {
  active: boolean;
  /** Pause the current Inbox visit while Settings is open for Evidence. */
  preserveSelection?: boolean;
  children: ReactNode;
  onSelectionChange?: (selection: TriageSelection | null) => void;
  onDismiss?: () => void;
}) {
  const line = useStatusLine();
  const inInboxVisit = active || preserveSelection;
  const [wasInInboxVisit, setWasInInboxVisit] = useState(inInboxVisit);
  const [selection, setSelection] = useState<TriageSelection | null>(null);
  const selectionVersion = useRef(0);
  const choose = (next: TriageSelection | null) => {
    selectionVersion.current += 1;
    if (next === null) onDismiss?.();
    setSelection(next);
  };
  const [position, storePosition] = useState<{
    index: number;
    total: number;
  } | null>(null);
  const setPosition = useCallback(
    (next: { index: number; total: number } | null) => {
      storePosition((previous) =>
        previous?.index === next?.index && previous?.total === next?.total
          ? previous
          : next,
      );
    },
    [],
  );
  const walk = useRef<(direction: 1 | -1) => void>(() => {});
  const adjacent = useCallback(
    (direction: 1 | -1) => walk.current(direction),
    [],
  );
  const registerWalk = useCallback((callback: (direction: 1 | -1) => void) => {
    walk.current = callback;
  }, []);
  const planReview = useRef<(entry: Entry) => void>(() => {});
  const nextPlanReview = useCallback(
    (entry: Entry) => planReview.current(entry),
    [],
  );
  const registerPlanReview = useCallback((callback: (entry: Entry) => void) => {
    planReview.current = callback;
  }, []);
  useEffect(() => {
    onSelectionChange?.(active ? selection : null);
  }, [active, selection, onSelectionChange]);
  if (wasInInboxVisit !== inInboxVisit) {
    setWasInInboxVisit(inInboxVisit);
    setSelection(null);
    setPosition(null);
  }
  return (
    <InboxTriageContext
      value={{
        selection: active ? selection : null,
        getSelectionVersion: () => selectionVersion.current,
        line,
        choose,
        chatId: active && selection?.kind === "chat" ? selection.chat.id : null,
        position,
        setPosition,
        adjacent,
        registerWalk,
        nextPlanReview,
        registerPlanReview,
      }}
    >
      {children}
    </InboxTriageContext>
  );
}
