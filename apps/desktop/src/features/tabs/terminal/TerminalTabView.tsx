import { FitAddon } from "@xterm/addon-fit";
import { Terminal, type ITheme, type ITerminalOptions } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import {
  ArrowDown,
  CircleAlert,
  EyeOff,
  Folder,
  RotateCw,
} from "@/features/tabs/icons";
import { useCallback, useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { FailureDetails } from "@/components/ui/failure-alert";
import { Tooltip } from "@/components/ui/tooltip";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  decodeTerminalBase64,
  useTerminalClient,
  type MainObjectOwner,
  type TerminalClient,
  type TerminalInfo,
  type TerminalStatus,
  type TerminalStreamEvent,
} from "@/lib/api/terminal";
import { isMacPlatform } from "@/lib/platform";
import { classifyTerminalKey } from "./terminal-keys";
import { formatTerminalFolder } from "./terminal-tab-format";
import { readTerminalTheme, readTerminalTypography } from "./terminal-theme";
import { notifyOwnerTerminalsChanged } from "./use-owner-terminals";
import "./terminal-tab.css";

const DEFAULT_COLS = 80;
const DEFAULT_ROWS = 24;
/** How many lines of each shell are kept to scroll back through. */
const SCROLLBACK = 10_000;

export interface XtermHandle {
  readonly cols: number;
  readonly rows: number;
  write(data: string | Uint8Array): void;
  reset(): void;
  focus(): void;
  fit(): { cols: number; rows: number };
  setTheme(theme: ITheme): void;
  hasSelection(): boolean;
  getSelection(): string;
  paste(text: string): void;
  onData(listener: (data: string) => void): () => void;
  attachCustomKeyEventHandler(handler: (event: KeyboardEvent) => boolean): void;
  /** Tells how many lines came in below since the person scrolled up. */
  watchNewLines?(listener: (lines: number) => void): () => void;
  scrollToBottom?(): void;
  registerOsc133Handler(handler: (payload: string) => void): () => void;
  dispose(): void;
}

export type XtermHandleFactory = (
  container: HTMLElement,
  options: ITerminalOptions,
) => XtermHandle;

function createBrowserXtermHandle(
  container: HTMLElement,
  options: ITerminalOptions,
): XtermHandle {
  const terminal = new Terminal({ ...options, scrollback: SCROLLBACK });
  const fitAddon = new FitAddon();
  terminal.loadAddon(fitAddon);
  terminal.open(container);
  container.querySelector(".xterm-viewport")?.classList.add("q-scroll");
  try {
    fitAddon.fit();
  } catch {
    // Container may not have measured geometry yet; ResizeObserver will fit once laid out.
  }

  return {
    get cols() {
      return terminal.cols || DEFAULT_COLS;
    },
    get rows() {
      return terminal.rows || DEFAULT_ROWS;
    },
    write(data) {
      terminal.write(data);
    },
    reset() {
      terminal.reset();
    },
    focus() {
      terminal.focus();
    },
    fit() {
      try {
        fitAddon.fit();
      } catch {
        // Ignore fit failures while hidden or zero-sized.
      }
      return {
        cols: Math.max(2, terminal.cols || DEFAULT_COLS),
        rows: Math.max(1, terminal.rows || DEFAULT_ROWS),
      };
    },
    setTheme(theme) {
      terminal.options.theme = theme;
    },
    hasSelection() {
      return terminal.hasSelection();
    },
    getSelection() {
      return terminal.getSelection();
    },
    paste(text) {
      terminal.paste(text);
    },
    onData(listener) {
      const disposable = terminal.onData(listener);
      return () => disposable.dispose();
    },
    attachCustomKeyEventHandler(handler) {
      terminal.attachCustomKeyEventHandler(handler);
    },
    watchNewLines(listener) {
      // Where the output ended when the person scrolled up; null at the bottom.
      let seen: number | null = null;
      let told = 0;
      const check = () => {
        const buffer = terminal.buffer.active;
        if (buffer.viewportY >= buffer.baseY) seen = null;
        else seen ??= buffer.baseY;
        const added = seen === null ? 0 : buffer.baseY - seen;
        if (added !== told) listener((told = added));
      };
      const disposables = [
        terminal.onScroll(check),
        terminal.onWriteParsed(check),
      ];
      // A wheel or scrollbar scroll does not reach `onScroll`.
      const viewport = terminal.element?.querySelector(".xterm-viewport");
      const later = () => requestAnimationFrame(check);
      viewport?.addEventListener("scroll", later);
      terminal.element?.addEventListener("wheel", later);
      return () => {
        disposables.forEach((item) => item.dispose());
        viewport?.removeEventListener("scroll", later);
        terminal.element?.removeEventListener("wheel", later);
      };
    },
    scrollToBottom() {
      terminal.scrollToBottom();
    },
    registerOsc133Handler(handler) {
      const disposable = terminal.parser.registerOscHandler(133, (payload) => {
        handler(payload);
        return false;
      });
      return () => disposable.dispose();
    },
    dispose() {
      terminal.dispose();
    },
  };
}

