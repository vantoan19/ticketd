import {
  Fragment,
  type ReactNode,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { Input } from "@/components/ui/input";
import { Field, FieldLabel } from "@/components/ui/field";
import {
  AlignLeft,
  CircleDot,
  Link,
  RefreshCw,
  UserRound,
} from "@/features/settings/icons";
import { CommandBlock } from "@/components/ui/command-block";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert, FailureDetails } from "@/components/ui/failure-alert";
import {
  describeFailure,
  describeSourceRefreshFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { StatusDot, type StatusDotTone } from "@/components/ui/status-dot";
import { StatusLabel } from "@/components/ui/status-label";
import { SourceIcon } from "./SourceIcon";
import { SettingsDrillIn } from "@/features/settings/layout/SettingsDrillIn";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import {
  SettingsList,
  SettingsListFooter,
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { useSourceActivity } from "@/features/tickets/source-activity";
import { useSourceConnectionRefresh } from "@/features/tickets/useSourceConnectionRefresh";
import { ago } from "@/features/tickets/ticket-source";
import {
  SchemaForm,
  type LoadOptions,
} from "@/features/settings/sources/SchemaForm";
import {
  activeFields,
  configFromDraft,
  configKey,
  draftFromConfig,
  type Draft,
} from "@/features/settings/sources/config-values";
import { SourceRepositoryRoutes } from "@/features/settings/sources/SourceRepositoryRoutes";
import {
  afterSourceWrite,
  isExtensionLatched,
  SIGNED_OUT,
  sourceItems,
  sourceName,
  withArticle,
} from "@/features/settings/sources/source-rows";
import { SourcePreview } from "@/features/settings/sources/SourcePreview";
import { useNow } from "@/lib/use-now";
import { formatDateTime, pauseDeadline } from "@/lib/format";
import {
  sourcesClient,
  toSourceFailure,
  type DiscoveryPreview,
  type PluginSignInChoice,
  type SavedSource,
  type SourceEntry,
  SourceFailure,
  type SummaryPart,
} from "@/lib/api/sources";

type Busy = "previewing" | "saving" | "credentials" | null;

/** What each command did not do, for its failure title. */
const STEP = {
  saving: "save the configuration",
  credentials: "load the saved connection",
} as const;

/**
 * The account check, apart from the saved rules (set SR-01): signed in as
 * someone, not signed in, or the check itself failed. Read when the page is
 * first shown and again on Check connection.
 */
type Account =
  | { status: "checking" }
  | { status: "signed_in"; account: string }
  | { status: "signed_out"; failure: FailureDescription }
  | { status: "settings"; key: string; failure: SourceFailure }
  | { status: "failed"; failure: FailureDescription };

const NO_SECRETS: readonly string[] = [];
const SESSION_NOTICE =
  "The system keyring is unavailable. These credentials last until ticketd closes.";

function CredentialDialog({
  entry,
  saved,
  onClose,
  onSaved,
}: {
  entry: SourceEntry;
  saved: SavedSource & { id: string };
  onClose: () => void;
  onSaved: (saved: SavedSource) => void;
}) {
  const fields = entry.source.schema.fields;
  const [draft, setDraft] = useState(() =>
    draftFromConfig(fields, saved.config),
  );
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<SourceFailure | null>(null);
  const stored = saved.secret_fields ?? NO_SECRETS;
  const visible = activeFields(fields, draft, stored);
  const config = configFromDraft(fields, draft, stored);
  const credentials = Object.fromEntries(
    visible
      .filter(
        (field) => field.type === "secret" && Object.hasOwn(config, field.key),
      )
      .map((field) => [field.key, config[field.key]]),
  );
  const errors = new Map<string, string[]>();
  const formErrors: string[] = [];
  for (const { field, message } of failure?.fields ?? []) {
    if (
      field &&
      visible.some(
        (setting) => setting.key === field && setting.type === "secret",
      )
    ) {
      errors.set(field, [...(errors.get(field) ?? []), message]);
    } else {
      formErrors.push(field ? `${field} ${message}` : message);
    }
  }
  async function save() {
    setBusy(true);
    setFailure(null);
    try {
      onSaved(
        await sourcesClient.signIn(
          saved.id,
          credentials,
          saved.provider,
          entry.connection_revision,
          entry.plugin_approval_revision ?? entry.extension?.approval_revision,
        ),
      );
    } catch (reason) {
      setFailure(toSourceFailure(reason));
    } finally {
      setBusy(false);
    }
  }
  return (
    <DialogShell
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title="Re-enter credentials"
      description={`Update the credentials for ${saved.name ?? entry.source.name}.`}
      primaryLabel={busy ? "Saving…" : "Save credentials"}
      blockedReason={
        busy
          ? "Checking credentials…"
          : Object.keys(credentials).length === 0
            ? "Enter a credential to save."
            : null
      }
      onSubmit={() => void save()}
      busy={busy}
      error={failure && failure.fields.length === 0 ? failure.message : null}
    >
      <SchemaForm
        fields={fields}
        presentation={entry.source.presentation?.fields}
        draft={draft}
        storedSecrets={stored}
        secretsOnly
        errors={Object.fromEntries(errors)}
        formErrors={formErrors}
        disabled={busy}
        loadOptions={async () => []}
        onChange={(field, value) => {
          setDraft((current) => ({ ...current, [field]: value }));
          setFailure(null);
        }}
      />
    </DialogShell>
  );
}

/**
 * What to do when the credential is missing or refused. Not signed in needs a
 * sign-in, not "connecting again", and the way to it is named.
 */
function signInStep(source: SourceEntry["source"]) {
  return (
    source.presentation?.sign_in.desktop_instruction ??
    `Sign in to ${source.name} on this computer, then choose Check connection.`
  );
}

function Readback({ parts }: { parts: SummaryPart[] }) {
  return (
    <SettingsListFooter>
      <span className="source-readback" data-testid="source-readback">
        <AlignLeft size={16} aria-hidden="true" />
        <span>
          {parts.map(({ text, emphasis }, index) => (
            <Fragment key={index}>
              {emphasis ? <strong>{text}</strong> : text}
            </Fragment>
          ))}
        </span>
      </span>
    </SettingsListFooter>
  );
}

/**
 * One available source as a Settings page: connection check, schema-driven
 * rules, preview and sync. Save, Discard and Preview sit in a save bar that
 * sticks to the bottom of the panel, with the short state in the panel bar.
 */
export function SourceCard({
  entry,
  hidden = false,
  adding,
  initialRepository,
  onBack,
  onCreated,
  missingProgramRecovery,
  onProjectLinked,
  manage,
  tag,
}: {
  entry: SourceEntry;
  /** A tag beside the name that says what kind of source this is (Custom). */
  tag?: ReactNode;
  /** What a saved connection offers about itself, after Sync: rename and remove. */
  manage?: ReactNode;
  /** Returns to the Ticket sources list (Back and Escape). Adding uses its own `onCancel`. */
  onBack?: () => void;
  /** Called after an unsaved entry creates its first connection via explicit add. */
  onCreated?: (source: SavedSource) => void;
  /** Recovery controls shown while the program behind this draft is missing. */
  missingProgramRecovery?: ReactNode;
  adding?: {
    id: string;
    onAdded: (source: SavedSource) => void;
    onCancel: () => void;
  };
  /** Keeps the page mounted but out of sight, so its draft and preview survive. */
  hidden?: boolean;
  /** The repository that opened first-time source setup. */
  initialRepository?: string;
  onProjectLinked?: (projectId: string, connection: string) => void;
}) {
  const now = useNow();
  const { source } = entry;
  const { presentation, provider } = source;
  const items = sourceItems(source);
  const programMissing = missingProgramRecovery !== undefined;
  const approvalRevision =
    entry.plugin_approval_revision ?? entry.extension?.approval_revision;
  // The card retains its saved configuration across catalog refreshes. Keep
  // the corresponding approval and connection revisions with that snapshot.
  const [savedEntry, setSavedEntry] = useState(entry);
  const saved = savedEntry.saved;
  const [name, setName] = useState(source.name);
  const firstConnectionId = !saved ? entry.next_id : undefined;
  const connectionId = adding?.id ?? saved?.id;
  const publishes = source.capabilities.includes("publish");
  const syncedFields = source.capabilities.includes("comments")
    ? "title, description, state and comments"
    : "title, description and state";
  const schedule = useSourceActivity();
  const health = schedule.sources.find((item) =>
    connectionId
      ? item.connection_id === connectionId
      : item.provider === provider,
  );
  const verifiedCredential = connectionId
    ? schedule.verifiedCredentials?.get(connectionId)
    : undefined;
  const staleAuthentication =
    verifiedCredential && SIGNED_OUT.includes(health?.error?.code ?? "");
  const healthCheckFailed =
    verifiedCredential &&
    (schedule.healthReadFailure ?? 0) >= verifiedCredential.read;
  const lastRefreshed = health?.last_refreshed_at;
  const syncing =
    health === undefined ||
    health.health === "synced" ||
    health.health === "waiting";
  const fields = source.schema.fields;
  const [draft, setDraft] = useState<Draft>(() =>
    draftFromConfig(
      fields,
      entry.saved?.config ??
        (initialRepository ? { repositories: [initialRepository] } : undefined),
    ),
  );
  // A replacement may reuse a field key for plain text. Reconcile before
  // rendering or issuing any requests, retaining only compatible public values.
  const [draftFields, setDraftFields] = useState(fields);
  if (
    draftFields.length !== fields.length ||
    fields.some(
      ({ key, type }, index) =>
        draftFields[index]?.key !== key || draftFields[index]?.type !== type,
    )
  ) {
    const retained = { ...draft };
    for (const { key, type } of draftFields) {
      if (type === "secret") delete retained[key];
    }
    setDraftFields(fields);
    setDraft(draftFromConfig(fields, retained));
  }
  const [busy, setBusy] = useState<Busy>(null);
  const [failure, setFailure] = useState<SourceFailure | null>(null);
  const [failedStep, setFailedStep] = useState<Exclude<Busy, null>>("saving");
  // A retained draft may outlive the program that checked the account.
  const [accountCheck, recordCheck] = useState<{
    revision: string | undefined;
    result: Account;
  } | null>(null);
  const accountChanged =
    accountCheck !== null && accountCheck.revision !== approvalRevision;
  const account =
    programMissing || accountChanged ? null : (accountCheck?.result ?? null);
  function setAccount(result: Account) {
    recordCheck({ revision: approvalRevision, result });
  }
  // Freeze the whole connection while the dialog is open.
  const [signIn, setSignIn] = useState<SourceEntry | null>(null);
  if (hidden && signIn) setSignIn(null);
  const checks = useRef(0);
  const [previewed, setPreviewed] = useState<{
    key: string;
    approvalRevision: string | undefined;
    preview: DiscoveryPreview;
  } | null>(null);
  const [notice, setNotice] = useState("");
  // A stale response must not overwrite a newer draft's outcome.
  const latest = useRef(0);
  useEffect(
    () => () => {
      latest.current += 1;
    },
    [],
  );

  const [pluginChoice, setPluginChoice] = useState<PluginSignInChoice | null>(
    null,
  );
  const [sharedSignIn, setSharedSignIn] = useState<PluginSignInChoice | null>(
    null,
  );
  const [pluginChoiceFailure, setPluginChoiceFailure] =
    useState<FailureDescription | null>(null);
  const [pluginChoiceAttempt, setPluginChoiceAttempt] = useState(0);
  const pluginApproval = entry.plugin_approval_revision;
  useEffect(() => {
    if (hidden || programMissing || saved || !pluginApproval) return;
    let current = true;
    void sourcesClient.pluginSignIn(provider, pluginApproval).then(
      (choice) => {
        if (!current) return;
        setPluginChoice(choice);
        setPluginChoiceFailure(null);
      },
      (reason: unknown) => {
        if (current)
          setPluginChoiceFailure(
            describeFailure(reason, "load the saved plugin sign-in"),
          );
      },
    );
    return () => {
      current = false;
    };
  }, [
    hidden,
    pluginApproval,
    pluginChoiceAttempt,
    programMissing,
    provider,
    saved,
  ]);

  const storedSecrets =
    sharedSignIn?.secret_fields ?? saved?.secret_fields ?? NO_SECRETS;
  const config = useMemo(
    () => configFromDraft(fields, draft, storedSecrets),
    [fields, draft, storedSecrets],
  );
  const key = sharedSignIn
    ? `${configKey(config)}@${sharedSignIn.revision}`
    : configKey(config);
  const publicConfig = useMemo(
    () =>
      Object.fromEntries(
        Object.entries(config).filter(
          ([key]) =>
            !fields.some(
              (field) => field.key === key && field.type === "secret",
            ),
        ),
      ),
    [config, fields],
  );
  const publicKey = configKey(publicConfig);
  const [readback, setReadback] = useState<{
    key: string;
    parts: SummaryPart[];
  } | null>(null);
  useEffect(() => {
    if (hidden || programMissing) return;
    let current = true;
    void sourcesClient
      .configurationSummary(provider, publicConfig, approvalRevision)
      .then(
        (parts) => {
          if (current) setReadback({ key: publicKey, parts });
        },
        () => {
          if (current) setReadback(null);
        },
      );
    return () => {
      current = false;
    };
  }, [
    publicConfig,
    hidden,
    programMissing,
    publicKey,
    provider,
    approvalRevision,
  ]);
  const dirty =
    saved === null
      ? Object.keys(config).length > 0
      : key !== configKey(saved.config);
  const preview =
    !programMissing &&
    previewed?.key === key &&
    previewed.approvalRevision === approvalRevision
      ? previewed.preview
      : null;
  const stale = previewed !== null && preview === null;
  const working = busy !== null;
  const targetField = presentation?.target;
  const target = targetField ? config[targetField.field] : undefined;
  const formFields = sharedSignIn
    ? fields.filter(
        (field) =>
          !Object.hasOwn(sharedSignIn.settings, field.key) &&
          !sharedSignIn.secret_fields.includes(field.key),
      )
    : fields;
  const visible = activeFields(formFields, draft, storedSecrets);
  const hasTarget =
    !visible.some((field) => field.key === targetField?.field) ||
    ((Array.isArray(target) || typeof target === "string") &&
      target.length > 0);
  const canPreview = !programMissing && !working && hasTarget;
  const canSave =
    preview !== null &&
    !working &&
    (dirty || saved === null) &&
    (!adding || name.trim().length > 0);
  const settingsProblem =
    account?.status === "settings" && account.key === key
      ? account.failure
      : null;
  const fieldErrors = new Map<string, string[]>();
  const formErrors: string[] = [];
  for (const { field, message } of (failure ?? settingsProblem)?.fields ?? []) {
    const visibleField =
      field && visible.find((setting) => setting.key === field);
    if (visibleField && visibleField.type !== "link") {
      fieldErrors.set(visibleField.key, [
        ...(fieldErrors.get(visibleField.key) ?? []),
        message,
      ]);
    } else {
      formErrors.push(field ? `${field} ${message}` : message);
    }
  }

  const loadOptions: LoadOptions = (field, query) =>
    programMissing
      ? Promise.resolve([])
      : sourcesClient.options(
          source.provider,
          field,
          query,
          config,
          sharedSignIn ? undefined : connectionId,
          approvalRevision,
          sharedSignIn?.revision,
        );

  function choosePluginSignIn(choice: PluginSignInChoice | null) {
    setSharedSignIn(choice);
    setDraft(draftFromConfig(fields, choice?.settings));
    setPreviewed(null);
    setFailure(null);
    setNotice("");
    checks.current += 1;
    if (choice) setAccount({ status: "signed_in", account: choice.account });
    else recordCheck(null);
  }

  function edit(fieldKey: string, value: string | string[]) {
    setDraft((current) => ({ ...current, [fieldKey]: value }));
    setNotice("");
    setFailure(null);
  }

  async function run<T>(
    kind: Exclude<Busy, null>,
    work: () => Promise<T>,
    done: (value: T) => void,
  ) {
    const request = ++latest.current;
    setBusy(kind);
    setFailure(null);
    setNotice("");
    try {
      const value = await work();
      if (request === latest.current) done(value);
    } catch (reason) {
      if (request === latest.current) {
        const problem = toSourceFailure(reason);
        setFailedStep(kind);
        setFailure(problem);
        if (problem.code === "extension_approval_retired" && approvalRevision) {
          setPreviewed(null);
          schedule.readCatalog?.();
        }
      }
    } finally {
      if (request === latest.current) setBusy(null);
    }
  }

  function openCredentials() {
    if (!saved?.id) return;
    const matchesSaved = (candidate: SourceEntry) =>
      candidate.source.provider === saved.provider &&
      candidate.saved?.id === saved.id &&
      candidate.saved?.provider === saved.provider &&
      candidate.saved.account === saved.account &&
      candidate.saved.saved_at === saved.saved_at &&
      configKey(candidate.saved.config) === configKey(saved.config);
    const displayed = matchesSaved(entry) ? entry : savedEntry;
    if (savedEntry.connection_revision && displayed.connection_revision) {
      setSignIn(displayed);
      return;
    }
    // Writes rotate the revision but return only the saved settings. The
    // shared catalog can still contain the pre-write revision, even when the
    // public configuration is unchanged after replacing a key.
    void run(
      "credentials",
      async () => {
        const matches = (await sourcesClient.list()).filter(
          (item) => item.saved?.id === saved.id,
        );
        const current = matches[0];
        if (
          matches.length !== 1 ||
          !current?.connection_revision ||
          current.unavailable ||
          (current.plugin_approval_revision ??
            current.extension?.approval_revision) !==
            (displayed.plugin_approval_revision ??
              displayed.extension?.approval_revision) ||
          !matchesSaved(current)
        ) {
          throw new SourceFailure(
            "conflict",
            "The saved connection changed. Load it again.",
          );
        }
        return current;
      },
      setSignIn,
    );
  }

  async function checkAccount() {
    if (programMissing) return;
    const request = ++checks.current;
    setAccount({ status: "checking" });
    let next: Account;
    try {
      const info = await sourcesClient.checkConnection(
        source.provider,
        config,
        sharedSignIn ? undefined : connectionId,
        approvalRevision,
        sharedSignIn?.revision,
      );
      next = { status: "signed_in", account: info.account };
    } catch (reason) {
      const sourceFailure = toSourceFailure(reason);
      if (sourceFailure.code === "invalid_configuration") {
        next = { status: "settings", key, failure: sourceFailure };
      } else {
        const failure = describeFailure(
          sourceFailure,
          `check your ${source.name} account`,
        );
        next = SIGNED_OUT.includes(failure.code)
          ? { status: "signed_out", failure }
          : { status: "failed", failure };
      }
    }
    if (request === checks.current) setAccount(next);
  }
  // Once, the first time the page is shown; Check connection asks again.
  const firstCheck = useEffectEvent(() => void checkAccount());
  const checked = useRef(false);
  useEffect(() => {
    if (hidden || programMissing || checked.current) return;
    checked.current = true;
    firstCheck();
  }, [hidden, programMissing]);
  const standaloneRefresh = useSourceConnectionRefresh(
    schedule.sources,
    schedule.readHealth ?? (() => {}),
    false,
  );
  const refreshes = schedule.connectionRefreshes ?? standaloneRefresh;
  const activeSync = connectionId
    ? refreshes.active.get(connectionId)
    : undefined;
  const runningSync = connectionId
    ? refreshes.running[connectionId]
    : undefined;
  const outcome = connectionId
    ? refreshes.outcomes.get(connectionId)
    : undefined;
  const syncFailure = outcome?.error
    ? describeSourceRefreshFailure(outcome.error, "sync this connection")
    : null;
  const syncRequestedHere = useRef(false);
  const syncAction = useRef<HTMLButtonElement>(null);
  const syncFailureRow = useRef<HTMLDivElement>(null);
  const saveBarRef = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    // The popup shares these outcomes. Only reveal a result requested on this
    // page, while the person is still looking at the Sync action.
    if (hidden) syncRequestedHere.current = false;
    if (!syncRequestedHere.current || activeSync) return;
    syncRequestedHere.current = false;
    const row = syncFailureRow.current;
    if (!row || !syncAction.current || !saveBarRef.current) return;
    const action = syncAction.current.getBoundingClientRect();
    const bottom = saveBarRef.current.getBoundingClientRect().top;
    if (
      action.bottom > 0 &&
      action.top < bottom &&
      row.getBoundingClientRect().bottom > bottom
    )
      row.scrollIntoView({ block: "center" });
  }, [hidden, activeSync, outcome, refreshes.active]);
  const programPaused =
    !!connectionId &&
    (schedule.pausedProgramConnections?.includes(connectionId) ||
      (!!entry.plugin_name &&
        outcome?.error?.code === "extension_crash_limit"));
  const retry =
    programPaused ||
    (!entry.plugin_name &&
      isExtensionLatched(outcome?.error?.code ?? health?.error?.code));
  const syncLabel = programPaused ? "Try again" : retry ? "Retry" : "Sync now";
  const progress =
    runningSync === undefined ? activeSync?.progress : runningSync;
  const progressLabel = progress
    ? progress.total == null
      ? String(progress.completed)
      : `${progress.completed} of ${progress.total}`
    : "";
  const refreshing = connectionId
    ? runningSync !== undefined || !!activeSync
    : schedule.refreshing;
  const pauseTime =
    saved &&
    !refreshing &&
    !entry.unavailable &&
    account?.status !== "signed_out" &&
    health?.health === "delayed"
      ? pauseDeadline(health.retry_after, now)
      : null;
  const previewMatches = () => {
    if (!canPreview) return;
    void run(
      "previewing",
      () =>
        sourcesClient.preview(
          source.provider,
          config,
          sharedSignIn ? undefined : connectionId,
          approvalRevision,
          sharedSignIn?.revision,
        ),
      (result) => {
        setPreviewed({ key, approvalRevision, preview: result });
        // The preview ran as this account: that answers the check too.
        checks.current += 1;
        setAccount({ status: "signed_in", account: result.account });
      },
    );
  };
  const save = () => {
    if (!canSave) return;
    void run(
      "saving",
      () =>
        adding
          ? sourcesClient.add(
              source.provider,
              adding.id,
              name,
              config,
              approvalRevision,
              sharedSignIn?.revision,
            )
          : firstConnectionId
            ? sourcesClient.add(
                source.provider,
                firstConnectionId,
                source.name,
                config,
                approvalRevision,
                sharedSignIn?.revision,
              )
            : sourcesClient.save(
                source.provider,
                config,
                connectionId,
                approvalRevision,
              ),
      (outcome) => {
        setSavedEntry(afterSourceWrite(entry, outcome.source));
        setSharedSignIn(null);
        if (adding) adding.onAdded(outcome.source);
        else if (firstConnectionId) onCreated?.(outcome.source);
        setDraft(draftFromConfig(fields, outcome.source.config));
        setPreviewed({
          key: configKey(outcome.source.config),
          approvalRevision,
          preview: outcome.preview,
        });
        setNotice(
          `Saved. Matching ${items.many} are imported on the next sync, then kept up to date automatically.`,
        );
      },
    );
  };

  const status =
    saved === null ? (dirty ? "unsaved" : "none") : dirty ? "unsaved" : "saved";
  // The saved configuration is only shown as healthy while the source syncs.
  const savedTone: StatusDotTone = saved && syncing ? "positive" : "neutral";
  const ready = preview !== null && status === "unsaved";
  // The rules' state is said twice only: short in the panel bar, in full in
  // the save bar (set SR-02).
  const short = ready
    ? { tone: "positive" as const, text: "Ready to save" }
    : status === "unsaved"
      ? { tone: "attention" as const, text: "Unsaved changes" }
      : status === "saved"
        ? { tone: savedTone, text: "Saved configuration" }
        : { tone: "neutral" as const, text: "Not configured" };
  // The save bar already says to preview first; the form only explains the rest.
  const hint =
    preview || working || programMissing
      ? null
      : saved && !dirty
        ? "These rules are the saved configuration."
        : stale
          ? previewed.approvalRevision === approvalRevision
            ? "The rules changed. Preview matches again before saving."
            : "The program changed. Preview matches again before saving."
          : null;
  const barText = programMissing
    ? "The program is missing. This draft is still available."
    : notice
      ? notice
      : ready
        ? `Preview is current. Saving turns discovery on; matching ${items.many} are imported on the next sync.`
        : status === "unsaved"
          ? `Unsaved changes. Preview the matching ${items.many} before saving.`
          : status === "saved"
            ? `These rules are saved. Matching ${items.many} are kept up to date automatically.`
            : `Not configured. ${targetField?.add ?? "Enter discovery rules"}, then preview the matching ${items.many}.`;
  // A failure that is not about one field is said where the next step is: the
  // save bar. Field problems stay under their fields (set SR-05).
  const barFailure =
    failure && failure.fields.length === 0
      ? describeFailure(
          failure,
          failedStep === "previewing"
            ? `preview matching ${items.many}`
            : STEP[failedStep],
        )
      : null;

  const discard = () => {
    latest.current += 1;
    setDraft(draftFromConfig(fields, saved?.config));
    setPreviewed(null);
    setFailure(null);
    setNotice("");
  };

  const saveBar = (
    <div
      ref={saveBarRef}
      className="source-save-bar"
      role="region"
      aria-label="Save changes"
    >
      {barFailure ? (
        <div className="source-save-message" role="alert">
          <StatusLabel tone="attention" size="caption">
            {barFailure.title}
          </StatusLabel>
          <span>{barFailure.sentence}</span>
          <FailureDetails small details={barFailure.details} />
        </div>
      ) : (
        <p className="source-save-message" role="status">
          <StatusDot tone={short.tone} />
          {barText}
        </p>
      )}
      {adding ? (
        <Button
          variant="ghost"
          size="sm"
          disabled={working}
          onClick={adding.onCancel}
        >
          Cancel
        </Button>
      ) : (
        <Button
          variant="ghost"
          size="sm"
          disabled={working || !dirty}
          onClick={discard}
        >
          Discard changes
        </Button>
      )}
      {!preview && (
        <Button
          variant="outline"
          size="sm"
          disabled={!canPreview}
          onClick={previewMatches}
        >
          {busy === "previewing" ? "Previewing…" : "Preview matches"}
        </Button>
      )}
      <Button size="sm" disabled={!canSave} onClick={save}>
        {busy === "saving" ? "Saving…" : adding ? "Add connection" : "Save"}
      </Button>
    </div>
  );

  const signedIn =
    account?.status === "signed_in"
      ? account.account
      : account === null || account.status === "checking"
        ? verifiedCredential?.account
        : null;
  const credentialRecovery =
    saved?.id &&
    activeFields(
      fields,
      draftFromConfig(fields, saved.config),
      storedSecrets,
    ).some((field) => field.type === "secret") &&
    (account?.status === "signed_out" ||
      (!staleAuthentication && SIGNED_OUT.includes(health?.error?.code ?? "")));
  const accountLabel =
    programMissing || accountChanged ? (
      <StatusLabel tone="neutral">
        {programMissing ? "Source unavailable" : "Check needed"}
      </StatusLabel>
    ) : credentialRecovery ? (
      <StatusLabel tone="attention">Needs sign-in</StatusLabel>
    ) : signedIn ? (
      <StatusLabel tone="positive">Signed in as {signedIn}</StatusLabel>
    ) : account === null || account.status === "checking" ? (
      <span className="source-checking">
        Checking your {source.name} account…
      </span>
    ) : account.status === "signed_out" ? (
      <StatusLabel tone="attention">Not signed in to {source.name}</StatusLabel>
    ) : account.status === "settings" ? (
      <StatusLabel tone={settingsProblem ? "attention" : "neutral"}>
        {settingsProblem
          ? "Connection settings need attention"
          : "Check needed"}
      </StatusLabel>
    ) : (
      <StatusLabel tone="attention">
        Couldn't check your {source.name} account
      </StatusLabel>
    );
  const accountFailure =
    account?.status === "signed_out" || account?.status === "failed"
      ? account.failure
      : null;
  // Missing credentials are one fact told once, on the account row, with the
  // way to fix it. The sync health row repeats it only when the account has
  // not been found signed out itself.
  const needsSignIn = (code: string) =>
    code === "unauthenticated" || code === "not_signed_in";
  const accountSentence = credentialRecovery
    ? "Re-enter the credentials for this connection."
    : account?.status === "settings"
      ? settingsProblem
        ? "Update the settings below, then check again."
        : "Check the updated settings to verify the connection."
      : accountFailure && needsSignIn(accountFailure.code)
        ? signInStep(source)
        : accountFailure?.sentence;
  const healthSentence = health?.error
    ? needsSignIn(health.error.code)
      ? signInStep(source)
      : describeFailure(
          { code: health.error.code, message: health.error.message },
          `sync ${source.name}`,
        ).sentence
    : undefined;
  const healthRepeatsAccount =
    (credentialRecovery || account?.status === "signed_out") &&
    !!health?.error &&
    SIGNED_OUT.includes(health.error.code);

  return (
    <SettingsDrillIn
      parent="ticket-sources"
      onBack={adding ? adding.onCancel : (onBack ?? (() => {}))}
      label={adding ? `Add ${source.name} connection` : sourceName(entry)}
      icon={CircleDot}
      iconContent={<SourceIcon svg={presentation?.icon_svg} />}
      titleAccessory={
        entry.development ? (
          <Badge variant="experimental">Development</Badge>
        ) : (
          tag
        )
      }
      lede={
        entry.plugin_name
          ? `From ${entry.plugin_name}. Bring matching ${items.many} into this workspace as tickets.`
          : `Bring matching ${source.name} issues into this workspace. Their ${syncedFields} sync inward; ${source.name} stays the place to edit them.`
      }
      endSlot={
        <StatusLabel tone={short.tone} size="caption">
          {short.text}
        </StatusLabel>
      }
      footer={saveBar}
      hidden={hidden}
    >
      <SettingsSection
        title="Connection"
        actions={
          !programMissing && (
            <Button
              variant="outline"
              size="sm"
              disabled={account?.status === "checking"}
              onClick={() => void checkAccount()}
            >
              {account?.status === "checking"
                ? "Checking…"
                : "Check connection"}
            </Button>
          )
        }
      >
        <SettingsList>
          {programMissing && (
            <SettingsRow variant="stacked">
              {missingProgramRecovery}
            </SettingsRow>
          )}
          {adding && (
            <SettingsRow variant="stacked">
              <Field>
                <FieldLabel htmlFor="source-connection-name">
                  Connection name
                </FieldLabel>
                <Input
                  id="source-connection-name"
                  maxLength={100}
                  value={name}
                  disabled={working || programMissing}
                  onChange={(event) => setName(event.target.value)}
                />
              </Field>
            </SettingsRow>
          )}
          {/* Two facts, two rows: whether this workspace is connected (saved
              rules, as the ticket menu means it), and whose account the
              check reached (set SR-01). */}
          <SettingsRow
            leading={
              <SettingsRowTile>
                <Link />
              </SettingsRowTile>
            }
            title={
              <StatusLabel tone={savedTone}>
                {saved
                  ? `${account?.status === "signed_out" ? "Saved for" : "Connected as"} ${saved.account}`
                  : "Not connected"}
              </StatusLabel>
            }
            description={
              saved
                ? publishes
                  ? `Routine sync only reads; ticketd writes to ${source.name} only when you publish a ticket.`
                  : `Routine sync only reads from ${source.name}.`
                : publishes
                  ? `Save discovery rules below to connect this workspace. Until then tickets can't be published to ${source.name}.`
                  : "Save discovery rules below to connect this workspace."
            }
          />
          {!!presentation?.hosts?.length && (
            <SettingsRow
              title="Declared hosts"
              description={presentation.hosts.join(", ")}
            />
          )}
          <SettingsRow
            leading={
              <SettingsRowTile>
                <UserRound />
              </SettingsRowTile>
            }
            title={<span role="status">{accountLabel}</span>}
            description={
              accountSentence
                ? accountSentence
                : signedIn
                  ? `ticketd uses your own ${source.name} permissions.`
                  : `ticketd uses your own ${source.name} sign-in and permissions.`
            }
            trailing={
              credentialRecovery ? (
                <Button
                  size="sm"
                  variant="outline"
                  disabled={working}
                  onClick={openCredentials}
                >
                  Re-enter credentials
                </Button>
              ) : accountFailure?.details ? (
                <FailureDetails small details={accountFailure.details} />
              ) : undefined
            }
          />
          {!!saved?.session_secret_fields?.length && (
            <SettingsRow
              description={<span role="status">{SESSION_NOTICE}</span>}
            />
          )}
          {saved &&
            health &&
            !syncing &&
            !healthRepeatsAccount &&
            !staleAuthentication && (
              <SettingsRow
                title={
                  <StatusLabel tone="attention">
                    <span data-health={health.health}>
                      {health.health === "unavailable"
                        ? `${source.name} is unavailable`
                        : health.health === "delayed"
                          ? `${source.name} sync is delayed`
                          : `${source.name} is partly synced`}
                    </span>
                  </StatusLabel>
                }
                description={
                  pauseTime
                    ? `${healthSentence ? `${healthSentence.replace(/ Wait a moment\.$/, "")} ` : ""}Automatic sync is paused until ${pauseTime}.`
                    : healthSentence
                }
                trailing={
                  health.error && (
                    <FailureDetails small details={health.error.message} />
                  )
                }
              />
            )}
        </SettingsList>
      </SettingsSection>
      <SettingsSection
        title="Discovery"
        caption={`Choose the open ${items.many} to discover. Matching ${items.many} are imported as tickets on the next sync. Nothing is changed in ${source.name}.`}
      >
        <SettingsList>
          <SettingsRow variant="stacked">
            {!saved && pluginApproval && pluginChoiceFailure && (
              <FailureAlert
                size="compact"
                failure={pluginChoiceFailure}
                onRetry={() =>
                  setPluginChoiceAttempt((previous) => previous + 1)
                }
              />
            )}
            {!saved && pluginChoice && (
              <div className="flex flex-wrap items-center gap-2">
                <p className="text-muted-foreground">
                  {sharedSignIn
                    ? `Using ${sharedSignIn.account} from Plugins.`
                    : `Use ${pluginChoice.account} from Plugins or enter a sign-in below.`}
                </p>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={working}
                  onClick={() =>
                    choosePluginSignIn(sharedSignIn ? null : pluginChoice)
                  }
                >
                  {sharedSignIn ? "Enter a new sign-in" : "Use this sign-in"}
                </Button>
              </div>
            )}
            <SchemaForm
              fields={formFields}
              presentation={presentation?.fields}
              targetField={targetField?.field}
              draft={draft}
              storedSecrets={storedSecrets}
              errors={Object.fromEntries(fieldErrors)}
              formErrors={formErrors}
              disabled={working || programMissing}
              loadOptions={loadOptions}
              onChange={edit}
            />
            {hint && <p className="source-form-note">{hint}</p>}
            {saved && status === "unsaved" && (
              <p className="source-form-note">
                The saved configuration from {formatDateTime(saved.saved_at)}{" "}
                still applies until you save.
              </p>
            )}
          </SettingsRow>
          {readback?.key === publicKey && readback.parts.length > 0 && (
            <Readback parts={readback.parts} />
          )}
          {preview && (
            <SourcePreview
              preview={preview}
              items={items}
              discoveryNote={presentation?.discovery_note}
              refresh={() => void previewMatches()}
              busy={working}
            />
          )}
        </SettingsList>
      </SettingsSection>
      {signIn?.saved?.id && (
        <CredentialDialog
          entry={signIn}
          saved={{ ...signIn.saved, id: signIn.saved.id }}
          onClose={() => setSignIn(null)}
          onSaved={(updated) => {
            setSignIn(null);
            setSavedEntry(afterSourceWrite(signIn, updated));
            checks.current += 1;
            setAccount({ status: "signed_in", account: updated.account });
            if (updated.id)
              schedule.readHealth?.({
                connection: updated.id,
                account: updated.account,
              });
          }}
        />
      )}
      {source.provider === "github" && saved?.id && (
        <SourceRepositoryRoutes
          connection={saved.id}
          hidden={hidden}
          savedKey={configKey(saved.config)}
          {...(onProjectLinked && { onProjectLinked })}
        />
      )}
      <SettingsSection
        title="Sync"
        actions={
          activeSync ? (
            <Button
              variant="ghost"
              size="sm"
              disabled={!activeSync.ready || activeSync.stopping}
              onClick={() =>
                connectionId && void refreshes.cancel(connectionId)
              }
            >
              Cancel sync
            </Button>
          ) : (
            <Button
              ref={syncAction}
              variant="ghost"
              size="sm"
              disabled={refreshing || saved === null}
              onClick={() => {
                if (!connectionId) return void schedule.refreshAll();
                syncRequestedHere.current = true;
                void refreshes.start(connectionId, retry);
              }}
            >
              <RefreshCw aria-hidden="true" />
              {syncLabel}
            </Button>
          )
        }
      >
        <SettingsList>
          <SettingsRow
            title={
              <span role="status">
                {activeSync?.stopping
                  ? "Canceling sync…"
                  : refreshing
                    ? `Syncing ${source.name}…${progressLabel ? ` · ${progressLabel}` : ""}`
                    : outcome?.canceled
                      ? "Sync canceled"
                      : lastRefreshed
                        ? `${syncing ? "Synced" : "Last synced"} ${ago(lastRefreshed, now) ?? formatDateTime(lastRefreshed)}${health?.last_checked_tickets != null ? ` · ${health.last_checked_tickets} ${source.name} ${health.last_checked_tickets === 1 ? "ticket" : "tickets"} checked` : ""}`
                        : "Not synced yet"}
              </span>
            }
            description={`${
              programPaused && !refreshing
                ? "Its program stopped repeatedly. ticketd waits for you to start it again."
                : pauseTime
                  ? `Paused until ${pauseTime}. Select ${syncLabel} to retry immediately and clear the pause on success.`
                  : `Runs when ticketd opens${
                      schedule.intervalSecs
                        ? ` and every ${Math.max(1, Math.round(schedule.intervalSecs / 60))} minutes while it is open`
                        : " and periodically while it is open"
                    }.`
            } ${withArticle(items.one)} that stops matching stays in your workspace and keeps syncing.`}
          />
          {(syncFailure || outcome?.cancelError) && (
            <SettingsRow
              ref={syncFailureRow}
              description={
                <span role="alert">
                  {outcome?.cancelError
                    ? describeFailure(outcome.cancelError, "cancel this sync")
                        .sentence
                    : syncFailure?.sentence}
                </span>
              }
              trailing={
                syncFailure && (
                  <FailureDetails
                    details={syncFailure.details}
                    variant="popover"
                  />
                )
              }
            />
          )}
          {healthCheckFailed && (
            <SettingsRow
              description={
                <span role="status">Couldn't check sync health.</span>
              }
              trailing={
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => schedule.readHealth?.()}
                >
                  Retry health check
                </Button>
              }
            />
          )}
          <SettingsRow
            variant="stacked"
            description="Agents can sync without the desktop open"
          >
            <CommandBlock
              command={`ticketd source ${connectionId ?? "CONNECTION"} refresh`}
              copyLabel="Copy sync command"
            />
          </SettingsRow>
        </SettingsList>
      </SettingsSection>
      {saved && !adding && manage}
    </SettingsDrillIn>
  );
}
