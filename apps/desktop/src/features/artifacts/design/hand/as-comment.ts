/** Keeps a change that has nowhere to go as a comment that waits. */
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import type { DesignChoice } from "@/lib/api/design-hand";
import { designWaiting } from "@/lib/api/design-waiting";
import { designPlace } from "../design-comments";
import { destinationsOf } from "../design-model";

export async function keepAsComment(
  {
    artifactId,
    versionId,
    member,
    design,
  }: {
    artifactId: string;
    versionId: string;
    member: string;
    design: ArtifactDesign;
  },
  choice: DesignChoice,
) {
  const destinations = destinationsOf(design);
  // On its screen, or on the first one where that is gone.
  const destination =
    destinations.get(choice.screens[0] ?? "") ??
    destinations.values().next().value!;
  const { width, height } = destination.screen;
  await designWaiting.keep({
    artifact_id: artifactId,
    version_id: versionId,
    discussion_id: null,
    spot: {
      member,
      locator: designPlace(design, destination, null, {
        element: null,
        x: 0,
        y: 0,
        width,
        height,
      }),
    },
    words:
      choice.yours === "Moved"
        ? `Move ${choice.title} as I had it.`
        : choice.subject === "value"
          ? `Set ${choice.title} to ${choice.yours}.`
          : `On ${choice.title}, write “${choice.yours}”.`,
    note: false,
    revision: 0,
  });
}
