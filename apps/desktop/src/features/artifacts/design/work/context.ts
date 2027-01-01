import { createContext } from "react";
import type { ChatClient, ChatState } from "@/features/chats/client";
import type { PendingRequest } from "@/features/chats/model";
import type { DesignWorkJob } from "@/lib/api/design-work";

export type WorkJob = DesignWorkJob & {
  /** Absent until the Chat has been read. */
  chat: ChatState | undefined;
  pending: PendingRequest[];
  /** Who answers: the saved Agent, or the harness. */
  name: string;
  /** The saved Agent, for its face. */
  agent: { id: string; avatar: string } | undefined;
};

export type Work = {
  artifactId: string;
  /** The version on the canvas. */
  versionId: string;
  jobs: WorkJob[];
  titles: ReadonlyMap<string, string>;
  /** Those of them that only the unfinished version has. */
  added: ReadonlySet<string>;
  client: ChatClient;
  reload: () => void;
};

export const WorkContext = createContext<Work | null>(null);
