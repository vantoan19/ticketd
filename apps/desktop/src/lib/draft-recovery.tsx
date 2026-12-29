import {
  use,
  useCallback,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { z } from "zod";
import { draftRetention, type DraftRetention } from "./api/attachments";
import { invoke, isWorkspaceCode, toFailure } from "./api/bridge-failure";
import { lazyView } from "@/app/lazy-view";
import { countsClient } from "./api/counts";
import {
  isRunning,
  useUpgradeScreen,
  useWorkspaceUpgrade,
} from "./upgrade-state";
import type { WorkspaceUpgrade } from "./api/workspace-upgrade";
import { startupMode } from "./startup-frame";
import { WindowBar } from "@/components/layout/WindowBar";
import {
  clearWorkspaceFailure,
  getWorkspaceFailure,
  type WorkspaceState,
  reportWorkspaceFailure,
} from "./workspace-state";
import { WorkspaceNoticeContext } from "./workspace-notice-context";
import { Button } from "@/components/ui/button";
import { FailureDetails } from "@/components/ui/failure-alert";
import { PopoverBody, PopoverFooter } from "@/components/ui/popover";
import { Tooltip } from "@/components/ui/tooltip";
import { StatusDot } from "@/components/ui/status-dot";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  DraftRecoveryContext as Context,
  DraftRecoveryErrorContext as ErrorContext,
  DraftRecoveryGenerationContext as GenerationContext,
  DraftRecoveryNoticesContext as NoticesContext,
  DraftRecoveryReadyContext as ReadyContext,
  type DraftRecovery,
} from "./draft-recovery-context";

const LazyRecoveryScreen = lazyView(() =>
  import("./recovery-screen").then((module) => module.RecoveryScreen),
);
const LazyUpgradeScreen = lazyView(() =>
  import("./upgrade-screen").then((module) => module.UpgradeScreen),
);

type RecoveryStore = DraftRecovery & {
  has: (owner: string) => boolean;
  /** Settles once the stored rows are in `read` and `has`. */
  loaded: Promise<void>;
  retire: () => void;
};

function recoveryStore(
  /** The stored recovery rows. Writes wait for them; reads need them loaded. */
  loading: Promise<DraftRetention[]>,
  /** A failure to protect drafts, or null once writes succeed again. */
  onError: (reason: unknown) => void,
  onReload: (
    restored: DraftRetention[],
    cutover: boolean,
    previous: RecoveryStore,
  ) => void,
): RecoveryStore {
  const records = new Map<string, DraftRetention>();
  const visible = new Map<string, unknown>();
  const loaded = loading.then((initial) => {
    for (const record of initial) {
      records.set(record.owner, record);
      // A write queued while loading is newer than the stored row.
      if (!visible.has(record.owner)) visible.set(record.owner, record.payload);
    }
  });
  // Observed by the provider; writes see it through `loaded` below.
  loaded.catch(() => {});
  // One entry per owner: a newer put replaces a write that has not started.
  const queue: { owner: string; write: () => Promise<void> }[] = [];
  let running: Promise<void> | null = null;
  let error: unknown = null;
  let transitioning = false;
  let retired = false;
  const pump = (): Promise<void> => {
    if (running) return running;
    if (transitioning || retired) return Promise.resolve();
    if (error) return Promise.reject(error);
    running = (async () => {
      await loaded;
      while (queue.length) {
        await queue[0]?.write();
        queue.shift();
      }
    })()
      .catch((reason) => {
        error = reason;
        if (!transitioning && !retired) onError(reason);
        throw reason;
      })
      .finally(() => {
        running = null;
      });
    return running;
  };
  const flush = async () => {
    if (transitioning || retired)
      throw new Error("Draft recovery store is no longer writable");
    // Background writes stay latched after a failure so a failing disk is not
    // hammered on every keystroke. An explicit flush is a person's save or
    // retry: it clears the latch and tries the queued writes again, so a save
    // can succeed as soon as access returns. The failure is cleared only once
    // the writes succeed, so the workspace band never flickers off and on.
    const failed = error !== null;
    if (error && !running) error = null;
    await settle();
    if (failed) onError(null);
  };
  const settle = async () => {
    while (queue.length || running) {
      if (error) throw error;
      await pump();
    }
    if (error) throw error;
  };
  const store: RecoveryStore = {
    active: true,
    has: (owner) => visible.has(owner),
    loaded,
    read(owner, schema) {
      const payload = visible.get(owner);
      return payload == null ? null : schema.parse(payload);
    },
    put(owner, payload, markdown, kind = "draft") {
      // A replaced workspace owns recovery now. Old mounted editors and their
      // unmount cleanup may finish later; they must not write through the new DB.
      if (transitioning || retired)
        return Promise.reject(
          new Error("Draft recovery store is no longer writable"),
        );
      visible.set(owner, payload);
      const write = async () => {
        const previous = records.get(owner);
        // Do not create empty recovery records on every untouched editor mount.
        if (!previous && payload == null && !markdown.length) return;
        if (
          previous &&
          JSON.stringify([
            previous.payload,
            previous.markdown,
            previous.kind,
          ]) === JSON.stringify([payload, markdown, kind])
        )
          return;
        const saved = await draftRetention.retain({
          owner,
          kind,
          revision: previous?.revision ?? 0,
          payload,
          markdown,
        });
        records.set(owner, saved);
      };
      // While a write runs, queue[0] is that write and must finish as it is.
      const waiting = queue.findIndex(
        (entry, index) => entry.owner === owner && (index > 0 || !running),
      );
      if (waiting === -1) queue.push({ owner, write });
      else queue[waiting] = { owner, write };
      const pending = settle();
      // Callers that deliberately await flush see the error; background edits show the banner.
      void pending.catch(() => {});
      return pending;
    },
    flush,
    async reloadAfterRestore() {
      if (transitioning || retired) return;
      transitioning = true;
      // RestoreDialog flushes before replacement. Drop late stale queue entries
      // while the new workspace's recovery rows are being loaded.
      queue.length = 0;
      try {
        await running?.catch(() => {});
        const [restored, cutover] = await Promise.all([
          draftRetention.list(),
          draftRetention.cutoverPending(),
        ]);
        onReload(restored, cutover, store);
      } catch (reason) {
        // Restore already committed. Keep stale records blocked if the new
        // workspace could not be read; the dialog asks the person to restart.
        retired = true;
        queue.length = 0;
        throw reason;
      }
    },
    retire() {
      transitioning = true;
      retired = true;
      queue.length = 0;
    },
    retry() {
      if (transitioning || retired) return;
      const failed = error !== null;
      error = null;
      void settle().then(
        () => {
          if (failed) onError(null);
        },
        () => {},
      );
    },
  };
  return store;
}