export type TerminalTabViewProps = {
  owner: MainObjectOwner;
  /** Live backend terminal id when reattaching; omitted when spawning a fresh shell. */
  terminalId?: string | undefined;
  /** Optional explicit folder override (from `Terminal in…` or relaunched tab). */
  folderOverride?: string | undefined;
  /** Fallback folder path shown until the backend responds. */
  initialFolder?: string | undefined;
  /** Fallback shell name shown until the backend responds. */
  initialShellName?: string | undefined;
  /** Initial hidden-from-agents flag for freshly respawned sessions after relaunch. */
  initialHidden?: boolean | undefined;
  /** Controlled hidden-from-agents state (updated from the tab context menu). */
  hiddenFromAgents?: boolean | undefined;
  /** Whether this terminal tab is currently active and visible. */
  active: boolean;
  /** Optional injectable client override (defaults to `useTerminalClient()`). */
  client?: TerminalClient | undefined;
  /** Optional xterm factory override for deterministic unit tests. */
  createHandle?: XtermHandleFactory | undefined;
  /** Notifies parent when terminal metadata, title, status, or command error state updates. */
  onInfoChange?:
    ((info: TerminalInfo, commandFailed: boolean) => void) | undefined;
  /** Called when the shell exits cleanly with code 0 so the parent closes the tab. */
  onAutoClose?: ((terminalId: string) => void) | undefined;
};

/**
 * Interactive PTY terminal view backed by `@xterm/xterm` and ticketd's
 * desktop `TerminalRegistry`. Unmounting does NOT close the PTY so closing the
 * Tabs panel or navigating away keeps running shells alive.
 */
