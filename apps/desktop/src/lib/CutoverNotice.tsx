import { use } from "react";
import { Button } from "@/components/ui/button";
import { FailureDetails } from "@/components/ui/failure-alert";
import { PopoverBody, PopoverFooter } from "@/components/ui/popover";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip } from "@/components/ui/tooltip";
import type { FailureDescription } from "@/lib/api/describe-failure";
import { WorkspaceNoticeContext } from "./workspace-notice-context";

export function CutoverNotice({
  failed,
  noticeMessage,
  onComplete,
}: {
  failed: FailureDescription | false;
  noticeMessage: string;
  onComplete: () => void;
}) {
  const inPopover = use(WorkspaceNoticeContext);
  if (inPopover) {
    return (
      <div
        role="status"
        data-slot="workspace-band"
        data-notice="cutover"
        className="workspace-band"
      >
        <PopoverBody>
          <p className="workspace-band-message">
            <StatusDot tone={failed ? "attention" : "neutral"} size={10} />
            <span>{noticeMessage}</span>
          </p>
        </PopoverBody>
        <PopoverFooter
          leading={
            failed && (
              <FailureDetails details={failed.details} variant="popover" />
            )
          }
          trailing={
            <Button type="button" size="compact" onClick={onComplete}>
              All desktop profiles reviewed
            </Button>
          }
        />
      </div>
    );
  }
  return (
    <div role="status" data-slot="workspace-band" className="workspace-band">
      <p className="workspace-band-message">
        <StatusDot tone={failed ? "attention" : "neutral"} size={10} />
        <Tooltip content={noticeMessage} overflowOnly>
          <span>{noticeMessage}</span>
        </Tooltip>
      </p>
      {failed && <FailureDetails details={failed.details} variant="popover" />}
      <Button type="button" variant="ghost" size="sm" onClick={onComplete}>
        All desktop profiles reviewed
      </Button>
    </div>
  );
}
