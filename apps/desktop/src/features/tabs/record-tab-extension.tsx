import { Suspense, type ReactNode } from "react";
import type { Project } from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";
import type { OwnerTab, OwnerTabs } from "./owner-tabs";
import type { MainObjectTabsExtensions } from "./main-object-tabs-context";
import type { RecordTabTarget } from "./record-tab-navigation";
import { pinned } from "@/features/artifacts/chat/pinned-tab";

import { LazyRecordTabStage as RecordTabStage } from "./LazyRecordTabStage";

export type RecordTabExtensionOptions = {
  projects: Project[];
  plans: Plan[];
  onPromoteRecord: (target: RecordTabTarget) => void;
};

function openRecordInMainStore(
  store: OwnerTabs,
  target: RecordTabTarget,
  options?: { keep?: boolean | undefined },
) {
  if (target.recordKind === "ticket") {
    store.open(
      {
        kind: "record",
        recordKind: "ticket",
        id: target.reference,
        reference: target.reference,
        title: target.title ?? target.reference,
      },
      options?.keep ? { keep: true } : undefined,
    );
    return;
  }
  store.open(
    {
      kind: "record",
      recordKind: "plan",
      id: target.id,
      title: target.title ?? "Plan",
    },
    options?.keep ? { keep: true } : undefined,
  );
}

/**
 * Builds the `MainObjectTabsExtensions` slice for Ticket & Plan record tabs so
 * `MainObjectTabsProvider` (and Wave B multi-owner wiring) can plug in record
 * tabs with a single spread.
 */
export function createRecordTabExtension({
  projects,
  plans,
  onPromoteRecord,
}: RecordTabExtensionOptions): Pick<
  MainObjectTabsExtensions,
  "stageRenderers" | "recordContext"
> {
  return {
    recordContext: {
      projects,
      plans,
      onPromoteRecord,
    },
    stageRenderers: {
      record: ({ tab, active, store }): ReactNode => {
        if (tab.kind !== "record") return null;
        return (
          <Suspense fallback={null}>
            <RecordTabStage
              recordKind={tab.recordKind}
              id={tab.id}
              reference={tab.reference}
              title={tab.title}
              active={active}
              preview={tab.preview}
              projects={projects}
              plans={plans}
              onKeepPreview={() => store.keep(tab.key)}
              onOpenRecordTab={(target, options) =>
                openRecordInMainStore(store, target, options)
              }
              onPromoteRecord={onPromoteRecord}
              onUpdateTitle={(nextTitle) =>
                store.update(tab.key, (current: OwnerTab) =>
                  current.title === nextTitle
                    ? current
                    : { ...current, title: nextTitle },
                )
              }
              onCloseTab={() => store.close(tab.key)}
              version={tab.version}
              onVersion={(version) => store.update(tab.key, pinned(version))}
            />
          </Suspense>
        );
      },
    },
  };
}
