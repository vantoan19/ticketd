import type { OwnerTabs } from "@/features/tabs/owner-tabs";
import type { ArtifactTabRequest } from "./artifact-open";

/** The preview tab an Artifact opens in. */
export function openArtifactTab(store: OwnerTabs, request: ArtifactTabRequest) {
  store.open({
    kind: "record",
    recordKind: "artifact",
    id: request.id,
    version: request.version ?? undefined,
    title: request.title,
  });
}
