/** The questions Agents ask about the Design on screen. */
import { useEffect, useState } from "react";
import { useChatFeature } from "@/features/chats/use-chats";
import {
  designQuestions,
  type DesignQuestion,
} from "@/lib/api/design-questions";
import { useWorkspaceChange } from "@/lib/workspace-change";

const NONE: DesignQuestion[] = [];

export function useDesignQuestions(artifactId: string | null) {
  const { revision } = useChatFeature();
  const change = useWorkspaceChange();
  const [read, setRead] = useState<{ id: string; found: DesignQuestion[] }>();
  useEffect(() => {
    if (!artifactId) return;
    let stale = false;
    designQuestions.list(artifactId).then(
      (found) => !stale && setRead({ id: artifactId, found }),
      () => {},
    );
    return () => {
      stale = true;
    };
  }, [artifactId, change, revision]);
  return read?.id === artifactId && read ? read.found : NONE;
}

/**
 * The one the field speaks of: the open question of the Chat that is chosen,
 * else the newest that is open.
 */
export function spokenQuestion(
  questions: DesignQuestion[],
  chosen: string | null,
) {
  const open = questions
    .filter((each) => each.open)
    .sort((a, b) => b.asked_at.localeCompare(a.asked_at));
  return (
    open.find((each) => `chat:${each.chat_id}` === chosen) ?? open[0] ?? null
  );
}

/** The open question that words for `chosen` would answer. */
export function questionOfChosen(
  questions: DesignQuestion[],
  chosen: string | null,
) {
  const spoken = spokenQuestion(questions, chosen);
  return spoken && `chat:${spoken.chat_id}` === chosen ? spoken : null;
}
