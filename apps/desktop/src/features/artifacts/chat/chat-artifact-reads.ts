import { artifactOrganize } from "@/lib/api/artifact-organize";
import { artifacts } from "@/lib/api/artifacts";
import { read } from "@/lib/workspace-reads";

/** Every version this Chat saved, oldest first. */
export const chatArtifactsRead = read({
  key: "chat-artifacts",
  call: (chatId: string) => artifacts.chatArtifacts(chatId),
  failure: "load what this Chat saved",
});

/** One version as a card shows it; null when this computer does not have it. */
export const artifactCardRead = read({
  key: "artifact-card",
  call: ({ id, version }: { id: string; version: string }) =>
    artifacts.card(id, version),
  failure: "load this Artifact",
});

export const artifactLinkRead = read({
  key: "artifact-link",
  call: (uri: string) => artifactOrganize.resolve(uri),
  failure: "open this link",
});
