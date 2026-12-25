import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { Download, Monitor } from "lucide-react";

import { Button } from "@/components/ui/button";
import { PathText } from "@/components/ui/path-text";
import { StatusLabel } from "@/components/ui/status-label";
import {
  useChatClient,
  type ChatClient,
  type HarnessStatus,
} from "@/features/chats/client";
import {
  agentLine,
  isInstalled,
  plainMessage,
} from "@/features/settings/agents";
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

type Operation = "install" | "update";

type Action =
  | { status: "idle" }
  | ({ operation: Operation; namedFallback: boolean } & (
      | { status: "canceled" | "installed" }
      | {
          status: "working";
          stage: CodexInstallStage | "starting" | "canceling";
        }
      | { status: "failed"; message: string }
    ));

function installationStore() {
  let action: Action = { status: "idle" };
  const listeners = new Set<() => void>();
  function setAction(next: Action) {
    action = next;
    listeners.forEach((notify) => notify());
  }
  return {
    getSnapshot: () => action,
    subscribe(notify: () => void) {
      listeners.add(notify);
      return () => {
        listeners.delete(notify);
        if (listeners.size === 0 && action.status !== "working")
          action = { status: "idle" };
      };
    },
    install(
      operation: Operation,
      checkAgain: () => void | Promise<void>,
      namedFallback: boolean,
    ) {
      if (action.status === "working") return;
      const target = { operation, namedFallback };
      setAction({ status: "working", ...target, stage: "starting" });
      void installCodex(operation, (stage) => {
        if (action.status === "working" && action.stage !== "canceling")
          setAction({ status: "working", ...target, stage });
      }).then(
        (result) => {
          setAction({ ...result, ...target });
          if (result.status === "installed") void checkAgain();
        },
        () =>
          setAction({
            status: "failed",
            ...target,
            message:
              operation === "update"
                ? "Couldn’t start the update. Try again."
                : "Couldn’t start the install. Try again.",
          }),
      );
    },
    cancel() {
      if (action.status !== "working" || action.stage === "canceling") return;
      const previous = action;
      const canceling = { ...previous, stage: "canceling" } as const;
      setAction(canceling);
      void cancelCodexInstallation().catch(() => {
        if (action === canceling) setAction(previous);
      });
    },
  };
}

const installations = new WeakMap<
  ChatClient,
  ReturnType<typeof installationStore>
>();

