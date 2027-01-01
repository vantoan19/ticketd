import { useEffect, useEffectEvent } from "react";
import { FailureState } from "@/components/ui/failure-alert";
import { designNewRead } from "@/lib/api/design-new";
import { skip, useRead } from "@/lib/workspace-reads";
import { CanvasHeaderContext } from "../design/canvas/header";
import { useCanvasHeader } from "../design/canvas/use-header";
import { AttemptStage } from "../writing/AttemptStage";
import { artifactAttemptRead } from "../writing/writing-reads";
import { NewDesignEmpty } from "./NewDesignEmpty";
import "../chat/chat-artifacts.css";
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

  const canvas = useCanvasHeader();

  if (!found && state.failure)
    return <FailureState failure={state.failure} onRetry={state.retry} />;
  const shown = attempt && attempt.id === found?.attempt_id ? attempt : null;
  return (
    <div className="new-design-stage artifact-tab">
      {shown ? (
        <>
          <div className="artifact-tab-bar">
            {canvas.all ? (
              <button
                type="button"
                className="artifact-tab-title design-title truncate"
                onClick={canvas.all}
              >
                {shown.title}
              </button>
            ) : (
              <span className="artifact-tab-title truncate">{shown.title}</span>
            )}
            {canvas.path}
            <span className="artifact-tab-space" />
            <span className="new-design-state">
              {shown.state === "writing" ? "In progress" : "Unfinished"}
            </span>
          </div>
          <CanvasHeaderContext.Provider value={canvas.header}>
            <AttemptStage
              attempt={shown}
              besideChat
              view={null}
              onOpenCurrent={() => {}}
              onKeep={() => {}}
              onSaved={(id) => onSaved(id, title ?? "New Design")}
              onDiscarded={onDiscarded}
              onOpenChat={() => {}}
            />
          </CanvasHeaderContext.Provider>
        </>
      ) : (
        <NewDesignEmpty asked={found?.asked} />
      )}
    </div>
  );
}
