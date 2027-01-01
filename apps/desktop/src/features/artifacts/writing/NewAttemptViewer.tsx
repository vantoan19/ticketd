import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader } from "@/components/ui/list-header";
import type { ArtifactAttemptDetail } from "@/lib/api/artifact-attempts";
import type { ReadState } from "@/lib/workspace-reads";
import { typeIcons } from "../artifact-words";
import { NewDesignHold } from "../new-design/NewDesignHold";
import { AttemptStage, type AttemptActions } from "./AttemptStage";

/** The viewer of an attempt that will create its Artifact when it is saved. */
export function NewAttemptViewer({
  detail,
  narrow,
  onBack,
  actions,
}: {
  detail: ReadState<ArtifactAttemptDetail>;
  narrow: boolean;
  onBack: () => void;
  actions: AttemptActions;
}) {
  const attempt = detail.value;
  if (!attempt)
    return detail.failure ? (
      <FailureState failure={detail.failure} onRetry={detail.retry} />
    ) : null;
  return (
    <section className="artifacts-viewer" aria-label={attempt.title}>
      <PaneHeader
        title={attempt.title}
        titleLevel={2}
        {...(narrow
          ? {
              leading: (
                <IconButton label="Back to library" onClick={onBack}>
                  <DesktopIcon name="ArrowLeft" />
                </IconButton>
              ),
            }
          : {
              icon: <DesktopIcon name={typeIcons[attempt.artifact_type]} />,
            })}
      />
      <NewDesignHold chatId={attempt.chat_id} />
      <AttemptStage attempt={attempt} view={null} {...actions} />
    </section>
  );
}
