import { useEffect, useRef, useState } from "react";
import { FailureState } from "@/components/ui/failure-alert";
import { useStatusLine } from "@/components/ui/use-status-line";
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
import { useHtmlPreviewBridge } from "./html-preview-bridge";

// Wait for the local response and bridge, without waiting on authored assets.
const HTML_RESPONSE_TIMEOUT = 45_000;

type Loaded =
  | { key: string; session: HtmlPreviewSession; acknowledge: () => void }
  | { key: string; failure: FailureDescription };

/** A live HTML report, served from its own loopback origin. */
export function HtmlStage({
  workspace,
  file,
  attempt,
  onRetry,
  onEscape,
}: {
  workspace: string;
  file: Attachment;
  attempt: number;
  onRetry: () => void;
  onEscape?: (() => void) | undefined;
}) {
  const key = `${workspace}/${file.id}/${attempt}`;
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  useEffect(() => {
    let active = true;
    let session: HtmlPreviewSession | undefined;
    let responseTimeout: number | undefined;
    const acknowledge = () => window.clearTimeout(responseTimeout);
    const close = (token: string) => {
      // The desktop also expires abandoned sessions.
      void attachments.closeHtmlPreview(token).catch(() => {});
    };
    attachments.openHtmlPreview(workspace, file.id).then(
      (opened) => {
        if (active) {
          session = opened;
          responseTimeout = window.setTimeout(() => {
            close(opened.token);
            session = undefined;
            setLoaded({
              key,
              failure: describeFailure(
                new Error("The local HTML preview did not respond."),
                "read the report",
              ),
            });
          }, HTML_RESPONSE_TIMEOUT);
          setLoaded({ key, session, acknowledge });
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
      acknowledge();
      if (session) close(session.token);
    };
  }, [key, workspace, file.id]);

  const current = loaded?.key === key ? loaded : null;
  if (!current) return <PreviewLoading />;
  if ("failure" in current)
    return <FailureState failure={current.failure} onRetry={onRetry} />;
  return (
    <HtmlReport
      key={current.session.token}
      session={current.session}
      name={file.display_name}
      onEscape={onEscape}
      onLocation={current.acknowledge}
    />
  );
}

function HtmlReport({
  session,
  name,
  onEscape,
  onLocation,
}: {
  session: HtmlPreviewSession;
  name: string;
  onEscape?: (() => void) | undefined;
  onLocation: () => void;
}) {
  const frame = useRef<HTMLIFrameElement>(null);
  const { show } = useStatusLine();
  useHtmlPreviewBridge(session, frame, {
    onEscape,
    onLocation,
    onOpenExternal: (url) => {
      void attachments.openHtmlPreviewLink(session.token, url).catch(() => {
        show({ tone: "error", message: "Couldn't open the preview link." });
      });
    },
  });

  return (
    <div className="attachment-report">
      <iframe
        ref={frame}
        className="attachment-report-frame"
        aria-label={`Report: ${name}`}
        sandbox="allow-scripts allow-same-origin allow-forms allow-modals"
        referrerPolicy="no-referrer"
        src={session.url}
      />
    </div>
  );
}
