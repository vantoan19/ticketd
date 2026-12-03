import { useEffect, useState } from "react";
import { FailureState } from "@/components/ui/failure-alert";
import {
  attachments,
  type Attachment,
  type HtmlPreviewSession,
} from "@/lib/api/attachments";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { PreviewLoading } from "./PreviewState";

type Loaded =
  | { key: string; session: HtmlPreviewSession }
  | { key: string; failure: FailureDescription };

/** A live HTML report, served from its own loopback origin. */
export function HtmlStage({
  workspace,
  file,
  attempt,
  onRetry,
}: {
  workspace: string;
  file: Attachment;
  attempt: number;
  onRetry: () => void;
}) {
  const key = `${workspace}/${file.id}/${attempt}`;
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  useEffect(() => {
    let active = true;
    let session: HtmlPreviewSession | undefined;
    const close = (token: string) => {
      // The desktop also expires abandoned sessions.
      void attachments.closeHtmlPreview(token).catch(() => {});
    };
    attachments.openHtmlPreview(workspace, file.id).then(
      (opened) => {
        if (active) {
          session = opened;
          setLoaded({ key, session });
        } else {
          close(opened.token);
        }
      },
      (reason: unknown) => {
        if (active)
          setLoaded({
            key,
            failure: describeFailure(reason, "read the report"),
          });
      },
    );
    return () => {
      active = false;
      if (session) close(session.token);
    };
  }, [key, workspace, file.id]);

  const current = loaded?.key === key ? loaded : null;
  if (!current) return <PreviewLoading />;
  if ("failure" in current)
    return <FailureState failure={current.failure} onRetry={onRetry} />;
  return (
    <div className="attachment-report">
      <iframe
        className="attachment-report-frame"
        aria-label={`Report: ${file.display_name}`}
        sandbox="allow-scripts allow-same-origin allow-forms allow-modals"
        referrerPolicy="no-referrer"
        src={current.session.url}
      />
    </div>
  );
}