export function TerminalTabView({
  owner,
  terminalId,
  folderOverride,
  initialFolder,
  initialShellName = "shell",
  initialHidden = false,
  hiddenFromAgents,
  active,
  client: clientOverride,
  createHandle = createBrowserXtermHandle,
  onInfoChange,
  onAutoClose,
}: TerminalTabViewProps) {
  const contextClient = useTerminalClient();
  const client = clientOverride ?? contextClient;

  const stageRef = useRef<HTMLDivElement>(null);
  const handleRef = useRef<XtermHandle | null>(null);
  const infoRef = useRef<TerminalInfo | null>(null);
  const initialTerminalIdRef = useRef(terminalId);
  const spawnConfigRef = useRef({
    folderOverride,
    initialFolder,
    initialHidden,
  });
  const callbacksRef = useRef({ onInfoChange, onAutoClose });
  const commandFailedRef = useRef(false);
  const lastSizeRef = useRef<{ cols: number; rows: number }>({
    cols: DEFAULT_COLS,
    rows: DEFAULT_ROWS,
  });
  const autoClosedIdRef = useRef<string | null>(null);
  const generationRef = useRef(0);

  const [info, setInfo] = useState<TerminalInfo | null>(null);
  const [spawnError, setSpawnError] = useState<FailureDescription | null>(null);
  const [restarting, setRestarting] = useState(false);
  const [newLines, setNewLines] = useState(0);

  const ownerKind = owner.kind;
  const ownerId = owner.id;

  useEffect(() => {
    callbacksRef.current = { onInfoChange, onAutoClose };
  }, [onInfoChange, onAutoClose]);

  useEffect(() => {
    spawnConfigRef.current = { folderOverride, initialFolder, initialHidden };
  }, [folderOverride, initialFolder, initialHidden]);

  const notifyInfo = useCallback(
    (nextInfo: TerminalInfo, commandFailed: boolean) => {
      infoRef.current = nextInfo;
      commandFailedRef.current = commandFailed;
      setInfo(nextInfo);
      callbacksRef.current.onInfoChange?.(nextInfo, commandFailed);
    },
    [],
  );

  const triggerAutoClose = useCallback((id: string) => {
    if (autoClosedIdRef.current === id) return;
    autoClosedIdRef.current = id;
    callbacksRef.current.onAutoClose?.(id);
  }, []);

  const handleStreamEvent = useCallback(
    (generation: number, event: TerminalStreamEvent) => {
      if (generation !== generationRef.current) return;
      const xterm = handleRef.current;
      const current = infoRef.current;

      switch (event.kind) {
        case "output": {
          if (xterm && event.data_base64) {
            xterm.write(decodeTerminalBase64(event.data_base64));
          }
          break;
        }
        case "title": {
          if (current && current.title !== event.title) {
            notifyInfo(
              { ...current, title: event.title },
              commandFailedRef.current,
            );
          }
          break;
        }
        case "status": {
          if (current) {
            const changed =
              current.status.kind !== event.status.kind ||
              (current.status.kind === "exited" &&
                event.status.kind === "exited" &&
                current.status.code !== event.status.code);
            if (changed) {
              notifyInfo(
                { ...current, status: event.status },
                event.status.kind === "running"
                  ? commandFailedRef.current
                  : event.status.code !== 0,
              );
              notifyOwnerTerminalsChanged({ kind: ownerKind, id: ownerId });
            }
          }
          break;
        }
        case "exit": {
          const nextStatus: TerminalStatus = {
            kind: "exited",
            code: event.code,
          };
          if (current) {
            notifyInfo({ ...current, status: nextStatus }, event.code !== 0);
          }
          notifyOwnerTerminalsChanged({ kind: ownerKind, id: ownerId });
          if (event.code === 0) {
            triggerAutoClose(event.id);
          }
          break;
        }
      }
    },
    [notifyInfo, ownerId, ownerKind, triggerAutoClose],
  );

  const syncResize = useCallback(
    (force = false) => {
      const xterm = handleRef.current;
      if (!xterm) return;
      const next = xterm.fit();
      const prev = lastSizeRef.current;
      const changed = next.cols !== prev.cols || next.rows !== prev.rows;
      lastSizeRef.current = next;
      const current = infoRef.current;
      if (current && current.status.kind === "running" && (changed || force)) {
        void client.resize(current.id, next.cols, next.rows).catch(() => {});
      }
    },
    [client],
  );

  const connectSession = useCallback(
    async (existingId?: string) => {
      const generation = ++generationRef.current;
      autoClosedIdRef.current = null;
      setSpawnError(null);

      const xterm = handleRef.current;
      const size = xterm
        ? xterm.fit()
        : { cols: DEFAULT_COLS, rows: DEFAULT_ROWS };
      lastSizeRef.current = size;

      const ownerArg: MainObjectOwner = { kind: ownerKind, id: ownerId };
      const onEvent = (event: TerminalStreamEvent) =>
        handleStreamEvent(generation, event);
      const {
        folderOverride: currentOverride,
        initialFolder: currentInitialFolder,
        initialHidden: currentInitialHidden,
      } = spawnConfigRef.current;

      let resolved: TerminalInfo | null = null;
      let respawned = false;
      // A shell started here that no tab adopts would run until the app quits.
      const discardIfStale = (id: string) => {
        if (generation === generationRef.current) return false;
        void client.close(id).catch(() => {});
        return true;
      };

      if (existingId) {
        try {
          resolved = await client.attach(existingId, onEvent);
        } catch {
          if (generation !== generationRef.current) return;
          // Stale session id (e.g. after app relaunch) falls back to a fresh shell.
          respawned = true;
        }
      }

      if (!resolved) {
        try {
          resolved = await client.spawn(
            ownerArg,
            {
              folderOverride:
                currentOverride ??
                (respawned ? (currentInitialFolder ?? null) : null),
              cols: size.cols,
              rows: size.rows,
            },
            onEvent,
          );
        } catch (reason) {
          if (generation !== generationRef.current) return;
          setSpawnError(describeFailure(reason, "start the terminal"));
          return;
        }
        if (discardIfStale(resolved.id)) return;
      }

      if (generation !== generationRef.current) return;

      if (
        (respawned || !existingId) &&
        currentInitialHidden &&
        !resolved.hidden_from_agents
      ) {
        try {
          resolved = await client.setHidden(resolved.id, true);
        } catch {
          // Keep the spawned session even if restoring hidden state failed.
        }
        if (discardIfStale(resolved.id)) return;
      }

      notifyInfo(
        resolved,
        resolved.status.kind === "exited" && resolved.status.code !== 0,
      );
      notifyOwnerTerminalsChanged(ownerArg);

      if (resolved.status.kind === "exited" && resolved.status.code === 0) {
        triggerAutoClose(resolved.id);
        return;
      }

      if (resolved.status.kind === "running") {
        void client.resize(resolved.id, size.cols, size.rows).catch(() => {});
      }
    },
    [
      client,
      handleStreamEvent,
      notifyInfo,
      ownerId,
      ownerKind,
      triggerAutoClose,
    ],
  );

  useEffect(() => {
    const stage = stageRef.current;
    if (!stage) return;

    const typography = readTerminalTypography(stage);
    const theme = readTerminalTheme(stage);
    const xterm = createHandle(stage, {
      fontFamily: typography.fontFamily,
      fontSize: typography.fontSize,
      lineHeight: typography.lineHeight,
      fontWeight: "400",
      cursorBlink: true,
      cursorStyle: "block",
      convertEol: false,
      theme,
    });
    handleRef.current = xterm;

    xterm.attachCustomKeyEventHandler((event) => {
      const mac = isMacPlatform();
      const action = classifyTerminalKey(event, mac);
      if (action === "app") {
        return false;
      }
      if (action === "copy") {
        if (event.type === "keydown") {
          if (xterm.hasSelection()) {
            const selected = xterm.getSelection();
            if (selected) {
              void navigator.clipboard?.writeText(selected).catch(() => {});
            }
          }
          if (!mac) {
            event.preventDefault();
          }
        }
        return false;
      }
      if (action === "paste") {
        if (!mac && event.type === "keydown") {
          event.preventDefault();
          void navigator.clipboard
            ?.readText()
            .then((text) => {
              if (text) xterm.paste(text);
            })
            .catch(() => {});
        }
        return false;
      }
      return true;
    });

    const disposeNewLines = xterm.watchNewLines?.(setNewLines);

    const disposeData = xterm.onData((data) => {
      const current = infoRef.current;
      if (!current || current.status.kind !== "running") return;
      void client.write(current.id, data, false).catch(() => {});
    });

    const disposeOsc = xterm.registerOsc133Handler((payload) => {
      const current = infoRef.current;
      if (!current || current.status.kind !== "running") return;
      if (payload.startsWith("D;")) {
        const rawCode = payload.slice(2).split(";")[0] ?? "";
        const parsed = Number.parseInt(rawCode, 10);
        if (Number.isFinite(parsed)) {
          const failed = parsed !== 0;
          if (failed !== commandFailedRef.current) {
            notifyInfo(current, failed);
          }
        }
      } else if (payload.startsWith("B") || payload.startsWith("C")) {
        if (commandFailedRef.current) {
          notifyInfo(current, false);
        }
      }
    });

    let resizeObserver: ResizeObserver | undefined;
    if (typeof ResizeObserver !== "undefined") {
      resizeObserver = new ResizeObserver(() => {
        syncResize(false);
      });
      resizeObserver.observe(stage);
    }

    let themeObserver: MutationObserver | undefined;
    if (typeof MutationObserver !== "undefined") {
      themeObserver = new MutationObserver(() => {
        if (stageRef.current) {
          xterm.setTheme(readTerminalTheme(stageRef.current));
        }
      });
      themeObserver.observe(document.documentElement, {
        attributes: true,
        attributeFilter: ["data-theme", "class"],
      });
    }

    void connectSession(initialTerminalIdRef.current);

    return () => {
      generationRef.current += 1;
      resizeObserver?.disconnect();
      themeObserver?.disconnect();
      disposeOsc();
      disposeData();
      disposeNewLines?.();
      xterm.dispose();
      handleRef.current = null;
    };
  }, [client, connectSession, createHandle, notifyInfo, syncResize]);

  useEffect(() => {
    if (!active) return;
    syncResize(false);
    handleRef.current?.focus();
  }, [active, syncResize]);

  const effectiveHidden =
    hiddenFromAgents ?? info?.hidden_from_agents ?? initialHidden;

  useEffect(() => {
    if (
      infoRef.current &&
      hiddenFromAgents !== undefined &&
      infoRef.current.hidden_from_agents !== hiddenFromAgents
    ) {
      infoRef.current = {
        ...infoRef.current,
        hidden_from_agents: hiddenFromAgents,
      };
      setInfo(infoRef.current);
    }
  }, [hiddenFromAgents]);

  const handleRestart = async () => {
    const current = infoRef.current;
    const xterm = handleRef.current;
    if (!current || restarting) return;

    setRestarting(true);
    setSpawnError(null);
    const generation = ++generationRef.current;
    autoClosedIdRef.current = null;
    const size = xterm
      ? xterm.fit()
      : { cols: DEFAULT_COLS, rows: DEFAULT_ROWS };
    lastSizeRef.current = size;

    try {
      let resetPending = true;
      // Keep the previous output until the bridge starts the replacement shell.
      const resetOutput = () => {
        if (!resetPending) return;
        resetPending = false;
        xterm?.reset();
      };
      const restarted = await client.restart(
        current.id,
        size.cols,
        size.rows,
        (event) => {
          if (generation !== generationRef.current) return;
          resetOutput();
          handleStreamEvent(generation, event);
        },
      );
      if (generation !== generationRef.current) return;
      resetOutput();
      notifyInfo(restarted, false);
      notifyOwnerTerminalsChanged({ kind: ownerKind, id: ownerId });
      xterm?.focus();
    } catch (reason) {
      if (generation !== generationRef.current) return;
      setSpawnError(describeFailure(reason, "restart the terminal"));
    } finally {
      if (generation === generationRef.current) {
        setRestarting(false);
      }
    }
  };

  const exitedCode =
    info?.status.kind === "exited" && info.status.code !== 0
      ? info.status.code
      : null;
  const displayFolder = formatTerminalFolder(
    info?.folder ?? folderOverride ?? initialFolder,
  );
  const shellName = info?.shell_name ?? initialShellName;

  return (
    <div className="terminal-view" data-terminal-view="">
      <div
        ref={stageRef}
        className="terminal-stage"
        data-terminal-surface=""
        onMouseDown={() => handleRef.current?.focus()}
      >
        {newLines > 0 && (
          <Button
            type="button"
            variant="outline"
            size="compact"
            data-term-latest=""
            aria-label={`Go to the latest line, ${newLines} new`}
            onMouseDown={(event) => event.stopPropagation()}
            onClick={() => {
              handleRef.current?.scrollToBottom?.();
              handleRef.current?.focus();
            }}
          >
            <ArrowDown aria-hidden="true" />
            {newLines === 1 ? "1 new line" : `${newLines} new lines`}
          </Button>
        )}
      </div>
      {spawnError ? (
        <div className="term-end" role="alert">
          <CircleAlert size={15} aria-hidden="true" />
          <span className="term-end-message">{spawnError.sentence}</span>
          <span className="term-end-spacer" />
          <FailureDetails
            details={spawnError.details}
            small
            variant="popover"
          />
          <Button
            type="button"
            variant="outline"
            size="compact"
            onClick={() =>
              void (exitedCode === null
                ? connectSession(infoRef.current?.id)
                : handleRestart())
            }
          >
            <RotateCw size={13} aria-hidden="true" />
            <span>Retry</span>
          </Button>
        </div>
      ) : exitedCode !== null ? (
        <div className="term-end" role="status">
          <CircleAlert size={15} aria-hidden="true" />
          <span className="term-end-message">
            The shell stopped with code {exitedCode}. Its output is kept until
            you restart it.
          </span>
          <span className="term-end-spacer" />
          <Button
            type="button"
            variant="outline"
            size="compact"
            disabled={restarting}
            onClick={() => void handleRestart()}
          >
            <RotateCw size={13} aria-hidden="true" />
            <span>Restart</span>
          </Button>
        </div>
      ) : (
        <div className="term-foot" data-terminal-footer="">
          <Folder size={14} aria-hidden="true" />
          {displayFolder ? (
            <Tooltip content={displayFolder} overflowOnly>
              <span className="location">{displayFolder}</span>
            </Tooltip>
          ) : (
            <span className="location" />
          )}
          <span className="label">
            {effectiveHidden ? (
              <>
                <EyeOff size={13} aria-hidden="true" />
                <span>Hidden from agents</span>
              </>
            ) : (
              <span className="mono">{shellName}</span>
            )}
          </span>
        </div>
      )}
    </div>
  );
}
