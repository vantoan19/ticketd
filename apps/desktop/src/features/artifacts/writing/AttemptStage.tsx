import { useState, type ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { PreviewLoading } from "@/features/attachments/PreviewState";
import {
  artifactAttempts,
  type ArtifactAttempt,
  type ArtifactAttemptDetail,
} from "@/lib/api/artifact-attempts";
import { artifacts, type ArtifactView } from "@/lib/api/artifacts";
import { toFailure } from "@/lib/api/bridge-failure";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useRead, useWrote } from "@/lib/workspace-reads";
import { DesignBoard } from "../design/DesignViewer";
import type { FrameState } from "../design/design-model";
import { DiscardDialog, NewerDialog } from "./AttemptDialogs";
import { AttemptStrip } from "./AttemptStrip";
import { useAttemptPreview } from "./use-attempt-preview";
import { artifactAttemptRead, useReadWhileWriting } from "./writing-reads";
import "./writing.css";

/** What the page does for an attempt. */
export interface AttemptActions {
  /** Show the version in use. */
  onOpenCurrent: () => void;
  /** Stay on this attempt, which would otherwise give way to current. */
  onKeep: () => void;
  /** It became a version. */
  onSaved: (artifactId: string, versionId: string) => void;
  onDiscarded: () => void;
  onOpenChat: (chatId: string) => void;
}

/** Current moved on since the save failed; the core says so in these words. */
const isOvertaken = (reason: unknown) =>
  /(^|: )conflict\b/.test(toFailure(reason).message);

/** One attempt in the viewer's place: its strip, and a Design's places. */
export function AttemptStage({
  attempt,
  view,
  children,
  outline,
  ...actions
}: AttemptActions & {
  attempt: ArtifactAttempt;
  /** The Artifact at its current version; absent while there is none. */
  view: ArtifactView | null;
  /** The current version's viewer, for a type without a partial preview. */
  children?: ReactNode;
  outline: boolean;
}) {
  const detail = useRead(artifactAttemptRead, attempt.id);
  const wrote = useWrote();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [discarding, setDiscarding] = useState(false);
  const [newer, setNewer] = useState<ArtifactView | null>(null);
  useReadWhileWriting(attempt.state === "writing", detail.retry);
  const current = view ? view.current_number : null;

  async function act(change: () => Promise<unknown>, action: string) {
    setBusy(true);
    setFailure(null);
    try {
      await change();
    } catch (reason) {
      setFailure(describeFailure(reason, action));
    } finally {
      await wrote();
      setBusy(false);
    }
  }

  async function saveAgain() {
    try {
      await artifactAttempts.saveAgain(attempt.id);
    } catch (reason) {
      if (view && isOvertaken(reason))
        return setNewer(await artifacts.open(view.id));
      // A save that failed again is recorded, and the strip says why.
      const { reason: kept } = await artifactAttempts.open(attempt.id);
      if (kept !== "save_failed") throw reason;
    }
  }

  const strip = (
    <AttemptStrip
      attempt={attempt}
      current={current}
      hasChat={Boolean(detail.value?.chat)}
      busy={busy}
      onOpenCurrent={actions.onOpenCurrent}
      onStop={() => {
        actions.onKeep();
        void act(() => artifactAttempts.stop(attempt.id), "stop the writing");
      }}
      onSaveAgain={() => void act(saveAgain, `save v${attempt.number}`)}
      onOpenChat={() =>
        detail.value?.chat && actions.onOpenChat(detail.value.chat.chat_id)
      }
      onDiscard={() => setDiscarding(true)}
    />
  );
  // An attempt ended for another reason says so above the whole viewer.
  const calm =
    attempt.state === "unfinished" && attempt.reason !== "save_failed";
  const design = detail.value?.design;

  return (
    <div className="attempt-stage">
      {(calm || (detail.value && !design)) && strip}
      {failure && <FailureAlert size="compact" failure={failure} />}
      {detail.failure && !detail.value ? (
        <FailureState failure={detail.failure} onRetry={detail.retry} />
      ) : !detail.value ? (
        <PreviewLoading />
      ) : design ? (
        <Places
          key={attempt.id}
          detail={detail.value}
          outline={outline}
          calm={calm}
          strip={calm ? null : strip}
        />
      ) : view ? (
        <div className="artifact-stage">{children}</div>
      ) : (
        <div className="attempt-empty">
          <DesktopIcon name="CircleDashed" size={24} />
          <p>A preview shows once v{attempt.number} is saved.</p>
        </div>
      )}
      {discarding && (
        <DiscardDialog
          attempt={attempt}
          current={current}
          onClose={() => setDiscarding(false)}
          onDiscarded={() => {
            setDiscarding(false);
            actions.onDiscarded();
          }}
        />
      )}
      {newer && (
        <NewerDialog
          attempt={attempt}
          view={newer}
          onClose={() => setNewer(null)}
          onMoved={async () => setNewer(await artifacts.open(newer.id))}
          onSaved={(saved) => {
            setNewer(null);
            actions.onSaved(saved.artifact_id, saved.version_id);
          }}
        />
      )}
    </div>
  );
}

/** Every declared screen in its place, over a preview of those that arrived. */
function Places({
  detail,
  outline,
  calm,
  strip,
}: {
  detail: ArtifactAttemptDetail;
  outline: boolean;
  calm: boolean;
  strip: ReactNode;
}) {
  const design = detail.design!;
  const files = new Map(detail.files.map((file) => [file.name, file.locator]));
  /** The exact contents of each delivered screen. */
  const contents = new Map(
    detail.parts
      .filter((part) => part.delivered)
      .map((part) => [
        part.screen.id,
        part.files.map((name) => files.get(name)).join("\n"),
      ]),
  );
  const preview = useAttemptPreview(detail.id, contents);
  const screenOf = (id: string) =>
    design.states.find((state) => state.id === id)?.screen ?? id;
  const stateOf = (id: string): FrameState => {
    const screen = screenOf(id);
    if (preview.screens.has(screen)) return "ready";
    if (contents.has(screen)) return "loading";
    if (detail.state !== "writing") return "missing";
    return screen === detail.missing[0] ? "writing" : "planned";
  };
  return (
    <>
      {preview.failed && (
        <FailureAlert
          size="compact"
          failure={describeFailure(
            new Error("The preview could not be opened."),
            "preview the finished screens",
          )}
          onRetry={preview.retry}
        />
      )}
      <DesignBoard
        design={design}
        session={preview.session}
        frameStateOf={stateOf}
        frameKeyOf={(id) => preview.screens.get(screenOf(id)) ?? ""}
        outline={outline}
        places
        focused={calm}
        incomplete={calm || contents.size === 0}
        playHint={
          calm
            ? "This version wasn’t finished."
            : "No screen has arrived to play."
        }
        strip={strip}
      />
    </>
  );
}
