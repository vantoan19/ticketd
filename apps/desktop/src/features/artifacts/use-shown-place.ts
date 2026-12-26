import { useState } from "react";
import type { ArtifactView } from "@/lib/api/artifacts";
import type { ViewerPlace } from "./viewer-place";

/** A place in one version of the Artifact, to go and look at. */
export type ArtifactSpotTarget = {
  versionId: string;
  member: string;
  /** Where in the File, for the viewers that can open there. */
  place?: ViewerPlace | undefined;
};

/** The File on screen, and the place in it that a comment led to. */
export function useShownPlace(view: ArtifactView | undefined) {
  const [member, setMember] = useState<string | null>(null);
  // `turn` opens a place again after the person moved on.
  const [led, setLed] = useState<{
    versionId: string;
    entry: ViewerPlace & { turn: number };
  }>();
  return {
    /** By name; null for the primary File. */
    member,
    /** Only on the version it is in, so a newer one does not open there. */
    entry: led && led.versionId === view?.version_id ? led.entry : undefined,
    openMember: (name: string | null) => {
      // Coming back from another File returns to where the person was.
      if (name !== null) setLed(undefined);
      setMember(name);
    },
    goTo: ({ versionId, member, place }: ArtifactSpotTarget) => {
      // Another version may have another primary File, so there the name is kept.
      const primary =
        versionId === view?.version_id &&
        view.files.find((file) => file.primary)?.name;
      setMember(member === primary ? null : member);
      setLed(
        (last) =>
          place && {
            versionId,
            entry: { ...place, turn: (last?.entry.turn ?? 0) + 1 },
          },
      );
    },
    leavePlace: () => setLed(undefined),
    reset: () => {
      setMember(null);
      setLed(undefined);
    },
  };
}
