import { useEffect, useEffectEvent, useState } from "react";
import {
  artifactRecord,
  parseArtifactRecord,
  type ArtifactTarget,
} from "./artifact-record";

type Open = { id: string; version: string | null };

/**
 * Keeps the open Artifact and the step of the history together: Back, Forward and
 * links open what the step names, and a choice made here is written to the step.
 * Returns the place inside the open version that a link asked for.
 */
export function useArtifactArrival({
  record,
  target,
  open,
  onOpen,
  onRecord,
}: {
  record: string | null;
  target: ArtifactTarget | null;
  open: Open | null;
  onOpen: (open: Open, choose: boolean, expand: boolean) => void;
  onRecord: ((record: string | null) => void) | undefined;
}) {
  const [seen, setSeen] = useState<string | null>(null);
  const arrival = `${record ?? ""}/${target?.key ?? 0}`;
  // An attempt with no Artifact yet has no step of its own.
  const openRecord = open?.id ? artifactRecord(open) : null;
  if (seen !== arrival) {
    setSeen(arrival);
    const choose = target?.choose === true && record === artifactRecord(target);
    const expand =
      target?.expanded === true && record === artifactRecord(target);
    if (record && (choose || expand || record !== openRecord))
      onOpen(parseArtifactRecord(record), choose, expand);
  }
  // After an arrival is applied the two agree, so this writes only choices made here.
  const report = useEffectEvent((next: string | null) => onRecord?.(next));
  useEffect(() => report(openRecord), [openRecord]);

  return target && openRecord === artifactRecord(target)
    ? target.entry
    : undefined;
}
