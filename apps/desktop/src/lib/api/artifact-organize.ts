import type {
  ArtifactGroupingResult,
  ArtifactGroupingUndo,
  ArtifactLinked,
  ArtifactLinkTarget,
  ArtifactOlderChoice,
  ArtifactOlderCount,
  ArtifactOlderFiles,
  ArtifactOlderGroup,
  ArtifactOlderStep,
  ArtifactOwnerInput,
} from "./artifact-organize-lazy";

export type {
  ArtifactGroupingResult,
  ArtifactGroupingUndo,
  ArtifactLinked,
  ArtifactLinkTarget,
  ArtifactOlderChoice,
  ArtifactOlderCount,
  ArtifactOlderFiles,
  ArtifactOlderGroup,
  ArtifactOlderStep,
  ArtifactOwnerInput,
};

let loading: Promise<typeof import("./artifact-organize-lazy")> | null = null;
function loadLazy() {
  return (loading ??= import("./artifact-organize-lazy").catch(
    (err: unknown) => {
      loading = null;
      throw err;
    },
  ));
}

export const artifactOrganize = {
  async link(id: string, owner: ArtifactOwnerInput, versionId: string | null) {
    return (await loadLazy()).artifactOrganizeLazy.link(id, owner, versionId);
  },
  async unlink(id: string, owner: ArtifactOwnerInput, versionId: string) {
    return (await loadLazy()).artifactOrganizeLazy.unlink(id, owner, versionId);
  },
  async linked(owner: ArtifactOwnerInput): Promise<ArtifactLinked[]> {
    return (await loadLazy()).artifactOrganizeLazy.linked(owner);
  },
  async resolve(uri: string): Promise<ArtifactLinkTarget> {
    return (await loadLazy()).artifactOrganizeLazy.resolve(uri);
  },
  async olderCount(): Promise<ArtifactOlderCount> {
    return (await loadLazy()).artifactOrganizeLazy.olderCount();
  },
  async olderFiles(): Promise<ArtifactOlderFiles> {
    return (await loadLazy()).artifactOrganizeLazy.olderFiles();
  },
  async group(
    requestId: string,
    choices: ArtifactOlderChoice[],
  ): Promise<ArtifactGroupingResult> {
    return (await loadLazy()).artifactOrganizeLazy.group(requestId, choices);
  },
  async undo(id: string): Promise<ArtifactGroupingUndo> {
    return (await loadLazy()).artifactOrganizeLazy.undo(id);
  },
};
