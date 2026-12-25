import type { ArtifactView } from "@/lib/api/artifacts";

export const primaryFile = (view: ArtifactView) =>
  view.files.find((file) => file.primary) ?? view.files[0];
