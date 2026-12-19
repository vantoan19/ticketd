import { Globe, LoaderCircle } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Kbd } from "@/components/ui/kbd";
import { useBrowserClient, useBrowserSupported } from "@/lib/api/browser";
import {
  useTerminalClient,
  type MainObjectOwner as ApiMainObjectOwner,
  type TerminalInfo,
  type TerminalStatus,
} from "@/lib/api/terminal";
import { shortcutLabel } from "@/lib/shortcuts";
import { TabsPlusMenu } from "./TabsPlusMenu";
import { BrowserTabView, type BrowserTabMetadataChange } from "./browser";
import {
  createMainObjectBrowserTarget,
  createMainObjectTerminalTarget,
  formatBrowserTabTitle,
  mainObjectTabKey,
  type MainObjectBrowserTab,
  type MainObjectOwner,
  type MainObjectTab,
  type MainObjectTabStore,
  type MainObjectTerminalTab,
} from "./main-object-tabs";
import type { MainObjectTabsExtensions } from "./main-object-tabs-context";
import {
  TerminalTabIcon,
  TerminalTabMenuRows,
  TerminalTabView,
  notifyOwnerTerminalsChanged,
  subscribeAnyOwnerTerminals,
  terminalTabTooltip,
  type XtermHandleFactory,
} from "./terminal";
import {
  ownerStorageKey,
  readPersistedTerminalTabs,
  removePersistedTerminalTab,
  restoreOwnerTerminals,
  upsertPersistedTerminalTab,
  type TerminalRestoreClient,
} from "./terminal-restore";

type TerminalRuntime = {
  status: TerminalStatus;
  commandFailed: boolean;
};

export type MainObjectRuntimeExtensionsOptions = {
  /** Override platform browser support check (defaults to `useBrowserSupported()`). */
  browserSupported?: boolean | undefined;
  /** Injectable folder chooser for `Terminal in…` tests. */
  chooseTerminalFolder?: (() => Promise<string | null>) | undefined;
  /** Injectable xterm factory for deterministic Terminal UI tests. */
  createTerminalHandle?: XtermHandleFactory | undefined;
  /** Injectable device-local storage for terminal restore persistence tests. */
  storage?: Storage | undefined;
};

function apiOwnerOf(owner: MainObjectOwner): ApiMainObjectOwner {
  return { kind: owner.kind, id: owner.id };
}

function terminalOrderInStore(
  store: MainObjectTabStore,
  tabKey: string,
): number {
  const terminals = store
    .snapshot()
    .open.filter((tab) => tab.kind === "terminal");
  const index = terminals.findIndex((tab) => tab.key === tabKey);
  return index >= 0 ? index : terminals.length;
}

/**
 * Opens a Browser tab inside a Ticket or Plan `MainObjectTabStore`.
 * Clicked web links open in the shared italic preview slot by default;
 * explicit `+ → Browser` and pop-up tabs pass `{ keep: true }`.
 */
export function openMainObjectBrowserTab(
  store: MainObjectTabStore,
  url?: string,
  options?: { keep?: boolean },
): string {
  return store.open(
    createMainObjectBrowserTarget({ url }),
    options?.keep ? { keep: true } : undefined,
  );
}

/**
 * Builds the `MainObjectTabsExtensions` wired into `MainObjectTabsProvider`
 * so every Ticket and Plan main object gets interactive multi-owner Terminals
 * (`T-UB776`, `T-UB766`, `T-UB765`) and isolated Browser tabs (`T-UB767`,
 * `T-UB768`, `T-UB770`, `T-UB779`).
 */
