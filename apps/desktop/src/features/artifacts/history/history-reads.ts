import { artifacts } from "@/lib/api/artifacts";
import { read } from "@/lib/workspace-reads";

export const artifactCleanupRead = read({
  key: "artifact-cleanup",
  call: (id: string) => artifacts.cleanup(id),
  failure: "check which versions can be released",
});
