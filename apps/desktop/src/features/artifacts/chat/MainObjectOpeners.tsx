import type { ReactNode } from "react";
import {
  MainObjectAttachmentOpenerContext,
  type MainObjectAttachmentOpener,
} from "@/features/tabs/main-object-tabs-context";
import type { OwnerTabs } from "@/features/tabs/owner-tabs";
import { useSteady } from "@/lib/steady";
import type { ArtifactTabRequest } from "./artifact-open";
import { ArtifactTabLinks } from "./ArtifactTabLinks";
import { openArtifactTab } from "./open-artifact-tab";

/** What a ticket's or a Plan's main view opens in the tabs beside it. */
export function MainObjectOpeners({
  value,
  tabs,
  onOpenPanel,
  children,
}: {
  value: MainObjectAttachmentOpener | null;
  /** The owner's tabs; absent where it shows none. */
  tabs: OwnerTabs | null;
  onOpenPanel: () => void;
  children: ReactNode;
}) {
  const openArtifact = useSteady((request: ArtifactTabRequest) => {
    if (!tabs) return;
    openArtifactTab(tabs, request);
    onOpenPanel();
  });
  return (
    <ArtifactTabLinks onOpen={tabs ? openArtifact : null}>
      <MainObjectAttachmentOpenerContext value={value}>
        {children}
      </MainObjectAttachmentOpenerContext>
    </ArtifactTabLinks>
  );
}
