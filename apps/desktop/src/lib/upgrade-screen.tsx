import { LoaderCircle } from "lucide-react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureDetails } from "@/components/ui/failure-alert";
import { IconTile } from "@/components/ui/icon-tile";
import { Progress } from "@/components/ui/progress";
import { Step, Steps } from "@/components/ui/steps";
import { describeFailure } from "@/lib/api/describe-failure";
import { WorkspacePath } from "@/lib/recovery-screen";
import type { FailedUpgrade, RunningUpgrade } from "@/lib/upgrade-state";
import { useWorkspaceLocation } from "@/lib/workspace-location";

function Progressing({
  upgrade,
  leaving,
}: {
  upgrade: RunningUpgrade;
  leaving: boolean;
}) {
  const waiting = upgrade.state === "waiting";
  const preparing =
    upgrade.state === "needs_upgrade" || upgrade.state === "preparing_backup";
  const backingUp = upgrade.state === "backing_up";
  const stepOneCurrent = preparing || backingUp;
  return (
    <main className="recovery-screen" data-leaving={leaving ? "" : undefined}>
      <div role="status" className="recovery-screen-body">
        <p className="recovery-wordmark">ticketd</p>
        <IconTile>
          <DesktopIcon name="CircleArrowUp" size={20} />
        </IconTile>
        <h1 className="recovery-title">Upgrading your workspace</h1>
        <p className="recovery-sentence">
          {waiting
            ? "Another part of ticketd, such as its command line, is upgrading it right now. This window opens when it's done."
            : "This version of ticketd needs to upgrade your workspace once. It's backed up first, so your work is safe."}
        </p>
        {waiting ? (
          <p className="recovery-sentence upgrade-waiting">
            <LoaderCircle size={16} className="chat-spin" aria-hidden="true" />
            Waiting for it to finish
          </p>
        ) : (
          <div className="upgrade-steps">
            <Steps variant="settings" label="Upgrade steps">
              <Step
                title="Back up your workspace"
                description="Kept next to it, in case anything goes wrong"
                state={stepOneCurrent ? "current" : "done"}
                action={
                  preparing ? (
                    <span className="upgrade-step-trail">
                      <LoaderCircle
                        size={16}
                        className="chat-spin shrink-0 text-muted-foreground"
                        aria-hidden="true"
                      />
                      <span className="whitespace-nowrap text-muted-foreground">
                        Preparing backup…
                      </span>
                    </span>
                  ) : (
                    backingUp && (
                      <span className="upgrade-step-trail">
                        <Progress
                          aria-label="Backup progress"
                          value={upgrade.percent}
                        />
                        <span
                          aria-hidden="true"
                          className="upgrade-step-percent text-muted-foreground"
                        >
                          {upgrade.percent}%
                        </span>
                      </span>
                    )
                  )
                }
              />
              <Step
                title="Upgrade your workspace"
                description="ticketd opens when this is done"
                {...(upgrade.state === "upgrading"
                  ? { state: "current" as const }
                  : upgrade.state === "done"
                    ? { state: "done" as const }
                    : {})}
                action={
                  upgrade.state === "upgrading" && (
                    <span className="upgrade-step-trail">
                      <LoaderCircle
                        size={16}
                        className="chat-spin"
                        aria-hidden="true"
                      />
                    </span>
                  )
                }
              />
            </Steps>
          </div>
        )}
      </div>
    </main>
  );
}

/** The upgrade failed after its backup, or the backup itself failed. */
function UpgradeFailure({
  upgrade,
  onRetry,
}: {
  upgrade: FailedUpgrade;
  onRetry: () => void;
}) {
  const workspace = useWorkspaceLocation();
  const upgradeFailed = upgrade.backup_path !== null;
  const path = upgrade.backup_path ?? workspace;
  const diskFull = upgrade.failure.kind === "disk_full";
  const sentence = upgradeFailed
    ? diskFull
      ? "The disk filled up after ticketd saved the backup below. Your workspace is unchanged and still opens in the previous version. Free up space, then retry."
      : "Nothing in it was changed, so the previous version of ticketd can still open it. The backup made before the upgrade is here:"
    : diskFull
      ? "The disk is full. Your workspace is unchanged. Free up space and retry to save a backup before upgrading."
      : upgrade.failure.kind === "workspace_locked"
        ? "Another ticketd upload or process is holding the lock, so ticketd can't make the backup it needs before upgrading. Nothing was changed. Wait for it to finish, then retry."
        : describeFailure(upgrade.failure, "back up your workspace").sentence;
  return (
    <main className="recovery-screen">
      <div role="alert" className="recovery-screen-body">
        <p className="recovery-wordmark">ticketd</p>
        <IconTile>
          <DesktopIcon name="TriangleAlert" size={20} />
        </IconTile>
        <h1 className="recovery-title">
          {upgradeFailed
            ? "Couldn't upgrade your workspace"
            : "Couldn't back up your workspace"}
        </h1>
        <p className="recovery-sentence">{sentence}</p>
        {path && <WorkspacePath path={path} />}
        <div className="recovery-actions">
          <Button type="button" size="sm" onClick={onRetry}>
            Retry
          </Button>
        </div>
        <div className="recovery-details">
          <FailureDetails details={upgrade.failure.message} />
        </div>
      </div>
    </main>
  );
}

/**
 * Startup: the full-window screen for a workspace upgrade (design: T-AX198).
 * It is the recovery screen's layout; the shared window bar stays above it.
 */
export function UpgradeScreen({
  upgrade,
  leaving = false,
  onRetry,
}: {
  upgrade: FailedUpgrade | RunningUpgrade;
  leaving?: boolean;
  onRetry: () => void;
}) {
  return upgrade.state === "failed" ? (
    <UpgradeFailure upgrade={upgrade} onRetry={onRetry} />
  ) : (
    <Progressing upgrade={upgrade} leaving={leaving} />
  );
}
