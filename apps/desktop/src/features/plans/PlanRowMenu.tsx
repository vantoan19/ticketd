import { useCallback, useState, type ReactElement } from "react";
import { lazyView } from "@/app/lazy-view";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import type { ContextRing } from "@/components/ui/context-menu-target";
import type { PlanMenuAction } from "./PlanRowMenuBody";

const LazyPlanRowMenuBody = lazyView(() =>
  import("./PlanRowMenuBody").then((module) => module.PlanRowMenuBody),
);

const LazyPlanRowMenuHost = lazyView(() =>
  import("./PlanRowMenuBody").then((module) => module.PlanRowMenuHost),
);

const preloadPlanRowMenu = () =>
  LazyPlanRowMenuBody.isLoaded() && LazyPlanRowMenuHost.isLoaded()
    ? undefined
    : Promise.all([
        LazyPlanRowMenuBody.preload(),
        LazyPlanRowMenuHost.preload(),
      ]);

/**
 * A Plan card or sidebar item that opens the Plan's shared actions on
 * right-click or Shift+F10, without opening the Plan. Rename opens a small
 * dialog; Archive and Reactivate act at once with Undo.
 */
export function PlanRowMenu({
  plan,
  onOpen,
  selected = false,
  ring = "row",
  children,
}: {
  plan: { id: string; name: string; archived: boolean };
  onOpen: () => void;
  selected?: boolean;
  ring?: ContextRing;
  children: ReactElement;
}) {
  const [activated, setActivated] = useState(false);
  const [pendingAction, setPendingAction] = useState<PlanMenuAction | null>(
    null,
  );
  const clearAction = useCallback(() => setPendingAction(null), []);

  return (
    <>
      <ContextMenuTarget
        label={`${plan.name} actions`}
        ring={ring}
        selected={selected}
        preload={preloadPlanRowMenu}
        onOpenChange={(next) => {
          if (next) setActivated(true);
        }}
        menu={() => (
          <LazyPlanRowMenuBody
            plan={plan}
            onOpen={onOpen}
            onAction={setPendingAction}
          />
        )}
      >
        {children}
      </ContextMenuTarget>
      {activated && (
        <LazyPlanRowMenuHost
          plan={plan}
          pendingAction={pendingAction}
          onClearAction={clearAction}
        />
      )}
    </>
  );
}
