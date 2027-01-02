import { DesktopIcon } from "@/components/ui/desktop-icon";
import { invoke } from "@tauri-apps/api/core";
import { z } from "zod";
import { useStatusLine } from "@/components/ui/use-status-line";
import { fileTabTitle } from "@/features/chats/chat-file-tabs";
import { localFilePreviewSchema } from "@/features/chats/client";
import { failureText } from "@/lib/api/describe-failure";
import { pickedFileTab, releaseFileTab } from "./owner-tabs";
import { Spinner } from "@/components/ui/spinner";
import {
  Suspense,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { Kbd } from "@/components/ui/kbd";
import { useBrowserClient, useBrowserSupported } from "@/lib/api/browser";
import {
  useTerminalClient,
  type TerminalInfo,
  type TerminalStatus,
} from "@/lib/api/terminal";
import { shortcutLabel } from "@/lib/shortcuts";
import type { BrowserTabMetadataChange } from "./browser";
import { LazyBrowserTabView as BrowserTabView } from "./browser/LazyBrowserTabView";
import { useOptionalMainObjectTabs } from "./main-object-tabs-context";
import type {
  BrowserOwnerTab,
  MainObjectOwner,
  OwnerTab,
  OwnerTabs,
  TerminalOwnerTab,
} from "./owner-tabs";
import { createTerminalTarget, formatBrowserTabTitle } from "./tab-targets";
import {
  TerminalTabIcon,
  TerminalTabMenuRows,
  notifyOwnerTerminalsChanged,
  terminalTabTooltip,
  type XtermHandleFactory,
} from "./terminal";
import { openBrowserTab } from "./open-browser-tab";
export { openBrowserTab } from "./open-browser-tab";
export { useRunningTerminalOwners } from "./use-running-terminal-owners";

import { LazyTerminalTabView as TerminalTabView } from "./terminal/LazyTerminalTabView";
import {
  restoreOwnerTerminals,
  type TerminalRestoreClient,
} from "./terminal-restore";
import { TabsPlusMenu } from "./TabsPlusMenu";
import type { TabsPanelItem } from "./TabsPanel";

/** Test seams for the Terminal and Browser runtime; the app passes none. */
export type OwnerTabsRuntimeOptions = {
  /** Override platform browser support check (defaults to `useBrowserSupported()`). */
  browserSupported?: boolean | undefined;
  /** Injectable folder chooser for `Terminal in…` tests. */
  chooseTerminalFolder?: (() => Promise<string | null>) | undefined;
  /** Injectable xterm factory for deterministic Terminal UI tests. */
  createTerminalHandle?: XtermHandleFactory | undefined;
};

type TerminalRuntime = { status: TerminalStatus; commandFailed: boolean };

const pickedPreviewSchema = z
  .object({
    path: z.string().min(1),
    view: localFilePreviewSchema,
    recording_url: z
      .string()
      .regex(/^http:\/\/127\.0\.0\.1:[0-9]{1,5}\/recording\/[a-f0-9]{32}$/)
      .nullable(),
    external_id: z
      .string()
      .regex(/^[a-f0-9]{32}$/)
      .optional(),
  })
  .nullable();

const RUNNING: TerminalStatus = { kind: "running" };

function emptyTabsState(): ReactNode {
  return (
    <div className="tabs-empty-copy">
      <p className="tabs-empty-title">No tabs yet</p>
      <p className="tabs-empty-hint">
        <Kbd>{shortcutLabel("tabs-open-terminal")}</Kbd>
        <span>opens a Terminal</span>
      </p>
    </div>
  );
}

/**
 * The Terminal shortcut: select the active (else the last) Terminal tab, or
 * open a new one. `⌘`-new always opens a new one.
 */
export function terminalShortcuts(
  store: OwnerTabs,
  options: { folder?: string | undefined; openPanel: () => void },
) {
  const openNew = () => {
    store.open(createTerminalTarget({ cwd: options.folder }), { keep: true });
    options.openPanel();
  };
  return {
    onOpenTerminal: () => {
      const current = store.snapshot();
      const activeTerminal = current.open.find(
        (tab) => tab.key === current.active && tab.kind === "terminal",
      );
      const lastTerminal = [...current.open]
        .reverse()
        .find((tab) => tab.kind === "terminal");
      const target = activeTerminal ?? lastTerminal;
      if (target) {
        store.select(target.key);
        options.openPanel();
        return;
      }
      openNew();
    },
    onNewTerminal: openNew,
  };
}

/**
 * The one Terminal and Browser runtime behind every owner's Tabs panel (Chat,
 * ticket, Plan). It respawns saved shells on open, keeps tab titles, status
 * and URLs in step with their live views, closes the backend session of any
 * tab that leaves the store (close button, `⌘W`, Close others, a replaced
 * preview), and maps each Terminal or Browser tab to its stage.
 */
export function useOwnerTabsRuntime({
  owner,
  store,
  defaultFolder,
  options,
  plusRows,
}: {
  owner: MainObjectOwner;
  store: OwnerTabs;
  /** Rows of the owner's own, over Terminal under `+`. */
  plusRows?: ReactNode;
  /** Folder a Chat's Terminals start in when none is picked. */
  defaultFolder?: string | undefined;
  options?: OwnerTabsRuntimeOptions | undefined;
}) {
  const provided = useOptionalMainObjectTabs()?.runtime;
  const browserSupportedOverride =
    options?.browserSupported ?? provided?.browserSupported;
  const chooseTerminalFolder =
    options?.chooseTerminalFolder ?? provided?.chooseTerminalFolder;
  const createTerminalHandle =
    options?.createTerminalHandle ?? provided?.createTerminalHandle;
  const terminalClient = useTerminalClient();
  const browserClient = useBrowserClient();
  const detectedBrowserSupport = useBrowserSupported(
    browserClient,
    browserSupportedOverride === undefined,
  );
  const browserSupported = browserSupportedOverride ?? detectedBrowserSupport;
  const ownerKind = owner.kind;
  const ownerId = owner.id;
  const apiOwner = useMemo(
    () => ({ kind: ownerKind, id: ownerId }),
    [ownerKind, ownerId],
  );
  const restoring = useSyncExternalStore(
    store.subscribe,
    () => store.snapshot().restoring,
  );

  const [terminalRuntime, setTerminalRuntime] = useState<
    Record<string, TerminalRuntime>
  >({});
  const [browserLoading, setBrowserLoading] = useState<Record<string, boolean>>(
    {},
  );

  const restoreClient = useMemo<TerminalRestoreClient>(
    () => ({
      list: (target) => terminalClient.list(target),
      spawn: (request) =>
        terminalClient.spawn(
          request.owner,
          {
            folderOverride: request.folderOverride,
            cols: request.cols,
            rows: request.rows,
          },
          request.onEvent ?? (() => {}),
        ),
      setHidden: (id, hidden) => terminalClient.setHidden(id, hidden),
    }),
    [terminalClient],
  );

  // Respawn Terminal tabs saved by an earlier session, once per owner.
  useEffect(() => {
    const saved = store.claimRestore();
    if (saved.length === 0) return;
    void restoreOwnerTerminals(apiOwner, { saved, client: restoreClient })
      .then((result) => {
        store.restoreTerminals(
          result.restored.map((entry) => ({
            tabId: entry.tabId,
            liveTerminalId: entry.terminal.id,
            folder: entry.folder,
            title: entry.title,
            shellName: entry.terminal.shell_name,
            hiddenFromAgents: entry.terminal.hidden_from_agents,
          })),
          result.dropped.map((entry) => entry.tabId),
        );
        setTerminalRuntime((previous) => {
          const next = { ...previous };
          for (const entry of result.restored) {
            const tab = store
              .snapshot()
              .open.find(
                (item) =>
                  item.kind === "terminal" && item.terminalId === entry.tabId,
              );
            if (!tab) continue;
            next[tab.key] = {
              status: entry.terminal.status,
              commandFailed:
                entry.terminal.status.kind === "exited" &&
                entry.terminal.status.code !== 0,
            };
          }
          return next;
        });
        notifyOwnerTerminalsChanged(apiOwner);
      })
      .catch(() => {})
      .finally(() => store.settleRestore());
  }, [apiOwner, restoreClient, store]);

  // A tab that leaves the store releases its backend session: a closed Terminal
  // ends its shell, and a closed or replaced preview Browser tab closes its webview.
  useEffect(() => {
    let previous = store.snapshot().open;
    return store.subscribe(() => {
      const next = store.snapshot().open;
      const remaining = new Set(next.map((tab) => tab.key));
      for (const tab of previous) {
        if (remaining.has(tab.key)) continue;
        if (tab.kind === "terminal" && tab.liveTerminalId) {
          void terminalClient
            .close(tab.liveTerminalId)
            .then(() => notifyOwnerTerminalsChanged(apiOwner))
            .catch(() => {});
        } else if (tab.kind === "browser") {
          void browserClient.closeTab(tab.browserId).catch(() => {});
        }
      }
      previous = next;
    });
  }, [apiOwner, browserClient, store, terminalClient]);

  const openTerminal = useCallback(
    (folderOverride?: string) => {
      store.open(
        createTerminalTarget({
          ...(folderOverride && { folderOverride }),
          cwd: folderOverride ?? defaultFolder,
        }),
        { keep: true },
      );
    },
    [defaultFolder, store],
  );

  const openBrowser = useCallback(
    (url?: string, openOptions?: { keep?: boolean }) =>
      openBrowserTab(store, url, openOptions),
    [store],
  );

  const handleTerminalInfoChange = useCallback(
    (tab: TerminalOwnerTab, info: TerminalInfo, commandFailed: boolean) => {
      const nextTitle = info.title || info.shell_name || tab.title;
      store.update(tab.key, (current) => {
        if (current.kind !== "terminal") return current;
        if (
          current.liveTerminalId === info.id &&
          current.title === nextTitle &&
          current.cwd === info.folder &&
          current.shellName === info.shell_name &&
          current.hiddenFromAgents === info.hidden_from_agents
        ) {
          return current;
        }
        return {
          ...current,
          liveTerminalId: info.id,
          title: nextTitle,
          cwd: info.folder,
          shellName: info.shell_name,
          hiddenFromAgents: info.hidden_from_agents,
        };
      });
      setTerminalRuntime((previous) => {
        const current = previous[tab.key];
        const sameStatus =
          current?.status.kind === info.status.kind &&
          (current.status.kind !== "exited" ||
            info.status.kind !== "exited" ||
            current.status.code === info.status.code);
        if (sameStatus && current?.commandFailed === commandFailed) {
          return previous;
        }
        return {
          ...previous,
          [tab.key]: { status: info.status, commandFailed },
        };
      });
    },
    [store],
  );

  const setHiddenOnTab = useCallback(
    (key: string, hiddenFromAgents: boolean) =>
      store.update(key, (current) =>
        current.kind === "terminal"
          ? { ...current, hiddenFromAgents }
          : current,
      ),
    [store],
  );

  const handleToggleTerminalHidden = useCallback(
    (tab: TerminalOwnerTab) => {
      const nextHidden = !tab.hiddenFromAgents;
      setHiddenOnTab(tab.key, nextHidden);
      if (!tab.liveTerminalId) return;
      void terminalClient
        .setHidden(tab.liveTerminalId, nextHidden)
        .then((updated) => {
          setHiddenOnTab(tab.key, updated.hidden_from_agents);
          notifyOwnerTerminalsChanged(apiOwner);
        })
        .catch(() => setHiddenOnTab(tab.key, Boolean(tab.hiddenFromAgents)));
    },
    [apiOwner, setHiddenOnTab, terminalClient],
  );

  /** The Document tabs whose text failed to save. */
  const [unsaved, setUnsaved] = useState<Record<string, boolean>>({});
  const setTabUnsaved = useCallback(
    (key: string, next: boolean) =>
      setUnsaved((previous) =>
        Boolean(previous[key]) === next
          ? previous
          : { ...previous, [key]: next },
      ),
    [],
  );

  /** The Browser tabs whose page waits for an answer. */
  const [browserAsks, setBrowserAsks] = useState<Record<string, boolean>>({});

  const handleBrowserTabChange = useCallback(
    (tab: BrowserOwnerTab, change: BrowserTabMetadataChange) => {
      if (change.loading !== undefined) {
        setBrowserLoading((previous) =>
          previous[tab.key] === change.loading
            ? previous
            : { ...previous, [tab.key]: change.loading! },
        );
      }
      if (change.url === undefined && change.title === undefined) return;
      store.update(tab.key, (current) => {
        if (current.kind !== "browser") return current;
        const nextUrl = change.url ?? current.url;
        const nextTitle =
          change.title?.trim() ||
          (change.url !== undefined
            ? formatBrowserTabTitle(change.url)
            : current.title);
        if (current.url === nextUrl && current.title === nextTitle) {
          return current;
        }
        return { ...current, url: nextUrl, title: nextTitle };
      });
    },
    [store],
  );

  /** Strip fields for a Terminal or Browser tab; `undefined` for every other kind. */
  const tabItem = useCallback(
    (tab: OwnerTab): Partial<TabsPanelItem> | undefined => {
      if (tab.kind === "terminal") {
        const runtime = terminalRuntime[tab.key];
        const status = runtime?.status ?? RUNNING;
        const running = status.kind === "running";
        const failed =
          (status.kind === "exited" && status.code !== 0) ||
          Boolean(runtime?.commandFailed);
        const hidden = Boolean(tab.hiddenFromAgents);
        return {
          preview: false,
          listState: failed ? "Failed" : running ? "Running" : undefined,
          icon: (
            <TerminalTabIcon
              running={running}
              failed={failed}
              hidden={hidden}
            />
          ),
          tooltip: terminalTabTooltip({
            title: tab.title,
            folder: tab.cwd ?? tab.folderOverride ?? defaultFolder,
            hiddenFromAgents: hidden,
            running,
            failed,
          }),
          tooltipAlways: true,
          leadingContextMenu: () => (
            <TerminalTabMenuRows
              hidden={hidden}
              onToggleHidden={() => handleToggleTerminalHidden(tab)}
            />
          ),
        };
      }
      if (tab.kind === "browser") {
        const tooltip = [
          tab.title,
          tab.url && tab.url !== tab.title ? tab.url : "",
          tab.preview ? "Preview" : "",
        ]
          .filter(Boolean)
          .join(" · ");
        return {
          ...(browserAsks[tab.key] && { mark: "asks" as const }),
          ...(browserLoading[tab.key] && { listState: "Loading" }),
          icon: browserLoading[tab.key] ? (
            <Spinner size={15} aria-hidden="true" />
          ) : (
            <DesktopIcon name="Globe" size={15} />
          ),
          ...(tooltip && { tooltip, tooltipAlways: true }),
        };
      }
      return undefined;
    },
    [
      browserAsks,
      browserLoading,
      defaultFolder,
      handleToggleTerminalHidden,
      terminalRuntime,
    ],
  );

  /** Stage for a Terminal or Browser tab; `undefined` for every other kind. */
  const renderStage = (tab: OwnerTab, active: boolean): ReactNode => {
    if (tab.kind === "terminal") {
      // Wait for relaunch restore only for tabs saved by a prior session.
      if (!tab.liveTerminalId && restoring.includes(tab.terminalId)) {
        return <div className="terminal-view" data-terminal-restoring="" />;
      }
      return (
        <Suspense
          fallback={
            <div className="terminal-view" data-terminal-restoring="" />
          }
        >
          <TerminalTabView
            owner={apiOwner}
            terminalId={tab.liveTerminalId}
            folderOverride={tab.folderOverride}
            initialFolder={tab.cwd ?? defaultFolder}
            initialShellName={tab.shellName}
            initialHidden={tab.hiddenFromAgents}
            hiddenFromAgents={tab.hiddenFromAgents}
            active={active}
            client={terminalClient}
            createHandle={createTerminalHandle}
            onInfoChange={(info, commandFailed) =>
              handleTerminalInfoChange(tab, info, commandFailed)
            }
            onAutoClose={(liveId) => {
              store.close(tab.key);
              // The store releases the shell by the live id it knew; make sure this one ends too.
              if (liveId !== tab.liveTerminalId) {
                void terminalClient
                  .close(liveId)
                  .then(() => notifyOwnerTerminalsChanged(apiOwner))
                  .catch(() => {});
              }
            }}
          />
        </Suspense>
      );
    }
    if (tab.kind === "browser") {
      return (
        <BrowserTabView
          tabId={tab.browserId}
          owner={apiOwner}
          initialUrl={tab.url}
          active={active}
          browserSupported={browserSupported}
          client={browserClient}
          onOpenNewTab={(url) => openBrowser(url, { keep: true })}
          onKeepPreview={() => store.keep(tab.key)}
          onTabChange={(change) => handleBrowserTabChange(tab, change)}
          onAsksChange={(asking) =>
            setBrowserAsks((previous) =>
              Boolean(previous[tab.key]) === asking
                ? previous
                : { ...previous, [tab.key]: asking },
            )
          }
        />
      );
    }
    return undefined;
  };

  const statusLine = useStatusLine();
  const activePicker = useRef<symbol | null>(null);
  useEffect(
    () => () => {
      activePicker.current = null;
    },
    [store],
  );

  const pickFile = async () => {
    if (activePicker.current) return;
    const request = Symbol();
    activePicker.current = request;
    try {
      const selection = pickedPreviewSchema.parse(
        await invoke("pick_file_preview"),
      );
      if (!selection) return;
      const { path, view, external_id: externalId } = selection;
      const release = () => {
        if (view.kind === "recording" && view.recording_id)
          void invoke("chat_close_recording", {
            recordingId: view.recording_id,
          }).catch(() => {});
        for (const id of [view.archive_id, externalId]) {
          if (id)
            void invoke("chat_close_file_preview", {
              chatId: "",
              refreshId: id,
            }).catch(() => {});
        }
      };
      if (activePicker.current !== request) {
        release();
        return;
      }
      store.open({
        kind: "file",
        path,
        title: fileTabTitle(path),
        [pickedFileTab]: selection,
        [releaseFileTab]: release,
      });
    } catch (reason) {
      if (activePicker.current === request)
        statusLine.show({
          tone: "error",
          message: failureText(reason, "open the file"),
        });
    } finally {
      if (activePicker.current === request) activePicker.current = null;
    }
  };

  const newTabControl = (
    <TabsPlusMenu
      leading={plusRows}
      onPickFile={() => void pickFile()}
      defaultFolder={defaultFolder}
      chooseFolder={chooseTerminalFolder}
      onNewTerminal={openTerminal}
      onNewBrowser={
        browserSupported
          ? () => openBrowser(undefined, { keep: true })
          : undefined
      }
      browserSupported={browserSupported}
    />
  );

  return {
    unsaved,
    setTabUnsaved,
    tabItem,
    renderStage,
    newTabControl,
    emptyState: emptyTabsState(),
    openTerminal,
    openBrowser,
  };
}
