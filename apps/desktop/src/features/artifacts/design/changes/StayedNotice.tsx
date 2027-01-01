/** Says once for a version that a comment's part is not on it. */
import { useContext, useState } from "react";
import { PreviewDiscussionContext } from "../../preview-discussion";
import { CanvasNotice } from "../canvas/floats";
import { CommentsContext } from "../comments/context";
import { isDesignPlace } from "../comments/part";
import { placeDestination, type DesignPlace } from "../design-comments";
import { destinationsOf } from "../design-model";
import { WorkContext } from "../work/context";
import { phaseOf, shownJob } from "../work/phase";
import { placeOn, useMoves } from "./pin-moves";

const KIND =
  /^(Button|Field|Option|Picture|Box)$| (button|field|option|link|card)$/;

/** What is gone, in a sentence. */
function removed(place: DesignPlace, screenThere: boolean) {
  if (!screenThere) return `The screen ${place.title} was removed.`;
  const { words } = place;
  if (words.startsWith("Title “")) return `The t${words.slice(1)} was removed.`;
  const bare = words.match(KIND);
  if (!bare) return `${words} was removed.`;
  return `The ${bare[1] ? words.toLowerCase() : words} was removed.`;
}

const seenKey = (artifactId: string) => `ticketd.design-stayed.${artifactId}`;
const seen = (artifactId: string): string =>
  localStorage.getItem(seenKey(artifactId)) ?? "";

export function StayedNotice() {
  const discussion = useContext(PreviewDiscussionContext);
  const comments = useContext(CommentsContext);
  const work = useContext(WorkContext);
  const [closed, setClosed] = useState<string>();
  useMoves();
  if (!comments?.design || !work || comments.old) return null;
  const { artifactId, versionId } = work;
  if (closed === versionId || seen(artifactId).includes(versionId)) return null;
  // One notice at the top: a request that failed goes first.
  const job = shownJob(work.jobs, undefined);
  if (job && ["failed", "lost"].includes(phaseOf(job))) return null;
  const lost = (discussion?.marks?.older ?? []).filter(
    (pin) => placeOn(versionId, pin.id) === null,
  );
  const [first] = lost;
  if (!first || !isDesignPlace(first.locator)) return null;
  const count = lost.reduce((sum, pin) => sum + pin.ids.length, 0);
  const version = lost.every((pin) => pin.versionNumber === first.versionNumber)
    ? `v${first.versionNumber}`
    : "earlier versions";
  const there = destinationsOf(comments.design).has(
    placeDestination(first.locator),
  );
  const close = () => {
    localStorage.setItem(
      seenKey(artifactId),
      // The newest few are enough.
      [...seen(artifactId).split(" ").slice(-20), versionId].join(" "),
    );
    setClosed(versionId);
  };
  return (
    <CanvasNotice
      title={
        count === 1
          ? "One comment stayed behind"
          : `${count} comments stayed behind`
      }
      sentence={
        count === 1
          ? `${removed(first.locator, there)} Its comment stays on ${version}.`
          : `What they were about was removed. They stay on ${version}.`
      }
      actions={[
        {
          label: `View on v${first.versionNumber}`,
          run: () => {
            close();
            discussion?.showOriginal?.(first.id);
          },
        },
      ]}
      onClose={close}
    />
  );
}
