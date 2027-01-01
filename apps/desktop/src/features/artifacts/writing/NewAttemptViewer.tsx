import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader } from "@/components/ui/list-header";
import type { ArtifactAttemptDetail } from "@/lib/api/artifact-attempts";
import type { ReadState } from "@/lib/workspace-reads";
import { typeIcons } from "../artifact-words";
import { CanvasHeaderContext } from "../design/canvas/header";
import { useCanvasHeader } from "../design/canvas/use-header";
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
  const canvas = useCanvasHeader();
  const attempt = detail.value;
  if (!attempt)
    return detail.failure ? (
      <FailureState failure={detail.failure} onRetry={detail.retry} />
    ) : null;
  const design = attempt.artifact_type === "design";
  return (
    <section className="artifacts-viewer" aria-label={attempt.title}>
      <PaneHeader
        title={attempt.title}
        titleLevel={2}
        {...(design &&
          canvas.all && {
            titleControl: (title: string) => (
              <button
                type="button"
                className="design-title truncate"
                onClick={canvas.all}
              >
                {title}
              </button>
            ),
          })}
        actions={design ? canvas.actions : undefined}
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
      >
        {design && canvas.path}
      </PaneHeader>
      <CanvasHeaderContext.Provider value={design ? canvas.header : null}>
        <AttemptStage attempt={attempt} view={null} {...actions} />
      </CanvasHeaderContext.Provider>
    </section>
  );
}
