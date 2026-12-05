import { ChatError, type ChatClient } from "@/features/chats/client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";

type Snapshot = {
  text: string;
  sending: boolean;
  failure: FailureDescription | null;
};

/** Direct input stays with its sub-agent while the person reads another view. */
class SubAgentDraft {
  private state: Snapshot = { text: "", sending: false, failure: null };
  private listeners = new Set<() => void>();

  snapshot = () => this.state;

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  private update(change: Partial<Snapshot>) {
    this.state = { ...this.state, ...change };
    for (const listener of this.listeners) listener();
  }

  setText(text: string) {
    if (!this.state.sending) this.update({ text });
  }

  async send(dispatch: (text: string) => Promise<void>) {
    const text = this.state.text.trim();
    if (!text || this.state.sending) return;
    this.update({ sending: true, failure: null });
    try {
      await dispatch(text);
      this.update({ text: "", sending: false });
    } catch (reason) {
      const refused = reason instanceof ChatError && reason.code === "failed";
      const failure = describeFailure(reason, "send the message", {
        readable: refused,
      });
      this.update({ sending: false, failure });
    }
  }
}

const drafts = new WeakMap<ChatClient, Map<string, SubAgentDraft>>();

export function discardSubAgentDrafts(client: ChatClient) {
  drafts.delete(client);
}

export function subAgentDraftOf(
  client: ChatClient,
  chat: string,
  agent: string,
) {
  let workspace = drafts.get(client);
  if (!workspace) drafts.set(client, (workspace = new Map()));
  const key = JSON.stringify([chat, agent]);
  let draft = workspace.get(key);
  if (!draft) workspace.set(key, (draft = new SubAgentDraft()));
  return draft;
}
