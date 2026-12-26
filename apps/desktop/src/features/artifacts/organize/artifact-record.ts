import type { ArtifactDestination } from "./ArtifactLinks";

/** A destination a link asked for. A new key each time, so asking again opens again. */
export type ArtifactTarget = ArtifactDestination & { key: number };

/** How a step of the history names the open Artifact. */
export function artifactRecord({
  id,
  version,
}: {
  id: string;
  version: string | null;
}) {
  return version ? `${id}~${version}` : id;
}

export function parseArtifactRecord(record: string) {
  const [id = "", version = null] = record.split("~");
  return { id, version };
}
