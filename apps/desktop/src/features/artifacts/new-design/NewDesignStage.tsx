import { useEffect, useEffectEvent } from "react";
import { FailureState } from "@/components/ui/failure-alert";
import { designNewRead } from "@/lib/api/design-new";
import { skip, useRead } from "@/lib/workspace-reads";
import { AttemptStage } from "../writing/AttemptStage";
import { artifactAttemptRead } from "../writing/writing-reads";
import { NewDesignEmpty } from "./NewDesignEmpty";
import "./new-design.css";

/**
 * The tab "New Design": empty, then the unfinished version as screens arrive,
 * then the Design itself, which takes the tab over.
 */
export function NewDesignStage({
  chatId,
  onTitle,
  onSaved,
  onDiscarded,
}: {
  chatId: string;
  /** The name the Agent gave it. */
  onTitle: (title: string) => void;
  onSaved: (artifactId: string, title: string) => void;
  onDiscarded: () => void;
}) {
  const state = useRead(designNewRead, chatId);
  const found = state.value;
  const attempt = useRead(artifactAttemptRead, found?.attempt_id ?? skip).value;
  const title = found?.title;
  const artifactId = found?.artifact_id;
  const named = useEffectEvent((name: string) => onTitle(name));
  const saved = useEffectEvent((id: string) =>
    onSaved(id, title ?? "New Design"),
  );
  useEffect(() => {
    if (title) named(title);
  }, [title]);
  useEffect(() => {
    if (artifactId) saved(artifactId);
  }, [artifactId]);

  if (!found && state.failure)
    return <FailureState failure={state.failure} onRetry={state.retry} />;
  return (
    <div className="new-design-stage">
      {attempt && attempt.id === found?.attempt_id ? (
        <AttemptStage
          attempt={attempt}
          view={null}
          onOpenCurrent={() => {}}
          onKeep={() => {}}
          onSaved={(id) => onSaved(id, title ?? "New Design")}
          onDiscarded={onDiscarded}
          onOpenChat={() => {}}
        />
      ) : (
        <NewDesignEmpty />
      )}
    </div>
  );
}