export function CodexInstallation({
  agent,
  checkAgain,
}: {
  agent: HarnessStatus;
  checkAgain: () => void | Promise<void>;
}) {
  const [info, setInfo] = useState<CodexInstallationInfo | null | undefined>();
  const client = useChatClient();
  let store = installations.get(client);
  if (!store) {
    store = installationStore();
    installations.set(client, store);
  }
  const action = useSyncExternalStore(store.subscribe, store.getSnapshot);
  const installed = action.status === "installed";
  const [check, setCheck] = useState(0);
  const recheckSeq = useRef(0);
  const mounted = useRef(true);
  const { path, version } = agent;

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  useEffect(() => {
    let current = true;
    void codexInstallationInfo(version ?? null).then(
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
  }, [path, version, check, installed]);

  const supported = Boolean(info?.recommended_version);
  const compatible = Boolean(
    path && isInstalled(agent) && agent.status !== "unknown",
  );
  const detected = Boolean(agent.path || agent.version);
  const namedFallback = Boolean(info?.named_fallback);
  const canInstall =
    supported &&
    (agent.status === "not_installed" ||
      agent.status === "incompatible" ||
      (namedFallback && !info?.managed_executable));
  const offerInstall =
    canInstall && action.status !== "working" && action.status !== "installed";
  const managed = Boolean(path && path === info?.managed_executable);
  const source =
    info === null
      ? "Installation source unknown"
      : !info
        ? undefined
        : managed
          ? "Managed by ticketd"
          : "System installation";
  const line = agentLine(agent);

  function recheck() {
    const seq = ++recheckSeq.current;
    const settle = () => {
      if (mounted.current && seq === recheckSeq.current) {
        setCheck((current) => current + 1);
      }
    };
    void Promise.resolve(checkAgain()).then(settle, settle);
  }

  const installing =
    action.status === "working" && action.operation === "install";
  const cancelButton = action.status === "working" && (
    <Button
      type="button"
      variant="paper"
      size="sm"
      busy={action.stage !== "downloading" && action.stage !== "verifying"}
      onClick={store.cancel}
    >
      {installing ? "Cancel installation" : "Cancel update"}
    </Button>
  );

  return (
    <SettingsSection title="Installation" focusTarget>
      <SettingsList footerTone="recessed">
        <SettingsRow
          className="codex-installation-row"
          leading={
            <SettingsRowTile>
              {canInstall ? <Download /> : <Monitor />}
            </SettingsRowTile>
          }
          title={
            detected ? (
              <>
                Codex{" "}
                {version ? (
                  <span className="cli-code">{version}</span>
                ) : (
                  "· Version unknown"
                )}
              </>
            ) : agent.status === "not_installed" ? (
              "Codex isn’t installed"
            ) : (
              line.label
            )
          }
          description={
            namedFallback && (canInstall || info?.managed_executable)
              ? canInstall
                ? "System installation. Install a managed copy to use named accounts."
                : "System installation. Update the managed copy to use named accounts."
              : canInstall
                ? detected
                  ? "Install a separate copy for ticketd. Your system copy stays in place."
                  : "Install the recommended version for this computer."
                : detected
                  ? (source ?? plainMessage(agent))
                  : plainMessage(agent)
          }
          trailing={
            installing
              ? cancelButton
              : offerInstall && (
                  <Button
                    type="button"
                    size="sm"
                    aria-label={
                      namedFallback && action.status !== "failed"
                        ? "Install Codex for named accounts"
                        : undefined
                    }
                    onClick={() =>
                      store.install("install", checkAgain, namedFallback)
                    }
                  >
                    {action.status === "failed"
                      ? "Retry installation"
                      : "Install Codex"}
                  </Button>
                )
          }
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
          <dl className="cli-details codex-installation-path">
            <dt>Path</dt>
            <dd>
              <span className="cli-path">
                <PathText path={agent.path} layout="inline" />
              </span>
            </dd>
          </dl>
        )}
        {action.status === "working" ? (
          <SettingsListFooter actions={!installing && cancelButton}>
            <span role="status">
              {action.operation === "update"
                ? action.stage === "starting"
                  ? "Starting update…"
                  : action.stage === "canceling"
                    ? "Canceling update…"
                    : `${PROGRESS[action.stage]} Your current turn can finish.`
                : PROGRESS[action.stage]}
            </span>
          </SettingsListFooter>
        ) : action.status === "installed" && action.namedFallback ? (
          <SettingsListFooter>
            <span role="status">
              Managed Codex is ready for named accounts.
            </span>
          </SettingsListFooter>
        ) : action.status === "installed" && action.operation === "update" ? (
          <SettingsListFooter>
            <span role="status">
              Codex updated. The next launch will use the new version.
            </span>
          </SettingsListFooter>
        ) : action.status === "installed" && !compatible ? (
          <SettingsListFooter
            actions={
              <Button
                type="button"
                variant="paper"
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
              <Button type="button" variant="paper" size="sm" onClick={recheck}>
                Check again
              </Button>
            }
          >
            {action.status === "failed" ? (
              <span role="alert">{action.message}</span>
            ) : action.status === "canceled" ? (
              <span role="status">Installation canceled.</span>
            ) : (
              <>Recommended · Codex {info?.recommended_version}</>
            )}
          </SettingsListFooter>
        ) : detected || agent.status === "unknown" ? (
          <CodexUpdateFooter
            info={info}
            managed={managed}
            namedFallback={namedFallback}
            action={action}
            update={() => store.install("update", checkAgain, namedFallback)}
            checkAgain={recheck}
          />
        ) : info !== undefined ? (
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

function CodexUpdateFooter({
  info,
  managed,
  namedFallback,
  action,
  update,
  checkAgain,
}: {
  info: CodexInstallationInfo | null | undefined;
  managed: boolean;
  namedFallback: boolean;
  action: Action;
  update: () => void;
  checkAgain: () => void;
}) {
  const release = info?.update;
  const failed = action.status === "failed" && action.operation === "update";
  const canceled =
    action.status === "canceled" && action.operation === "update";
  const canUpdate =
    Boolean(info?.managed_executable) &&
    (managed || namedFallback) &&
    release?.status === "available";
  return (
    <SettingsListFooter
      actions={
        info !== undefined && (
          <Button
            type="button"
            variant="paper"
            size="sm"
            aria-label={
              canUpdate && namedFallback && !failed && !canceled
                ? "Update Codex for named accounts"
                : undefined
            }
            onClick={canUpdate ? update : checkAgain}
          >
            {canUpdate
              ? failed || canceled
                ? "Retry update"
                : "Update Codex"
              : "Check again"}
          </Button>
        )
      }
    >
      {failed ? (
        <span role="alert">
          {action.message} Your working installation is still available.
        </span>
      ) : canceled ? (
        <span role="status">
          Update canceled. Your working installation is still available.
        </span>
      ) : release?.status === "available" ? (
        <>
          Version {release.version} is available.
          {!canUpdate && " Use your usual installer to update Codex."}
        </>
      ) : release?.status === "current" ? (
        "No compatible updates available."
      ) : info === undefined ? (
        <span role="status">Checking for compatible updates…</span>
      ) : (
        "Update check unavailable."
      )}
    </SettingsListFooter>
  );
}
