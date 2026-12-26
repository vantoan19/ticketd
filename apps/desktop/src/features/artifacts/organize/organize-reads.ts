import {
  artifactOrganize,
  type ArtifactOwnerInput,
} from "@/lib/api/artifact-organize";
import { read } from "@/lib/workspace-reads";

export const linkedArtifactsRead = read({
  key: "linked-artifacts",
  call: (owner: ArtifactOwnerInput) => artifactOrganize.linked(owner),
  failure: "load the linked Artifacts",
});

export const olderCountRead = read<null, { files: number; grouped: number }>({
  key: "artifact-older-count",
  call: () => artifactOrganize.olderCount(),
  failure: "count the older Files",
});

export const olderFilesRead = read<
  null,
  Awaited<ReturnType<typeof artifactOrganize.olderFiles>>
>({
  key: "artifact-older-files",
  call: () => artifactOrganize.olderFiles(),
  failure: "load the older Files",
});
