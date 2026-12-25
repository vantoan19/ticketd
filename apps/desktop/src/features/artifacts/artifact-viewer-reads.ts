import {
  artifactViewerApi,
  type ArtifactMemberRef,
} from "@/lib/api/artifact-viewers";
import { read } from "@/lib/workspace-reads";

export const artifactSpreadsheetRead = read({
  key: "artifact-spreadsheet",
  call: (ref: ArtifactMemberRef) => artifactViewerApi.spreadsheet(ref),
  failure: "read this spreadsheet",
});

export const artifactPresentationRead = read({
  key: "artifact-presentation",
  call: (ref: ArtifactMemberRef) => artifactViewerApi.presentation(ref),
  failure: "read this presentation",
});
