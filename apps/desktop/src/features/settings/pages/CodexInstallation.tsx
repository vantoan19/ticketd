import { useEffect, useState } from "react";
import { Monitor } from "lucide-react";

import { Button } from "@/components/ui/button";
import { PathText } from "@/components/ui/path-text";
import { StatusLabel } from "@/components/ui/status-label";
import type { HarnessStatus } from "@/features/chats/client";
import { agentLine, plainMessage } from "@/features/settings/agents";
import {
  SettingsList,
  SettingsListFooter,
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import {
  cancelCodexInstallation,
  codexInstallationInfo,
  installCodex,
  type CodexInstallationInfo,
  type CodexInstallStage,
} from "@/lib/api/codex-installation";

const PROGRESS = {
  starting: "Starting installation…",
  downloading: "Downloading Codex…",
  verifying: "Verifying the Codex package and executable…",
  activating: "Selecting the verified executable…",
  canceling: "Canceling installation…",
};

type Action =
  | { status: "idle" | "canceled" | "installed" }
  | { status: "working"; stage: CodexInstallStage | "starting" | "canceling" }
  | { status: "failed"; message: string };

export function CodexInstallation({
  agent,
  checkAgain,
}: {
  agent: HarnessStatus;
  checkAgain: () => void;
}) {
  const [info, setInfo] = useState<CodexInstallationInfo | null | undefined>();
  const [action, setAction] = useState<Action>({ status: "idle" });

  useEffect(() => {
    let current = true;
    void codexInstallationInfo().then(
      (result) => {
        if (current) setInfo(result);
      },
      () => {
        if (current) setInfo(null);
      },
    );
    return () => {
      current = false;
    };
  }, []);

  const supported = Boolean(info?.recommended_version);
  const compatible = Boolean(agent.path && agent.status !== "incompatible");
  const detected = Boolean(agent.path || agent.version);
  const canInstall = !compatible && supported;
  const source = !info
    ? "Installation source unknown"
    : agent.path === info.managed_executable
      ? "Managed by ticketd"
      : "System installation";
  const line = agentLine(agent);

  function install() {
    setAction({ status: "working", stage: "starting" });
    void installCodex((stage) => {
      setAction((current) =>
        current.status !== "working" || current.stage === "canceling"
          ? current
          : { status: "working", stage },
      );
    }).then(
      (result) => {
        setAction(result);
        if (result.status === "installed") {
          void codexInstallationInfo().then(setInfo, () => setInfo(null));
          checkAgain();
        }
      },
      () =>
        setAction({
          status: "failed",
          message: "Couldn’t start the install. Try again.",
        }),
    );
  }

  function cancel() {
    if (action.status !== "working") return;
    setAction({ status: "working", stage: "canceling" });
    void cancelCodexInstallation().catch(() => {
      setAction((current) =>
        current.status === "working" && current.stage === "canceling"
          ? action
          : current,
      );
    });
  }

  return (
    <SettingsSection title="Installation" focusTarget>
      <SettingsList>
        <SettingsRow
          leading={
            <SettingsRowTile>
              <Monitor />
            </SettingsRowTile>
          }
          title={
            detected ? (
              <>
                Codex{" "}
                <span className="cli-code">
                  {agent.version ?? "Version unknown"}
                </span>
              </>
            ) : (
              line.label
            )
          }
          description={detected ? source : plainMessage(agent)}
          detail={
            detected && (
              <StatusLabel
                tone={compatible ? "positive" : line.tone}
                size="caption"
              >
                {compatible ? "Compatible" : line.label}
              </StatusLabel>
            )
          }
        />
        {agent.path && (
          <dl className="cli-details">
            <dt>Path</dt>
            <dd>
              <span className="cli-path">
                <PathText path={agent.path} layout="inline" />
              </span>
            </dd>
          </dl>
        )}
        {action.status === "working" ? (
          <SettingsListFooter
            actions={
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={
                  action.stage !== "downloading" && action.stage !== "verifying"
                }
                onClick={cancel}
              >
                Cancel installation
              </Button>
            }
          >
            <span role="status">{PROGRESS[action.stage]}</span>
          </SettingsListFooter>
        ) : action.status === "installed" && !compatible ? (
          <SettingsListFooter
            actions={
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={checkAgain}
              >
                Check again
              </Button>
            }
          >
            <span role="status">Codex installed. Checking readiness…</span>
          </SettingsListFooter>
        ) : canInstall ? (
          <SettingsListFooter
            actions={
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={install}
              >
                {action.status === "failed"
                  ? "Retry installation"
                  : "Install Codex"}
              </Button>
            }
          >
            {action.status === "failed" ? (
              <span role="alert">{action.message}</span>
            ) : action.status === "canceled" ? (
              <span role="status">Installation canceled.</span>
            ) : (
              <>
                Install the recommended OpenAI release,{" "}
                {info?.recommended_version}.
              </>
            )}
          </SettingsListFooter>
        ) : !compatible && info !== undefined ? (
          <SettingsListFooter>
            {info
              ? "Managed installation is unavailable on this platform."
              : "Couldn’t check managed installation availability."}
          </SettingsListFooter>
        ) : null}
      </SettingsList>
    </SettingsSection>
  );
}