/**
 * Only the first commit sees this, before the provider's effect makes the store.
 * A write then fails visibly to its caller; editors repeat theirs when the store
 * arrives, since they depend on it.
 */
const notYetStarted: DraftRecovery = {
  active: true,
  retry: () => {},
  read: () => null,
  put: () =>
    Promise.reject(new Error("Draft recovery has not started loading yet")),
  flush: async () => {},
  reloadAfterRestore: async () => {},
};

/**
 * Chooses between the app and the startup screens that replace it (recovery,
 * and the upgrade wait). The window bar sits above that choice, so every one of
 * them has it where the native bar is off, and it stays mounted across them.
 */
export function DraftRecoveryProvider({ children }: { children: ReactNode }) {
  return (
    <>
      <WindowBar />
      <RecoveryHost>{children}</RecoveryHost>
    </>
  );
}

/**
 * Loads core recovery while the views mount. Editor hosts render behind a
 * DraftRecoveryGate, so they read recovered drafts only once loaded; all payloads
 * are workspace-local and backed up.
 */
function RecoveryHost({ children }: { children: ReactNode }) {
  const [recovery, setRecovery] = useState<{
    store: RecoveryStore | null;
    generation: number;
    ready: boolean;
  }>({ store: null, generation: 0, ready: false });
  // Why drafts are not protected, or null. The workspace band says so; editors
  // read it only to stop claiming their content is protected.
  const [failure, setFailureState] = useState<unknown>(null);
  const recoveryFailure = useRef<WorkspaceState>(null);
  const setFailure = useCallback((reason: unknown) => {
    setFailureState(reason);
    if (reason === null) {
      clearWorkspaceFailure(recoveryFailure.current);
      recoveryFailure.current = null;
      return;
    }
    // A workspace-level kind already raised the band through the bridge.
    const failed = toFailure(reason);
    recoveryFailure.current = isWorkspaceCode(failed.kind)
      ? failed.workspaceFailure
      : reportWorkspaceFailure("drafts_unprotected", failed.message);
  }, []);
  // A cutover action failed; shown beside its button.
  const [cutoverFailure, setCutoverFailure] = useState<unknown>(null);
  const [attempt, setAttempt] = useState(0);
  const { upgrade, known: upgradeKnown } = useWorkspaceUpgrade();
  const [initialStartupMode] = useState(() => startupMode());
  const startedInUpgrade =
    initialStartupMode === "upgrade" || initialStartupMode === "waiting";
  const effectiveUpgrade: WorkspaceUpgrade | null =
    upgrade ??
    (startedInUpgrade && !upgradeKnown
      ? {
          revision: 0,
          state:
            initialStartupMode === "waiting" ? "waiting" : "preparing_backup",
        }
      : null);
  const upgradeScreen = useUpgradeScreen(effectiveUpgrade, {
    immediate: startedInUpgrade,
  });
  // The failed upgrade Retry was pressed on; a new failure has a higher revision.
  const [retriedRevision, setRetriedRevision] = useState(-1);
  const [cutoverPending, setCutoverPending] = useState(false);
  useEffect(() => {
    let active = true;
    const startupFailure = getWorkspaceFailure();
    void (async () => {
      const makeStore = (loading: Promise<DraftRetention[]>): RecoveryStore =>
        recoveryStore(
          loading,
          (reason) => {
            if (active) setFailure(reason);
          },
          (restored, pending, previous) => {
            previous.retire();
            if (!active) return;
            setFailure(null);
            setCutoverPending(pending);
            setRecovery((current) => ({
              store: makeStore(Promise.resolve(restored)),
              generation: current.generation + 1,
              ready: true,
            }));
          },
        );
      // Both startup reads at once. Views mount meanwhile; editor hosts wait
      // at their DraftRecoveryGate, and early writes wait for the rows.
      const reads = Promise.all([
        draftRetention.list(),
        draftRetention.cutoverPending(),
      ]);
      const next = makeStore(reads.then(([rows]) => rows));
      setRecovery((current) => ({ ...current, store: next, ready: false }));
      const [, pending] = await reads;
      await next.loaded;
      const importLegacy = async (
        owner: string,
        payload: unknown,
        markdown: string[],
      ) => {
        if (next.has(owner)) {
          if (
            JSON.stringify(next.read(owner, z.unknown())) ===
            JSON.stringify(payload)
          )
            return;
          // Another profile may have distinct prose under the same old key.
          // Preserve it separately instead of replacing the primary core recovery.
          let profile = localStorage.getItem("ticketd:legacy-recovery-profile");
          if (!profile) {
            profile = crypto.randomUUID();
            localStorage.setItem("ticketd:legacy-recovery-profile", profile);
          }
          owner = `legacy:${profile}:${owner}`;
        }
        await next.put(owner, payload, markdown);
      };
      // Consume every legacy browser draft, including unopened tickets. Never release bytes
      // just because the originating desktop was closed during the format upgrade.
      for (const key of Object.keys(localStorage)) {
        const match = /^ticketd:(ticket|activity)-draft:(.+)$/.exec(key);
        if (!match) continue;
        const raw = localStorage.getItem(key);
        if (!raw) continue;
        let payload: unknown;
        try {
          payload = JSON.parse(raw);
        } catch {
          payload = { brief: raw, details: null, support: "" };
        }
        if (match[1] === "activity") {
          const old = z
            .object({
              brief: z.string().optional(),
              details: z.string().nullable().optional(),
              support: z.string().optional(),
            })
            .passthrough()
            .parse(typeof payload === "object" ? payload : { brief: raw });
          payload = {
            ...old,
            brief: old.brief ?? "",
            details:
              old.details ??
              localStorage.getItem(`ticketd:activity-details:${match[2]}`),
            support:
              old.support ||
              localStorage.getItem(`ticketd:activity-support:${match[2]}`) ||
              "",
          };
        }
        const fields = z
          .object({
            body: z.string().optional(),
            brief: z.string().optional(),
            details: z.string().nullable().optional(),
          })
          .passthrough()
          .parse(payload);
        const owner = `${match[1]}:${match[2]}`;
        await importLegacy(
          owner,
          payload,
          [fields.body ?? "", fields.brief ?? "", fields.details ?? ""].filter(
            Boolean,
          ),
        );
        localStorage.removeItem(key);
        if (match[1] === "activity") {
          localStorage.removeItem(`ticketd:activity-details:${match[2]}`);
          localStorage.removeItem(`ticketd:activity-support:${match[2]}`);
        }
      }
      // Older Activity releases stored details/support without a draft object.
      for (const key of Object.keys(localStorage)) {
        const match = /^ticketd:activity-(details|support|request):(.+)$/.exec(
          key,
        );
        if (!match) continue;
        const id = match[2];
        if (match[1] === "request") {
          const owner = `ticketd:activity-request:${id}`;
          await importLegacy(
            owner,
            JSON.parse(localStorage.getItem(key) ?? "null") as unknown,
            [],
          );
        } else {
          const owner = `activity:${id}`;
          if (localStorage.getItem(key) !== null) {
            const details = localStorage.getItem(
              `ticketd:activity-details:${id}`,
            );
            const support =
              localStorage.getItem(`ticketd:activity-support:${id}`) ?? "";
            await importLegacy(
              owner,
              { brief: "", details, support },
              details ? [details] : [],
            );
            localStorage.removeItem(`ticketd:activity-details:${id}`);
            localStorage.removeItem(`ticketd:activity-support:${id}`);
          }
        }
        localStorage.removeItem(key);
      }
      if (active) {
        setCutoverPending(pending);
        setRecovery((current) =>
          current.store === next ? { ...current, ready: true } : current,
        );
        setFailureState(null);
      }
      if (startupFailure) {
        // Opening recovery is a read. Verify write access separately before
        // retiring its stale band; a read-only workspace can still open.
        await countsClient.sidebar().then(
          () => {
            if (active) clearWorkspaceFailure(startupFailure);
          },
          () => {},
        );
      }
    })().catch((reason: unknown) => {
      // Before recovery is ready the recovery screen says it; there is no band yet.
      if (active) setFailureState(reason ?? new Error("Unknown failure"));
    });
    return () => {
      active = false;
    };
  }, [attempt, setFailure]);
  const retryOpen = () => {
    // A failed upgrade is remembered until Retry, so it is not repeated per read.
    setRetriedRevision(upgrade?.revision ?? -1);
    void invoke("retry_workspace_open")
      .catch(() => {})
      .then(() => {
        setFailureState(null);
        setAttempt((value) => value + 1);
      });
  };
  // An upgrade or backup failure has its own screen; it replaces the generic
  // one, which waits until the upgrade state is known so only one ever shows.
  if (
    effectiveUpgrade?.state === "failed" &&
    effectiveUpgrade.revision > retriedRevision
  )
    return (
      <LazyUpgradeScreen upgrade={effectiveUpgrade} onRetry={retryOpen} />
    );
  if (upgradeScreen.shown && effectiveUpgrade && isRunning(effectiveUpgrade))
    return (
      <LazyUpgradeScreen
        upgrade={effectiveUpgrade}
        leaving={upgradeScreen.leaving}
        onRetry={retryOpen}
      />
    );
  // Until the screen shows (300 ms), the window is its themed canvas: not the app, which
  // would only be replaced. A finished upgrade that never showed goes straight to the app.
  if (
    effectiveUpgrade &&
    isRunning(effectiveUpgrade) &&
    effectiveUpgrade.state !== "done"
  )
    return null;
  if (!recovery.ready && failure !== null && upgradeKnown)
    return <LazyRecoveryScreen reason={failure} onRetry={retryOpen} />;
  // The legacy-draft review is workspace-level and lasting, so it takes the
  // workspace band's anatomy at the top of the content panel (see
  // useDraftRecoveryNotices): one 40px line, never a card that pushes the
  // panes. A failure to protect drafts is not shown here: the workspace band
  // reports it once for the whole window.
  const failed =
    cutoverFailure !== null &&
    describeFailure(cutoverFailure, "finish the draft review");
  const noticeMessage = failed
    ? `${failed.title}. Files stay protected.`
    : "Files stay protected until every desktop profile has imported its legacy drafts.";
  const notices = cutoverPending && (
    <CutoverNotice
      failed={failed}
      noticeMessage={noticeMessage}
      onComplete={() => {
        setCutoverFailure(null);
        void draftRetention
          .completeCutover()
          .then(() => setCutoverPending(false))
          .catch((reason: unknown) => setCutoverFailure(reason));
      }}
    />
  );
  return (
    <>
      <GenerationContext.Provider value={recovery.generation}>
        <ErrorContext.Provider
          value={failure === null ? "" : toFailure(failure).message}
        >
          <Context.Provider value={recovery.store ?? notYetStarted}>
            <ReadyContext.Provider value={recovery.ready}>
              <NoticesContext.Provider value={notices}>
                {children}
              </NoticesContext.Provider>
            </ReadyContext.Provider>
          </Context.Provider>
        </ErrorContext.Provider>
      </GenerationContext.Provider>
    </>
  );
}

function CutoverNotice({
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
