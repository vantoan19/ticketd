import { artifactDesign } from "@/lib/api/artifact-design";
import {
  designPictures,
  type DesignDraftPictureRequest,
  type DesignPictureRequest,
} from "@/lib/api/design-picture";
import { read } from "@/lib/workspace-reads";

/** It is read again when the Workspace changes, so a removed picture goes. */
export const designPictureRead = read({
  key: "design-picture",
  call: (request: DesignPictureRequest | DesignDraftPictureRequest) =>
    designPictures.take(request),
  failure: "picture this Design",
});

/** The screens one version declares. */
export const designScreensRead = read({
  key: "design-screens",
  call: ({ id, version }: { id: string; version: string }) =>
    artifactDesign.status(id, version),
  failure: "read this Design",
});