export function useMainObjectRuntimeExtensions(
  options: MainObjectRuntimeExtensionsOptions = {},
): MainObjectTabsExtensions {
  const {
    browserSupported: browserSupportedOverride,
    chooseTerminalFolder,
    createTerminalHandle,
    storage,
  } = options;
  const terminalClient = useTerminalClient();
  const browserClient = useBrowserClient();
  const detectedBrowserSupport = useBrowserSupported(
    browserClient,
    browserSupportedOverride === undefined,
  );
  const browserSupported = browserSupportedOverride ?? detectedBrowserSupport;

  const [terminalRuntime, setTerminalRuntime] = useState<
    Record<string, TerminalRuntime>
  >({});
  const [browserLoading, setBrowserLoading] = useState<Record<string, boolean>>(
    {},
  );
  const [runningCountByOwner, setRunningCountByOwner] = useState<
    Record<string, number>
  >({});
  const [settledRestoreOwners, setSettledRestoreOwners] = useState<
    ReadonlySet<string>
  >(() => new Set());
  const restoredOwnersRef = useRef(new Set<string>());

  const restoreClient = useMemo<TerminalRestoreClient>(
    () => ({
      list: (owner) => terminalClient.list(owner),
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

  // Seed live running-terminal counts across all owners and stay in sync on any lifecycle change.
  useEffect(() => {
    let active = true;

    const refreshAll = () => {
      void terminalClient.list(null).then(
        (items) => {
          if (!active || !Array.isArray(items)) return;
          const next: Record<string, number> = {};
          for (const item of items) {
            if (item.status.kind !== "running") continue;
            const key = ownerStorageKey(item.owner);
            next[key] = (next[key] ?? 0) + 1;
          }
          setRunningCountByOwner(next);
        },
        () => {},
      );
    };

    const refreshOne = (owner: ApiMainObjectOwner) => {
      const key = ownerStorageKey(owner);
      void terminalClient.list(owner).then(
        (items) => {
          if (!active || !Array.isArray(items)) return;
          const count = items.reduce(
            (sum, item) => sum + (item.status.kind === "running" ? 1 : 0),
            0,
          );
          setRunningCountByOwner((previous) => {
            if ((previous[key] ?? 0) === count) return previous;
            if (count === 0) {
              const copy = { ...previous };
              delete copy[key];
              return copy;
            }
            return { ...previous, [key]: count };
          });
        },
        () => {},
      );
    };

    refreshAll();
    const unsubscribe = subscribeAnyOwnerTerminals(refreshOne);
    return () => {
      active = false;
      unsubscribe();
    };
  }, [terminalClient]);

  const openTerminalTab = useCallback(
    (store: MainObjectTabStore, folderOverride?: string) => {
      const target = createMainObjectTerminalTarget({
        ...(folderOverride ? { folderOverride, cwd: folderOverride } : {}),
      });
      store.open(target, { keep: true });
    },
    [],
  );

  const openBrowserTab = useCallback(
    (store: MainObjectTabStore, url?: string, options?: { keep?: boolean }) => {
      openMainObjectBrowserTab(store, url, options);
    },
    [],
  );

  const handleRestoreOwner = useCallback(
    ({
      owner,
      store,
    }: {
      owner: MainObjectOwner;
      store: MainObjectTabStore;
    }) => {
      const apiOwner = apiOwnerOf(owner);
      const key = ownerStorageKey(apiOwner);
      if (restoredOwnersRef.current.has(key)) return;
      restoredOwnersRef.current.add(key);

      const persisted = readPersistedTerminalTabs(apiOwner, storage);
      if (persisted.length === 0) return;

      void restoreOwnerTerminals(apiOwner, {
        client: restoreClient,
        storage,
      })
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
          if (result.restored.length > 0) {
            setTerminalRuntime((previous) => {
              const next = { ...previous };
              for (const entry of result.restored) {
                const tabKey = mainObjectTabKey({
                  kind: "terminal",
                  title: entry.title,
                  terminalId: entry.tabId,
                });
                next[tabKey] = {
                  status: entry.terminal.status,
                  commandFailed:
                    entry.terminal.status.kind === "exited" &&
                    entry.terminal.status.code !== 0,
                };
              }
              return next;
            });
          }
          notifyOwnerTerminalsChanged(apiOwner);
        })
        .catch(() => {})
        .finally(() => {
          setSettledRestoreOwners((previous) => {
            if (previous.has(key)) return previous;
            const next = new Set(previous);
            next.add(key);
            return next;
          });
        });
    },
    [restoreClient, storage],
  );

  const handleTerminalInfoChange = useCallback(
    (
      owner: MainObjectOwner,
      tab: MainObjectTerminalTab,
      store: MainObjectTabStore,
      info: TerminalInfo,
      commandFailed: boolean,
    ) => {
      const apiOwner = apiOwnerOf(owner);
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

      if (info.folder) {
        upsertPersistedTerminalTab(
          {
            owner: apiOwner,
            tabId: tab.terminalId,
            order: terminalOrderInStore(store, tab.key),
            folder: info.folder,
            title: nextTitle,
            lastTerminalId: info.id,
            ...(info.hidden_from_agents ? { hiddenFromAgents: true } : {}),
          },
          storage,
        );
      }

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
    [storage],
  );

  const handleTerminalAutoClose = useCallback(
    (
      owner: MainObjectOwner,
      tab: MainObjectTerminalTab,
      store: MainObjectTabStore,
      liveTerminalId: string,
    ) => {
      const apiOwner = apiOwnerOf(owner);
      removePersistedTerminalTab(apiOwner, tab.terminalId, storage);
      store.close(tab.key);
      void terminalClient
        .close(liveTerminalId)
        .then(() => notifyOwnerTerminalsChanged(apiOwner))
        .catch(() => {});
    },
    [storage, terminalClient],
  );

  const handleToggleTerminalHidden = useCallback(
    (
      owner: MainObjectOwner,
      tab: MainObjectTerminalTab,
      store: MainObjectTabStore,
    ) => {
      const apiOwner = apiOwnerOf(owner);
      const nextHidden = !tab.hiddenFromAgents;
      store.update(tab.key, (current) =>
        current.kind === "terminal"
          ? { ...current, hiddenFromAgents: nextHidden }
          : current,
      );
      const folder = tab.cwd ?? tab.folderOverride;
      if (folder) {
        upsertPersistedTerminalTab(
          {
            owner: apiOwner,
            tabId: tab.terminalId,
            order: terminalOrderInStore(store, tab.key),
            folder,
            title: tab.title,
            ...(tab.liveTerminalId
              ? { lastTerminalId: tab.liveTerminalId }
              : {}),
            ...(nextHidden ? { hiddenFromAgents: true } : {}),
          },
          storage,
        );
      }
      if (!tab.liveTerminalId) return;
      void terminalClient
        .setHidden(tab.liveTerminalId, nextHidden)
        .then((updated) => {
          store.update(tab.key, (current) =>
            current.kind === "terminal"
              ? { ...current, hiddenFromAgents: updated.hidden_from_agents }
              : current,
          );
          if (updated.folder) {
            upsertPersistedTerminalTab(
              {
                owner: apiOwner,
                tabId: tab.terminalId,
                order: terminalOrderInStore(store, tab.key),
                folder: updated.folder,
                title: updated.title || updated.shell_name || tab.title,
                lastTerminalId: updated.id,
                ...(updated.hidden_from_agents
                  ? { hiddenFromAgents: true }
                  : {}),
              },
              storage,
            );
          }
          notifyOwnerTerminalsChanged(apiOwner);
        })
        .catch(() => {
          store.update(tab.key, (current) =>
            current.kind === "terminal"
              ? { ...current, hiddenFromAgents: Boolean(tab.hiddenFromAgents) }
              : current,
          );
        });
    },
    [storage, terminalClient],
  );

  const handleBrowserTabChange = useCallback(
    (
      tab: MainObjectBrowserTab,
      store: MainObjectTabStore,
      change: BrowserTabMetadataChange,
    ) => {
      if (change.loading !== undefined) {
        setBrowserLoading((previous) =>
          previous[tab.key] === change.loading
            ? previous
            : { ...previous, [tab.key]: change.loading! },
        );
      }
      if (change.url !== undefined || change.title !== undefined) {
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
          return {
            ...current,
            url: nextUrl,
            title: nextTitle,
          };
        });
      }
    },
    [],
  );

  const handleTabsClosed = useCallback(
    ({
      owner,
      tabs,
    }: {
      owner: MainObjectOwner;
      tabs: readonly MainObjectTab[];
      store: MainObjectTabStore;
    }) => {
      const apiOwner = apiOwnerOf(owner);
      for (const tab of tabs) {
        if (tab.kind === "terminal") {
          removePersistedTerminalTab(apiOwner, tab.terminalId, storage);
          if (tab.liveTerminalId) {
            void terminalClient
              .close(tab.liveTerminalId)
              .then(() => notifyOwnerTerminalsChanged(apiOwner))
              .catch(() => {});
          }
        } else if (tab.kind === "browser") {
          void browserClient.closeTab(tab.browserId).catch(() => {});
        }
      }
    },
    [browserClient, storage, terminalClient],
  );

  const hasRunningTerminal = useCallback(
    (owner: MainObjectOwner): boolean => {
      const key = ownerStorageKey(apiOwnerOf(owner));
      return (runningCountByOwner[key] ?? 0) > 0;
    },
    [runningCountByOwner],
  );

  return useMemo<MainObjectTabsExtensions>(
    () => ({
      renderNewTabControl: ({ store }) => {
        // ChatTabsPanel owns its own ChatFileTabStore and renders its own TabsPlusMenu.
        if (!store) return undefined;
        return (
          <TabsPlusMenu
            chooseFolder={chooseTerminalFolder}
            onNewTerminal={(folderOverride) =>
              openTerminalTab(store, folderOverride)
            }
            onNewBrowser={
              browserSupported
                ? () => openBrowserTab(store, undefined, { keep: true })
                : undefined
            }
            browserSupported={browserSupported}
          />
        );
      },
      onOpenTerminal: ({ store, folderOverride }) =>
        openTerminalTab(store, folderOverride),
      onRestoreOwner: handleRestoreOwner,
      onTabsClosed: handleTabsClosed,
      hasRunningTerminal,
      emptyState: (
        <div className="tabs-empty-copy">
          <p className="tabs-empty-title">No tabs yet</p>
          <p className="tabs-empty-hint">
            <Kbd>{shortcutLabel("tabs-open-terminal")}</Kbd>
            <span>opens a Terminal</span>
          </p>
        </div>
      ),
      tabIcon: (tab) => {
        if (tab.kind === "terminal") {
          const runtime = terminalRuntime[tab.key];
          const status = runtime?.status ?? { kind: "running" as const };
          const running = status.kind === "running";
          const failed =
            (status.kind === "exited" && status.code !== 0) ||
            Boolean(runtime?.commandFailed);
          return (
            <TerminalTabIcon
              running={running}
              failed={failed}
              hidden={Boolean(tab.hiddenFromAgents)}
            />
          );
        }
        if (tab.kind === "browser") {
          return browserLoading[tab.key] ? (
            <LoaderCircle
              size={16}
              className="animate-spin"
              aria-hidden="true"
            />
          ) : (
            <Globe size={15} aria-hidden="true" />
          );
        }
        return undefined;
      },
      tabTooltip: (tab) => {
        if (tab.kind === "terminal") {
          const runtime = terminalRuntime[tab.key];
          const status = runtime?.status ?? { kind: "running" as const };
          const running = status.kind === "running";
          const failed =
            (status.kind === "exited" && status.code !== 0) ||
            Boolean(runtime?.commandFailed);
          return {
            content: terminalTabTooltip({
              title: tab.title,
              folder: tab.cwd ?? tab.folderOverride,
              hiddenFromAgents: Boolean(tab.hiddenFromAgents),
              running,
              failed,
            }),
            always: true,
          };
        }
        if (tab.kind === "browser") {
          const content = [
            tab.title,
            tab.url && tab.url !== tab.title ? tab.url : "",
            tab.preview ? "Preview" : "",
          ]
            .filter(Boolean)
            .join(" · ");
          return content ? { content, always: true } : undefined;
        }
        return undefined;
      },
      tabLeadingContextMenu: ({ owner, tab, store }) => {
        if (tab.kind !== "terminal") return undefined;
        return () => (
          <TerminalTabMenuRows
            hidden={Boolean(tab.hiddenFromAgents)}
            onToggleHidden={() => handleToggleTerminalHidden(owner, tab, store)}
          />
        );
      },
      stageRenderers: {
        terminal: ({ owner, tab, active, store }) => {
          if (tab.kind !== "terminal") return null;
          const apiOwner = apiOwnerOf(owner);
          const ownerKey = ownerStorageKey(apiOwner);
          // Wait for relaunch restore only for tabs persisted from a prior session.
          const awaitingRestore =
            !tab.liveTerminalId &&
            !settledRestoreOwners.has(ownerKey) &&
            readPersistedTerminalTabs(apiOwner, storage).some(
              (saved) => saved.tabId === tab.terminalId,
            );
          if (awaitingRestore) {
            return <div className="terminal-view" data-terminal-restoring="" />;
          }
          return (
            <TerminalTabView
              owner={apiOwner}
              terminalId={tab.liveTerminalId}
              folderOverride={tab.folderOverride}
              initialFolder={tab.cwd}
              initialShellName={tab.shellName}
              initialHidden={tab.hiddenFromAgents}
              hiddenFromAgents={tab.hiddenFromAgents}
              active={active}
              client={terminalClient}
              createHandle={createTerminalHandle}
              onInfoChange={(info, commandFailed) =>
                handleTerminalInfoChange(owner, tab, store, info, commandFailed)
              }
              onAutoClose={(liveId) =>
                handleTerminalAutoClose(owner, tab, store, liveId)
              }
            />
          );
        },
        browser: ({ owner, tab, active, store }) => {
          if (tab.kind !== "browser") return null;
          return (
            <BrowserTabView
              tabId={tab.browserId}
              owner={apiOwnerOf(owner)}
              initialUrl={tab.url}
              active={active}
              browserSupported={browserSupported}
              client={browserClient}
              onOpenNewTab={(url) => openBrowserTab(store, url, { keep: true })}
              onKeepPreview={() => store.keep(tab.key)}
              onTabChange={(change) =>
                handleBrowserTabChange(tab, store, change)
              }
            />
          );
        },
      },
    }),
    [
      browserClient,
      browserLoading,
      browserSupported,
      chooseTerminalFolder,
      createTerminalHandle,
      handleBrowserTabChange,
      handleRestoreOwner,
      handleTabsClosed,
      handleTerminalAutoClose,
      handleTerminalInfoChange,
      handleToggleTerminalHidden,
      hasRunningTerminal,
      openBrowserTab,
      openTerminalTab,
      settledRestoreOwners,
      storage,
      terminalClient,
      terminalRuntime,
    ],
  );
}
