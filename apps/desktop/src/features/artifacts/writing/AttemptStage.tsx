import { useEffect, useMemo, useState, type ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { PreviewLoading } from "@/features/attachments/PreviewState";
import { useChatClient } from "@/features/chats/client-core";
import { artifactDesign } from "@/lib/api/artifact-design";
import {
  artifactAttempts,
  type ArtifactAttempt,
  type ArtifactAttemptDetail,
} from "@/lib/api/artifact-attempts";
import { artifacts, type ArtifactView } from "@/lib/api/artifacts";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useRead, useWrote } from "@/lib/workspace-reads";
import type { CanvasSlots } from "../design/canvas/canvas-context";
import { DesignBoard } from "../design/canvas/DesignBoard";
import type { FrameState } from "../design/design-model";
import { NewDesignHold } from "../new-design/NewDesignHold";
import { WritingMark } from "../design/work/WorkMarks";
import { DiscardDialog, NewerDialog } from "./AttemptDialogs";
import { AttemptStrip } from "./AttemptStrip";
import { NewerDesign } from "./NewerDesign";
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

/** One attempt in the viewer's place: its strip, and a Design's places. */
export function AttemptStage({
  attempt,
  view,
  children,
  besideChat = false,
  ...actions
}: AttemptActions & {
  attempt: ArtifactAttempt;
  /** The Artifact at its current version; absent while there is none. */
  view: ArtifactView | null;
  /** The current version's viewer, for a type without a partial preview. */
  children?: ReactNode;
  /** Its Chat is beside it and already says what runs, with Stop. */
  besideChat?: boolean;
}) {
  const detail = useRead(artifactAttemptRead, attempt.id);
  const wrote = useWrote();
  const chats = useChatClient();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [discarding, setDiscarding] = useState(false);
  const [newer, setNewer] = useState<ArtifactView | null>(null);
  // The person put the notice about a newer version aside.
  const [later, setLater] = useState(false);
  useReadWhileWriting(attempt.state === "writing", detail.retry);
  const current = view ? view.current_number : null;
  const design = detail.value?.design;
  // A Design whose save met a newer version is combined with it screen by screen.
  const overtaken =
    attempt.reason === "save_failed" &&
    !!design &&
    !!view &&
    view.current_version_id !== attempt.starting_version_id;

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

  /**
   * One Stop: where a turn of a Chat on this computer writes this, it is that Chat's
   * own, and it keeps what was made. Only the unfinished version otherwise.
   */
  async function stop() {
    const writer = attempt.chat_id
      ? (await chats.listChats("active")).find(
          (chat) => chat.id === attempt.chat_id,
        )
      : undefined;
    if (writer?.activity === "working" || writer?.activity === "waiting")
      await chats.stop(writer.id);
    await artifactAttempts.stop(attempt.id);
  }

  async function saveAgain() {
    try {
      const status = await artifactAttempts.saveAgain(attempt.id);
      if (status === "conflict" && view)
        setNewer(await artifacts.open(view.id));
    } catch (reason) {
      // A save that failed again is recorded, and the strip says why.
      const { reason: kept } = await artifactAttempts.open(attempt.id);
      if (kept !== "save_failed") throw reason;
    }
  }

  // A save that failed has its own way on, which only this strip offers.
  const strip =
    besideChat && attempt.reason !== "save_failed" ? null : (
      <AttemptStrip
        attempt={attempt}
        current={current}
        hasChat={Boolean(detail.value?.chat)}
        busy={busy}
        onOpenCurrent={actions.onOpenCurrent}
        onStop={() => {
          actions.onKeep();
          void act(stop, "stop the writing");
        }}
        onSaveAgain={() =>
          overtaken
            ? setLater(false)
            : void act(saveAgain, `save v${attempt.number}`)
        }
        onOpenChat={() =>
          detail.value?.chat && actions.onOpenChat(detail.value.chat.chat_id)
        }
        onDiscard={() => setDiscarding(true)}
      />
    );
  // An attempt ended for another reason says so above the whole viewer.
  const calm =
    attempt.state === "unfinished" && attempt.reason !== "save_failed";

  return (
    <div className="attempt-stage">
      {(calm || (detail.value && !design)) &&
        (!view && !besideChat && attempt.artifact_type === "design" && calm ? (
          <NewDesignHold chatId={attempt.chat_id} fallback={strip} />
        ) : (
          strip
        ))}
      {failure && <FailureAlert size="compact" failure={failure} />}
      {detail.failure && !detail.value ? (
        <FailureState failure={detail.failure} onRetry={detail.retry} />
      ) : !detail.value ? (
        <PreviewLoading />
      ) : overtaken && !later ? (
        <NewerDesign
          key={attempt.id}
          detail={{ ...detail.value, design }}
          view={view}
          onLater={() => setLater(true)}
          onSaved={actions.onSaved}
        >
          <div className="artifact-stage">{children}</div>
        </NewerDesign>
      ) : design ? (
        <Places
          key={attempt.id}
          detail={detail.value}
          calm={calm}
          besideChat={besideChat}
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

const NO_SCREENS: ReadonlySet<string> = new Set();

/** The screens of the version this one started from, once it stopped. */
function useScreensBefore({
  artifact_id,
  starting_version_id,
  state,
}: ArtifactAttemptDetail) {
  const stopped = state !== "writing";
  const [read, setRead] = useState(NO_SCREENS);
  useEffect(() => {
    if (!stopped || !artifact_id || !starting_version_id) return;
    let wanted = true;
    artifactDesign.status(artifact_id, starting_version_id).then(
      (found) => {
        if (wanted && found.status === "ready")
          setRead(new Set(found.design.screens.map(({ id }) => id)));
      },
      // Without it every screen that was not written says so.
      () => {},
    );
    return () => {
      wanted = false;
    };
  }, [artifact_id, starting_version_id, stopped]);
  return read;
}

/** The Agent's mark beside the screen it writes now, as on any other Design. */
function useWritingMarks(
  { chat_id, agent, design }: ArtifactAttemptDetail,
  writing: string | undefined,
) {
  return useMemo<CanvasSlots | undefined>(() => {
    if (!chat_id || !writing) return;
    const states = design!.states.filter((each) => each.screen === writing);
    const marked = new Set([writing, ...states.map((each) => each.id)]);
    return {
      besideName: (id) =>
        marked.has(id) ? <WritingMark chatId={chat_id} agent={agent} /> : null,
    };
  }, [chat_id, agent, design, writing]);
}

/** Every declared screen in its place, over a preview of those that arrived. */
function Places({
  detail,
  calm,
  besideChat,
  strip,
}: {
  detail: ArtifactAttemptDetail;
  calm: boolean;
  besideChat: boolean;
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
  const had = useScreensBefore(detail);
  const screenOf = (id: string) =>
    design.states.find((state) => state.id === id)?.screen ?? id;
  const slots = useWritingMarks(
    detail,
    detail.state === "writing" ? detail.missing[0] : undefined,
  );
  const stateOf = (id: string): FrameState => {
    const screen = screenOf(id);
    if (preview.screens.has(screen)) return "ready";
    if (contents.has(screen)) return "loading";
    if (detail.state !== "writing") return had.has(screen) ? "kept" : "missing";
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
        slots={slots}
        design={design}
        session={preview.session}
        frameStateOf={stateOf}
        frameKeyOf={(id) => preview.keyOf(screenOf(id))}
        pictures={null}
        pictureOf={(id) => {
          const written = contents.get(screenOf(id));
          return {
            source:
              written === undefined
                ? null
                : { attemptId: detail.id, contents: written },
            runs: true,
          };
        }}
        screen={calm && !besideChat ? design.screens[0]?.id : undefined}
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
