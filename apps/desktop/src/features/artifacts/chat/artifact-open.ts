import { createContext, useContext } from "react";
import type { ArtifactDestination } from "../organize/ArtifactLinks";

export type ArtifactTabRequest = {
  id: string;
  /** The version the tab opens on; null follows current. */
  version: string | null;
  title: string;
};

/** Opens an Artifact in a tab beside the Chat, ticket or Plan in view. */
export const ArtifactTabOpener = createContext<
  ((request: ArtifactTabRequest) => void) | null
>(null);

/** Opens the Artifacts page at a version. */
export const ArtifactPageNavigation = createContext<
  ((destination: ArtifactDestination) => void) | null
>(null);

/** A tab where there are tabs, the Artifacts page elsewhere. */
export function useOpenArtifact() {
  const tab = useContext(ArtifactTabOpener);
  const page = useContext(ArtifactPageNavigation);
  return (request: ArtifactTabRequest) => {
    if (tab) tab(request);
    else page?.({ id: request.id, version: request.version });
  };
}

/** The Chat in view, for actions on its files. */
export const ArtifactChat = createContext<string | null>(null);
