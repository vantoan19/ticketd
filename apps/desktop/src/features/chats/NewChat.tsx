import { linksOf } from "@/features/chats/composer-mentions";
import type { HarnessStatus, LinkRef } from "@/features/chats/client";
import { FailureAlert } from "@/components/ui/failure-alert";
import { describeFailure, sentence } from "@/lib/api/describe-failure";
import { chatFailure, type ChatFailureNotice } from "@/features/chats/failure";
import {
  harnessTargetKey,
  namedAccountAgent,
  useAgentChecks,
  useHarnessOptions,
  useHarnessStore,
  useHarnessTargets,
  useTrackedCodexAccounts,
} from "@/features/chats/harness-store";
import { pickerUsageSummary } from "@/features/chats/picker-usage";
import {
  AgentUsageSummary,
  CodexAccountUsage,
} from "@/features/sync-status/AgentUsageSummary";
import { UsageDialog, UsageButton } from "@/features/sync-status/UsageDialog";
import {
  useAgentUsage,
  useUsageOnline,
} from "@/features/sync-status/agent-usage";
import { agentPageId } from "@/features/settings/settings-sections";
import { SettingsNavigation } from "@/lib/settings-navigation";
import {
  useContext,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import {
  ChevronDown,
  Folder,
  GitBranch,
  UserRound,
  RefreshCw,
} from "@/lib/icons";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Spinner } from "@/components/ui/spinner";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuLabel,
  DropdownMenuItem,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuSeparator,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { OverlayBoundary } from "@/components/ui/overlay-boundary";
import { Tooltip } from "@/components/ui/tooltip";
import {
  ChatError,
  useChatClient,
  type CodexAccount,
  type LinkedRecord,
  type NewWorktree,
  type WorktreeBranchChoices,
  type WorktreeFolder,
  type Suggestion,
  type ProjectRef,
} from "@/features/chats/client";
import { ProblemNotice } from "@/features/chats/ChatDetail";
import {
  AgentHomeIntro,
  AgentHomeStarts,
  type HomeProfile,
} from "@/features/chats/AgentHomeIntro";
import {
  ChatFolderChoices,
  SCRATCH_FOLDER,
} from "@/features/chats/ChatFolderChoices";
import { ProjectIcon } from "@/features/projects/ProjectIcon";
import { AgentChatContext } from "@/features/chats/agent-chat-context";
import { Composer } from "@/features/chats/Composer";
import { useWaitingDelay } from "@/lib/waiting";
import { useWorkspaceChange } from "@/lib/workspace-change";
import type { Token } from "@/features/chats/composer-mentions";
import {
  resolvedModel,
  useCodexCommands,
} from "@/features/chats/composer-settings";
import { codexSkillSearch } from "@/features/chats/composer-skills";
import type { ComposerMentions } from "@/features/chats/ComposerField";
import type { ComposerContext } from "@/features/chats/recipient";
import { ComposerQuotes } from "@/features/chats/ComposerQuote";
import { arrivals, draftOf, type PendingCreate } from "@/features/chats/drafts";
import {
  NEW_CHAT,
  clearQuotes,
  quoteLinks,
  quotedMessage,
  useQuotes,
} from "@/features/chats/quotes";
import {
  chatStartPrompt,
  chatStartRecord,
  type ChatStart,
} from "@/features/chats/ticket-chat";
import { NewDesignIntro } from "@/features/artifacts/new-design/NewDesignIntro";
import { LinkPicker, RecordChip } from "@/features/chats/LinkPicker";
import { BoardChatContext } from "@/features/chats/board-chat";
import { BesideTicket } from "@/features/tickets/navigation";
import { suggestionFill } from "@/features/chats/suggestion-fill";
import { Suggestions } from "@/features/chats/Suggestions";
import { NewChatGuide } from "@/features/chats/NewChatGuide";
import {
  WorktreeOptions,
  WorktreeToggle,
} from "@/features/chats/WorktreeControls";
import { NewChatControls } from "@/features/chats/ComposerControls";
import {
  NO_PICK,
  pickTargetKey,
  recentFolders,
  rememberFolder,
  rememberFolderChoice,
  rememberedFolder,
  rememberHarness,
  rememberPick,
  rememberedHarness,
  showTabHarness,
  rememberedPick,
  rememberStart,
  resolveNewChatSelection,
  withModel,
  type Pick,
} from "@/features/chats/harness-selection";
import type { Project } from "@/lib/api/client";
import { askForNotifications } from "@/lib/notification-permission";
import { withoutVerbatim } from "@/lib/paths";
import { loadPreferences } from "@/lib/preferences";
import { worktreeName } from "@/lib/worktree-name";

function suggestBranch(reference: string) {
  const suffix = crypto.randomUUID().slice(0, 8);
  return `ticketd/${reference ? `${reference.toLowerCase()}-` : ""}chat-${suffix}`;
}

const pickParameters = ({ model, effort, permission }: Pick) => ({
  ...(model && { model }),
  ...(effort && { effort }),
  ...(permission && { permission }),
});

/**
 * Starts a Chat: a first message, the harness (chosen only here), the folder
 * it works in, and any records to link. A folder is required; a Project or
 * ticket is not.
 */
export function NewChat({
  expanded,
  single,
  onExpand,
  onReturn,
  onClose,
  onCreated,
  start,
  crumb,
  resting = false,
  focusRequest = 0,
  projects,
  inTab = false,
  draftId = NEW_CHAT,
  home,
  compose,
  suggestions,
  only,
  guide,
}: {
  suggestions?: readonly Suggestion[];
  /** The only apps this Chat can start with, when not all can. */
  only?: readonly string[];
  /** A page that words New Chat itself and starts in a folder ticketd keeps. */
  guide?: {
    heading: ReactNode;
    placeholder: string;
    /** Above the message box, and below it. */
    above: ReactNode;
    below: ReactNode;
  };
  projects?: readonly Project[] | undefined;
  /** This first message starts a saved Agent's Home Chat, with its "Runs with". */
  home?: HomeProfile & {
    /** The header's Agent name and its controls. */
    heading?: ReactNode;
    actions?: ReactNode;
    agentId: string;
    name: string;
    replaces: string | null;
    harness: string;
    model: string | null;
  };
  /** A first message another screen words from what the person types here. */
  compose?: {
    draftKey: string;
    heading: string;
    message: (typed: string) => string;
  };
  /**
   * In a tab beside a board: the message box and account alone, at the foot of
   * the pane, starting in a folder ticketd keeps.
   */
  inTab?: boolean;
  /** Where the unsent message is kept; each New Chat tab keeps its own. */
  draftId?: string;
  /**
   * Shown because no Chat is open (U1): nothing to close, and it waits for
   * the person instead of taking focus.
   */
  resting?: boolean;
  /** Rises when New Chat is asked for: the message box takes focus. */
  focusRequest?: number;
  expanded: boolean;
  single: boolean;
  onExpand: () => void;
  onReturn: () => void;
  onClose: () => void;
  onCreated: (id: string) => void;
  /** An unsent prompt from a ticket or Plan. */
  start?: ChatStart;
  /** Back to the ticket New Chat was opened from. */
  crumb?: ReactNode;
}) {
  const client = useChatClient();
  const accountUsageId = useId();
  const detailsOpener = useRef<HTMLButtonElement | null>(null);
  const accountButton = useRef<HTMLButtonElement>(null);
  const [usageView, setUsageView] = useState<string | null>(null);
  const [accountsOpen, setAccountsOpen] = useState(false);
  const [linking, setLinking] = useState(false);
  const beside = useContext(BesideTicket) !== null;
  const design = start && "design" in start ? start.design : null;
  // A Chat started beside a board is told which board that is.
  const boardId = useContext(BoardChatContext)?.boardId;
  // An Agent's unsent Home message is its own, apart from New Chat's.
  const draftKey =
    compose?.draftKey ??
    (home ? `agent:${home.agentId}` : design ? "new-design" : draftId);
  const draft = draftOf(client, draftKey);
  // A prefill nobody edited is replaced; a draft someone typed is kept, with
  // the offered prompt one click away.
  const [prompt] = useState(() => {
    if (!start || "project" in start || "design" in start) return null;
    const next = chatStartPrompt(start);
    const kept = !draft.canPrefill();
    if (!kept) draft.setText(next.text, next.tokens, true);
    return { ...next, kept };
  });
  const {
    text: typed,
    tokens: draftTokens,
    saving,
    pendingCreate,
  } = useSyncExternalStore(draft.subscribe, draft.snapshot);
  const [composerKey, setComposerKey] = useState(0);
  const [pickerOpen, setPickerOpen] = useState(false);
  const [folderMissing, setFolderMissing] = useState(false);
  const [recent] = useState(recentFolders);
  const { quotes, remove: removeQuote } = useQuotes(draftKey);
  const { checks, refresh, checkAgain } = useAgentChecks();
  const usage = useAgentUsage(checks.harnesses, false);
  const harnesses =
    checks.harnesses.length || checks.phase === "done"
      ? checks.harnesses
      : null;
  const waitingHarnesses = useWaitingDelay(!harnesses);
  const [harnessId, setHarnessId] = useState(() =>
    pendingCreate ? "" : (home?.harness ?? ""),
  );
  const [initialFolder] = useState(() => ({
    path:
      start?.folder !== undefined
        ? start.folder
        : pendingCreate
          ? pendingCreate.request.folder
          : inTab || guide
            ? null
            : rememberedFolder(),
    check: Boolean(start || !pendingCreate),
  }));
  const [worktreeDraft, setWorktreeDraft] = useState<{
    folder: string;
    enabled: boolean;
    options: NewWorktree;
  } | null>(() =>
    pendingCreate?.request.folder && pendingCreate.request.new_worktree
      ? {
          folder: pendingCreate.request.folder,
          enabled: true,
          options: pendingCreate.request.new_worktree,
        }
      : null,
  );
  const [suggestedBranch, setSuggestedBranch] = useState(() =>
    suggestBranch(start && "ticket" in start ? start.ticket.reference : ""),
  );
  const [{ path: folder, worktree: pickedWorktree }, setFolderChoice] =
    useState<{
      /** null is the managed folder ticketd keeps for the Chat. */
      path: string | null;
      worktree: { id: string; path: string; branch?: string } | null;
    }>(() => {
      const request = pendingCreate?.request;
      return {
        path: initialFolder.path,
        worktree:
          request?.worktree_id &&
          request.folder &&
          request.folder === initialFolder.path
            ? { id: request.worktree_id, path: request.folder }
            : null,
      };
    });
  const chooseFolder = (
    path: string | null,
    worktree: WorktreeFolder | null = null,
  ) => {
    if (pendingCreate?.preparedWorktree) {
      if (path === pendingCreate.preparedWorktree.path) return;
      // A different destination starts a fresh attempt with the kept draft.
      draft.setPendingCreate(null);
      setWorktreeDraft(null);
      setSuggestedBranch(
        suggestBranch(start && "ticket" in start ? start.ticket.reference : ""),
      );
    } else if (pendingCreate?.failure?.code === "worktree_selection_required") {
      draft.setPendingCreate(null);
    }
    rememberFolderChoice(path);
    setFolderChoice({ path, worktree });
    setFolderMissing(false);
  };
  const [links, setLinks] = useState<LinkedRecord[]>(() =>
    start
      ? [chatStartRecord(start)].filter((record) => record !== null)
      : (pendingCreate?.links ?? []),
  );
  const [failure, setFailure] = useState<ChatFailureNotice | null>(null);
  // Suggestions show only while the box is empty. Choosing one refills the box
  // (remounting the composer with the prompt) and links its records; both are
  // one undo step, kept in `before`.
  const [before, setBefore] = useState<{
    text: string;
    tokens: Token[];
    links: LinkedRecord[];
    prompt: string;
  } | null>(null);
  const [linkedNote, setLinkedNote] = useState("");
  const [refilled, setRefilled] = useState(0);
  const input = useRef<HTMLTextAreaElement>(null);
  // Asked for again while shown: the person is put in the message box.
  const [seenFocus, setSeenFocus] = useState(focusRequest);
  // It also asks the harnesses again, as opening New Chat always did: one may
  // have been installed or signed in to since the pane was first shown.
  if (focusRequest !== seenFocus) {
    setSeenFocus(focusRequest);
  }
  const firstFocus = useRef(focusRequest);
  useEffect(() => {
    if (seenFocus !== firstFocus.current) input.current?.focus();
  }, [seenFocus]);
  // Pickers and menus opened in the body stay below the pane header.
  const [body, setBody] = useState<HTMLDivElement | null>(null);
  useEffect(() => {
    const box = input.current;
    if (!refilled || !box) return;
    box.focus();
    box.setSelectionRange(box.value.length, box.value.length);
  }, [refilled]);
  const refill = (text: string, tokens: Token[]) => {
    if (!draft.setText(text, tokens)) return;
    setComposerKey((count) => count + 1);
    setRefilled((count) => count + 1);
  };
  const choose = (suggestion: Suggestion) => {
    if (draft.locked()) return;
    const { prompt: text, links: chosen } = suggestionFill(suggestion);
    const added = chosen.filter(
      (record) =>
        !links.some(
          (item) => item.kind === record.kind && item.id === record.id,
        ),
    );
    const { text: previous, tokens } = draft.snapshot();
    setBefore({ text: previous, tokens, links, prompt: text });
    setLinks([...links, ...added]);
    refill(text, []);
    const names = added.map((record) =>
      record.kind === "ticket" ? record.reference : record.title,
    );
    setLinkedNote(
      names.length === 0
        ? ""
        : names.length <= 3
          ? `Linked ${names.join(", ")}.`
          : `Linked ${names.length} tickets.`,
    );
  };
  const undoChoice = () => {
    if (!before || draft.locked()) return false;
    setLinks(before.links);
    refill(before.text, before.tokens);
    setBefore(null);
    setLinkedNote("");
    return true;
  };
  const store = useHarnessStore();
  const targets = useHarnessTargets();
  const online = useUsageOnline();
  useEffect(() => {
    void refresh();
  }, [refresh, seenFocus]);
  const workspaceChange = useWorkspaceChange();
  const [worktreeFolders, setWorktreeFolders] = useState<WorktreeFolder[]>([]);
  const [folderMenuOpenings, setFolderMenuOpenings] = useState(0);
  useEffect(() => {
    let current = true;
    void client.worktreeFolders().then(
      (folders) => current && setWorktreeFolders(folders),
      () => current && setWorktreeFolders([]),
    );
    return () => {
      current = false;
    };
  }, [client, folderMenuOpenings, seenFocus]);
  const selectedWorktree = folder
    ? (worktreeFolders.find(
        ({ id, path }) =>
          withoutVerbatim(path) === withoutVerbatim(folder) &&
          (!pickedWorktree || id === pickedWorktree.id),
      ) ?? pickedWorktree)
    : null;
  // The folder's Project, for its icon on the folder button.
  const [projectOf, setProjectOf] = useState<{
    folder: string;
    project: ProjectRef | null;
  } | null>(null);
  useEffect(() => {
    if (!folder) return;
    let current = true;
    client.folderProject(folder).then(
      (project) => current && setProjectOf({ folder, project }),
      () => current && setProjectOf({ folder, project: null }),
    );
    return () => {
      current = false;
    };
  }, [client, folder, workspaceChange]);
  const project = projectOf?.folder === folder ? projectOf.project : null;
  const [worktreeChoices, setWorktreeChoices] = useState<{
    folder: string;
    choices: WorktreeBranchChoices | null;
  } | null>(null);
  useEffect(() => {
    if (!folder) return;
    let current = true;
    void client.worktreeBranchChoices(folder).then(
      (choices) => current && setWorktreeChoices({ folder, choices }),
      () => current && setWorktreeChoices({ folder, choices: null }),
    );
    return () => {
      current = false;
    };
  }, [client, folder, seenFocus, workspaceChange]);
  const branchChoices =
    !selectedWorktree && worktreeChoices?.folder === folder
      ? worktreeChoices.choices
      : null;
  const configured = worktreeDraft?.folder === folder ? worktreeDraft : null;
  const worktreeOptions =
    configured?.options ??
    (branchChoices && {
      base_ref: branchChoices.default_ref,
      branch: suggestedBranch,
    });
  const worktreeEnabled = !selectedWorktree && (configured?.enabled ?? false);
  const startingWorktree =
    saving &&
    Boolean(
      pendingCreate?.request.new_worktree || pendingCreate?.request.worktree_id,
    );
  const pendingWorktreeOptions = pendingCreate?.request.new_worktree;
  const preparedWorktree =
    worktreeEnabled &&
    pendingCreate &&
    pendingWorktreeOptions &&
    pendingCreate.request.folder === folder &&
    pendingWorktreeOptions.branch === worktreeOptions?.branch.trim() &&
    pendingWorktreeOptions.base_ref === worktreeOptions?.base_ref
      ? pendingCreate.preparedWorktree
      : null;
  const displayFolder = preparedWorktree?.path ?? folder;
  // A folder restored from context or preferences may have moved since then.
  useEffect(() => {
    if (!folder || folder !== initialFolder.path || !initialFolder.check)
      return;
    let current = true;
    client.folderFiles(folder, "").then(
      () => {},
      () => {
        if (!current) return;
        setFolderChoice((chosen) =>
          chosen.path === folder ? { path: null, worktree: null } : chosen,
        );
        setFolderMissing(true);
      },
    );
    return () => {
      current = false;
    };
  }, [client, folder, initialFolder]);
  const coldPendingHarnesses: HarnessStatus[] = !harnesses
    ? Array.from(targets.values())
        .filter(
          (target) =>
            !target.accountId &&
            target.catalog.phase === "done" &&
            target.catalog.stale &&
            Boolean(target.catalog.options),
        )
        .map((target) => ({
          id: target.harnessId,
          name:
            target.harnessId === "claude-code"
              ? "Claude Code"
              : target.harnessId === "codex"
                ? "Codex"
                : target.harnessId === "antigravity"
                  ? "Antigravity"
                  : target.harnessId,
          status: "unknown" as const,
          usable: false,
          problem: null,
          supports_usage: false,
          word: { word: "Checking", dot: false },
        }))
    : [];
  const isColdPending = !harnesses && coldPendingHarnesses.length > 0;
  const listed = harnesses ?? coldPendingHarnesses;
  const found = only ? listed.filter(({ id }) => only.includes(id)) : listed;
  const [accountCatalog, setAccountCatalog] = useState<{
    accounts: CodexAccount[];
    defaultAccount: string | null;
  }>();
  const [accountCatalogRequest, setAccountCatalogRequest] = useState(0);
  const [catalogFailure, setCatalogFailure] =
    useState<ChatFailureNotice | null>(null);
  const accounts = accountCatalog?.accounts ?? [];
  const defaultAccount = accountCatalog?.defaultAccount;
  const hasCodex = (harnesses ?? []).some((item) => item.id === "codex");
  // An automatic probe keeps the pending request's harness until a choice is made.
  const selectedHarness = harnessId || pendingCreate?.request.harness_id;
  const remembered = rememberedHarness();
  const harness = selectedHarness
    ? found.find((item) => item.id === selectedHarness)
    : (found.find(
        (item) =>
          item.id === remembered &&
          (isColdPending ||
            item.usable ||
            (item.id === "codex" &&
              item.status === "not_signed_in" &&
              defaultAccount)),
      ) ??
      found.find((item) => item.usable) ??
      found[0]);
  const pickedHarness = selectedHarness || harness?.id;
  useEffect(() => {
    if (inTab && pickedHarness) showTabHarness(pickedHarness);
  }, [inTab, pickedHarness]);
  const codex = pickedHarness === "codex";
  const goToSettings = useContext(SettingsNavigation);
  const [accountPick, setAccountPick] = useState<string | null>();
  const codexAccountId =
    accountPick === undefined
      ? pendingCreate
        ? (pendingCreate.request.codex_account_id ?? null)
        : defaultAccount
      : accountPick;
  const accountId = codex ? codexAccountId : null;
  const selectedAccount = accounts.find((account) => account.id === accountId);
  const profileReadiness = useTrackedCodexAccounts(
    codex && (accountsOpen || usageView)
      ? accounts.map(({ id }) => id)
      : accountId
        ? [accountId]
        : [],
  );
  const selectedAgent = accountId
    ? namedAccountAgent(accountId, profileReadiness)
    : undefined;
  const accountName =
    selectedAccount?.name ?? (accountId ? "Unavailable" : "System login");
  const accountAgent = accountId ? selectedAgent : harness;
  const systemSignInNeeded = harness?.status === "not_signed_in";
  const ready =
    Boolean(harness) &&
    (!codex || Boolean(accountCatalog) || accountPick === null) &&
    (accountId
      ? Boolean(
          selectedAccount &&
          (selectedAgent
            ? selectedAgent.status === "ready" && selectedAgent.usable
            : !client.trackCodexAccounts &&
              (harness?.usable || systemSignInNeeded)),
        )
      : (harness?.usable ?? false));
  const pickerHarnesses: typeof found =
    codex && !harness
      ? [
          ...found,
          {
            id: "codex",
            name: "Codex",
            status: "unknown",
            usable: false,
            word: { word: "Checking", dot: false },
          },
        ]
      : selectedAgent
        ? found.map((agent) => (agent.id === "codex" ? selectedAgent : agent))
        : found;
  const harnessProblem = accountId
    ? selectedAgent?.status === "not_signed_in"
      ? null
      : (selectedAgent?.problem ??
        (systemSignInNeeded ? null : harness?.problem))
    : harness?.problem;
  useEffect(() => {
    if (!hasCodex) return;
    let current = true;
    void Promise.all([
      client.codexAccounts(),
      client.codexDefaultAccount(),
    ]).then(
      ([profiles, defaultAccount]) => {
        if (current) {
          setCatalogFailure(null);
          setAccountCatalog({
            accounts: profiles,
            defaultAccount: profiles.some(
              (profile) => profile.id === defaultAccount,
            )
              ? defaultAccount
              : null,
          });
        }
      },
      (reason: unknown) => {
        if (current)
          setCatalogFailure(
            chatFailure(reason, "list Codex accounts", undefined, {
              readable: true,
            }),
          );
      },
    );
    return () => {
      current = false;
    };
  }, [client, hasCodex, seenFocus, accountCatalogRequest]);
  const usableHarness = ready ? harness?.id : undefined;
  const catalog = useHarnessOptions(pickedHarness, accountId ?? undefined, {
    enabled: Boolean(usableHarness),
    focusKey: seenFocus,
  });
  const recheckHarnesses = () => {
    const targetHarness = pickedHarness;
    const targetAccount = accountId ?? undefined;
    void checkAgain().then(() => {
      if (!targetHarness) return;
      const latest = store.getTarget(targetHarness, targetAccount);
      if (latest?.status?.usable) {
        void store.ensureOptions(targetHarness, targetAccount, {
          force: true,
        });
      }
    });
  };
  // The last pick for this harness target while it still offers it, else its
  // listed defaults: what the picker shows is what the first turn runs on.
  const targetKey = pickedHarness
    ? pickTargetKey(pickedHarness, accountId)
    : null;
  const [picks, setPicks] = useState<Record<string, Pick>>({});
  // A pending create keeps its pick through automatic harness probes and reopening.
  const [restoredPick, setRestoredPick] = useState(() =>
    pendingCreate
      ? {
          targetKey: pickTargetKey(
            pendingCreate.request.harness_id,
            pendingCreate.request.codex_account_id,
          ),
          pick: pendingCreate.pick,
        }
      : null,
  );
  const restored =
    restoredPick?.targetKey === targetKey ? restoredPick?.pick : undefined;
  const defaultPick = (id: string, account: string | null | undefined): Pick =>
    home?.model && id === home.harness
      ? { ...NO_PICK, model: home.model }
      : rememberedPick(id, account);
  const { offered, optionsReady, stale, pick } = resolveNewChatSelection({
    catalog,
    pick:
      targetKey && pickedHarness
        ? (restored ??
          picks[targetKey] ??
          defaultPick(pickedHarness, accountId))
        : NO_PICK,
    usable: Boolean(usableHarness),
    coldPending: isColdPending,
  });
  const usageModel = resolvedModel(offered?.models, pick.model);
  const activeTarget = pickedHarness
    ? targets.get(harnessTargetKey(pickedHarness, accountId))
    : undefined;
  const catalogsByHarness = new Map<
    string,
    NonNullable<typeof offered> | null
  >();
  for (const item of pickerHarnesses) {
    if (item.id === pickedHarness) {
      catalogsByHarness.set(item.id, offered ?? null);
      continue;
    }
    const key =
      item.id === "codex" ? harnessTargetKey("codex", codexAccountId) : item.id;
    catalogsByHarness.set(item.id, targets.get(key)?.catalog.options ?? null);
  }
  const pickerUsage = accountAgent
    ? pickerUsageSummary({
        reading: usage.reading(accountAgent),
        now: usage.now,
        online,
        model: usageModel,
        supportsUsage: accountAgent.supports_usage,
      })
    : null;
  const choosePick = (next: Pick) => {
    if (!pickedHarness || !targetKey) return;
    setHarnessId(pickedHarness);
    if (codex && accountId !== undefined) setAccountPick(accountId);
    setRestoredPick(null);
    setPicks((known) => ({ ...known, [targetKey]: next }));
    if (!home) rememberPick(pickedHarness, next, accountId);
  };
  const chooseHarnessModel = (nextHarnessId: string, nextModelId: string) => {
    const nextAccountId = nextHarnessId === "codex" ? codexAccountId : null;
    const nextOptions =
      nextHarnessId === pickedHarness
        ? offered
        : (targets.get(harnessTargetKey(nextHarnessId, nextAccountId))?.catalog
            .options ?? undefined);
    const nextTargetKey = pickTargetKey(nextHarnessId, nextAccountId);
    const basePick =
      picks[nextTargetKey] ?? defaultPick(nextHarnessId, nextAccountId);
    const nextPick = nextOptions
      ? withModel(nextOptions, basePick, nextModelId)
      : { ...basePick, model: nextModelId };
    setHarnessId(nextHarnessId);
    if (!home) rememberHarness(nextHarnessId);
    setRestoredPick(null);
    setPicks((known) => ({ ...known, [nextTargetKey]: nextPick }));
    if (!home) rememberPick(nextHarnessId, nextPick, nextAccountId);
  };
  const folderName = selectedWorktree?.branch
    ? worktreeName(selectedWorktree.branch)
    : displayFolder?.split(/[\\/]/).filter(Boolean).at(-1);
  const canListSkills = codex && ready;
  const { commands, openers } = useCodexCommands(
    codex,
    Boolean(offered?.permission?.changeable),
  );
  const currentLinks = useMemo(
    () =>
      links.map((record) => {
        if (record.kind !== "project") return record;
        const project = projects?.find(({ id }) => id === record.id);
        return project
          ? {
              ...record,
              title: project.name,
              archived: Boolean(project.archived),
            }
          : record;
      }),
    [links, projects],
  );
  const firstMessageLinks = (mentioned: LinkRef[]) =>
    [
      ...links.map(({ kind, id }) => ({ kind, id })),
      ...mentioned,
      ...quoteLinks(quotes),
    ].filter(
      (link, index, all) =>
        all.findIndex(
          (other) => other.kind === link.kind && other.id === link.id,
        ) === index,
    );
  const guideScope = {
    folder: displayFolder,
    worktreeId: preparedWorktree?.id ?? selectedWorktree?.id ?? null,
    newWorktree: Boolean(
      worktreeEnabled && worktreeOptions && !preparedWorktree,
    ),
    links: firstMessageLinks(linksOf(draftTokens)).filter(
      ({ kind }) => kind === "project" || kind === "ticket",
    ),
  };
  const homeContext: ComposerContext | undefined =
    home && client.previewContext
      ? {
          answering: { id: home.agentId, name: home.name, handle: "" },
          load: (_, text, mentioned) =>
            client.previewContext?.({
              home: {
                agent_id: home.agentId,
                harness_id: harness?.id ?? home.harness,
                folder: selectedWorktree?.path ?? folder,
                ...(selectedWorktree && { worktree_id: selectedWorktree.id }),
              },
              text: quotedMessage(quotes, text),
              links: firstMessageLinks(mentioned),
            }) ?? Promise.resolve([]),
        }
      : undefined;
  const mentions = useMemo<ComposerMentions>(
    () => ({
      records: (query) => client.searchRecords(query),
      linked: currentLinks,
      ...(displayFolder && {
        folder: {
          name: folderName ?? displayFolder,
          files: (query: string) => client.folderFiles(displayFolder, query),
        },
      }),
      commands,
      skills: canListSkills
        ? codexSkillSearch(client, displayFolder, accountId)
        : undefined,
      harness: harness?.name ?? "Harness",
    }),
    [
      client,
      currentLinks,
      displayFolder,
      accountId,
      folderName,
      harness?.name,
      commands,
      canListSkills,
    ],
  );
  const create = async (pending: PendingCreate, keepDraft = false) => {
    const { request, options, pick, quotes } = pending;
    // Notifications are asked for once, with the first Chat message.
    if (loadPreferences().notifyChats) void askForNotifications();
    try {
      const created = await client.createChat(request);
      if (!draft.belongsToWorkspace()) return;
      if (options) rememberStart(created.chat_id, options, pick);
      if (request.folder) rememberFolder(request.folder);
      clearQuotes(draftKey, quotes);
      // The Chat exists but holds no message. Open it with the captured draft.
      if (created.send_error) {
        const recovered = draftOf(client, created.chat_id);
        await recovered.recover({
          text: request.message,
          attachments: request.attachments ?? [],
          excluded: request.home?.excluded,
        });
        recovered.addNotes(request.notes ?? []);
        if (!draft.belongsToWorkspace()) return;
        arrivals.set(
          created.chat_id,
          `Your first message wasn’t sent. ${sentence(created.send_error)} It’s in the box below.`,
        );
      }
      if (keepDraft) draft.settleCreateInput(pending.submitted);
      draft.setPendingCreate(null);
      setRestoredPick(null);
      setFailure(null);
      // A tab waits for its Chat even while another one is on screen.
      if (
        inTab ||
        guide ||
        (input.current?.isConnected &&
          !input.current.closest('[hidden], [data-single="list"]'))
      )
        onCreated(created.chat_id);
    } catch (reason) {
      const prepared =
        reason instanceof ChatError ? reason.preparedWorktree : undefined;
      draft.setPendingCreate({
        ...pending,
        // An interrupted retry can lose its reply after the checkout was saved.
        preparedWorktree: prepared ?? pending.preparedWorktree,
        failure: describeFailure(reason, "start the Chat", {
          readable: Boolean(request.new_worktree || request.worktree_id),
        }),
      });
      throw reason;
    }
  };
  const retryCreate = () => {
    const current = draft.snapshot();
    const pending = current.pendingCreate;
    if (!pending?.failure) return;
    input.current?.focus();
    const { submitted } = pending;
    const keepDraft =
      current.text !== submitted.text ||
      current.tokens !== submitted.tokens ||
      current.items !== submitted.items;
    // The host may already have committed this exact command.
    draft.save("send", () => create(pending, keepDraft), keepDraft);
  };
  const shownFailure = startingWorktree
    ? null
    : (pendingCreate?.failure ??
      failure?.failure ??
      catalogFailure?.failure ??
      (checks.phase === "failed" ? checks.failure : undefined));
  const folderChoices = () => (
    <ChatFolderChoices
      draft={{
        folder: displayFolder,
        recent,
        onScratch: () => chooseFolder(null),
        worktrees: worktreeFolders,
        tickets: currentLinks.filter((record) => record.kind === "ticket"),
        onWorktree: (worktree) => chooseFolder(worktree.path, worktree),
      }}
      onPick={chooseFolder}
      onBrowseError={(reason) =>
        setFailure(chatFailure(reason, "choose the folder"))
      }
    />
  );
  const accountChoices = () => (
    <>
      <DropdownMenuLabel className="flex justify-between">
        Codex account <span>Remaining</span>
      </DropdownMenuLabel>
      <DropdownMenuRadioGroup
        value={accountId ?? "system"}
        onValueChange={(id) => {
          setHarnessId("codex");
          setAccountPick(id === "system" ? null : id);
        }}
      >
        {[null, ...accounts].map((account) => {
          const key = account?.id ?? "system";
          const name = account?.name ?? "System login";
          const isDefault = defaultAccount === (account?.id ?? null);
          const usageId = `${accountUsageId}-${key}`;
          return (
            <DropdownMenuRadioItem
              key={key}
              value={key}
              textValue={name}
              aria-label={name}
              aria-describedby={
                isDefault ? `${usageId}-default ${usageId}` : usageId
              }
            >
              <div className="flex w-full min-w-0 flex-wrap items-center gap-x-2 gap-y-0.5">
                <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
                  <span className="min-w-0 wrap-anywhere">{name}</span>
                  {isDefault && (
                    <Badge variant="filled" size="sm" id={`${usageId}-default`}>
                      Default
                    </Badge>
                  )}
                </span>
                <span className="chat-fine contents wrap-anywhere" id={usageId}>
                  <CodexAccountUsage
                    meter="picker"
                    agent={
                      account
                        ? namedAccountAgent(account.id, profileReadiness)
                        : harness
                    }
                    usage={usage}
                    model={usageModel}
                  />
                </span>
              </div>
            </DropdownMenuRadioItem>
          );
        })}
      </DropdownMenuRadioGroup>
      <DropdownMenuSeparator />
      <DropdownMenuItem
        onSelect={() => {
          detailsOpener.current = null;
          setUsageView("all");
        }}
      >
        View usage
      </DropdownMenuItem>
      {goToSettings && (
        <DropdownMenuItem onSelect={() => goToSettings(agentPageId("codex"))}>
          Manage accounts
        </DropdownMenuItem>
      )}
    </>
  );
  // A new Home Chat draws only the plus: what a Chat can be given beside files
  // is offered there, and shows under the box once it is chosen.
  const homeMenu = home
    ? (handoff: () => void) => (
        <>
          <DropdownMenuSub>
            <DropdownMenuSubTrigger>
              {folderName ? `Folder: ${folderName}` : SCRATCH_FOLDER}
            </DropdownMenuSubTrigger>
            <DropdownMenuSubContent className="w-72">
              {folderChoices()}
            </DropdownMenuSubContent>
          </DropdownMenuSub>
          {codex && (
            <DropdownMenuSub
              onOpenChange={(open) => {
                if (open) setAccountCatalogRequest((previous) => previous + 1);
              }}
            >
              <DropdownMenuSubTrigger>
                Account: {accountName}
              </DropdownMenuSubTrigger>
              <DropdownMenuSubContent className="w-80 min-w-0">
                {accountChoices()}
              </DropdownMenuSubContent>
            </DropdownMenuSub>
          )}
          <DropdownMenuItem
            onSelect={() => {
              handoff();
              setLinking(true);
            }}
          >
            Link a record
          </DropdownMenuItem>
        </>
      )
    : undefined;
  return (
    <section
      className="ticket-detail chat-pane"
      aria-labelledby="chat-heading"
      data-in-tab={inTab ? "" : undefined}
    >
      <div className={guide ? "hidden" : "detail-header"} data-chat-header="">
        <div className="detail-title-group">
          {!crumb && single && !expanded && !beside && (
            <IconButton label="Back to Chats" onClick={onReturn}>
              <DesktopIcon name="ArrowLeft" />
            </IconButton>
          )}
          {crumb}
          {home?.heading}
          {!home && (
            <h2 id="chat-heading" className="chat-head-title" tabIndex={-1}>
              {design ? "New Design" : "New Chat"}
            </h2>
          )}
        </div>
        <div className="detail-actions">
          {home?.actions}
          {!beside &&
            !home &&
            (expanded ? (
              <IconButton label="Show beside the list" onClick={onReturn}>
                <DesktopIcon name="Minimize2" />
              </IconButton>
            ) : (
              !single && (
                <IconButton label="Expand Chat" onClick={onExpand}>
                  <DesktopIcon name="Maximize2" />
                </IconButton>
              )
            ))}
          {!resting && !beside && !home && (
            <IconButton label="Close New Chat" onClick={onClose}>
              <DesktopIcon name="X" />
            </IconButton>
          )}
        </div>
      </div>
      <OverlayBoundary element={body}>
        <div
          ref={setBody}
          className="chat-new q-scroll"
          data-in-tab={inTab ? "" : undefined}
          data-home={home ? "" : undefined}
        >
          <div>
            {design ? (
              <NewDesignIntro
                record={design.record}
                project={project?.title ?? null}
                onSuggest={(text) => {
                  if (draft.setText(text, [])) input.current?.focus();
                }}
                empty={typed.trim() === ""}
              />
            ) : home ? (
              <AgentHomeIntro home={home} />
            ) : (
              <h2>
                {guide?.heading ??
                  compose?.heading ??
                  "What should we work on?"}
              </h2>
            )}
            {guide?.above}
            <div
              className="chat-new-composer"
              onKeyDown={(event) => {
                // Undo right after choosing a suggestion takes back the prompt
                // and its links together.
                if (
                  (event.metaKey || event.ctrlKey) &&
                  !event.shiftKey &&
                  event.key.toLowerCase() === "z" &&
                  before &&
                  typed === before.prompt &&
                  undoChoice()
                )
                  event.preventDefault();
              }}
            >
              <AgentChatContext
                value={{
                  homeAgent: home && {
                    id: home.agentId,
                    name: home.name,
                    avatar: home.avatar,
                  },
                  homeMenu,
                }}
              >
                <Composer
                  key={composerKey}
                  autoFocus={!resting}
                  inputRef={input}
                  placeholder={
                    guide
                      ? guide.placeholder
                      : inTab
                        ? `Message ${harness?.name ?? "Codex"}`
                        : home
                          ? `Message ${home.name}…`
                          : "Describe a task or ask a question"
                  }
                  draft={draft}
                  onText={(text) => {
                    if (before && text !== before.prompt) setBefore(null);
                    if (text.trim() && pickedHarness && !selectedHarness) {
                      setHarnessId(pickedHarness);
                      if (codex && accountId !== undefined)
                        setAccountPick(accountId);
                    }
                  }}
                  mentions={mentions}
                  context={homeContext}
                  above={
                    <ComposerQuotes quotes={quotes} onRemove={removeQuote} />
                  }
                  controls={(text, hasAttachments) => ({
                    // A tab reads "Send", as every Chat's message box does.
                    send: inTab || home ? "send" : "start",
                    enabled:
                      ready &&
                      optionsReady &&
                      (!worktreeEnabled ||
                        Boolean(worktreeOptions?.branch.trim())) &&
                      (text.trim() !== "" || hasAttachments),
                  })}
                  leading={
                    <NewChatControls
                      harnesses={pickerHarnesses}
                      harnessId={pickedHarness ?? null}
                      shortcutActive
                      onHarness={(id) => {
                        if (id !== harness?.id) setRestoredPick(null);
                        setHarnessId(id);
                        if (!home) rememberHarness(id);
                      }}
                      // A page that words New Chat itself sets what it may do.
                      options={
                        guide && offered
                          ? { ...offered, permission: undefined }
                          : offered
                      }
                      pick={pick}
                      onPick={choosePick}
                      catalogsByHarness={catalogsByHarness}
                      onSelectHarnessModel={chooseHarnessModel}
                      stale={stale}
                      catalogVersion={catalog?.version ?? null}
                      onRefresh={recheckHarnesses}
                      refreshing={
                        checks.forcing || Boolean(activeTarget?.refreshing)
                      }
                      usageSummary={pickerUsage}
                      {...(accountAgent?.supports_usage !== false && {
                        onViewUsage: () => {
                          detailsOpener.current = null;
                          setUsageView(
                            codex ? (accountId ?? "system") : "system",
                          );
                        },
                      })}
                      notice={(id, selectHarness) => {
                        const other = pickerHarnesses.find(
                          (item) => item.id === id,
                        );
                        const fallback = pickerHarnesses.find(
                          (item) => item.usable,
                        );
                        return (
                          other?.problem && (
                            <ProblemNotice
                              flat
                              inPicker
                              problem={other.problem}
                              harness={other.name}
                              alternativeAction={
                                fallback && (
                                  <Button
                                    type="button"
                                    variant="ghost"
                                    size="compact"
                                    onClick={() => selectHarness(fallback.id)}
                                  >
                                    Use {fallback.name}
                                  </Button>
                                )
                              }
                              onAction={recheckHarnesses}
                            />
                          )
                        );
                      }}
                      onOpenChange={setPickerOpen}
                      inputRef={input}
                      openers={openers}
                    />
                  }
                  beforeStop={
                    !preparedWorktree &&
                    folder &&
                    (branchChoices || worktreeEnabled) &&
                    worktreeOptions && (
                      <WorktreeToggle
                        options={worktreeOptions}
                        enabled={worktreeEnabled}
                        disabled={saving}
                        onToggle={(enabled) =>
                          setWorktreeDraft({
                            folder,
                            enabled,
                            options: worktreeOptions,
                          })
                        }
                      />
                    )
                  }
                  onSend={async (
                    typed,
                    mentioned,
                    attachments,
                    _,
                    excluded,
                  ) => {
                    if (!ready || !harness || !optionsReady) return;
                    const quoted = quotedMessage(quotes, typed);
                    const message = compose?.message(quoted) ?? quoted;
                    const target = {
                      folder: selectedWorktree?.path ?? folder,
                      ...(selectedWorktree && {
                        worktree_id: selectedWorktree.id,
                      }),
                      ...(worktreeEnabled &&
                        worktreeOptions && {
                          new_worktree: {
                            base_ref: worktreeOptions.base_ref,
                            branch: worktreeOptions.branch.trim(),
                          },
                        }),
                    };
                    const requestInput = {
                      harness_id: harness.id,
                      ...(accountId && { codex_account_id: accountId }),
                      // Mentioned and quoted records link with the first message (21.4).
                      links: firstMessageLinks(mentioned),
                      message,
                      ...(attachments && { attachments }),
                      ...(draft.snapshot().notes.length && {
                        notes: draft.snapshot().notes,
                      }),
                      ...(boardId && { board: boardId }),
                      ...(design && { new_design: true }),
                      ...(home && {
                        home: {
                          agent_id: home.agentId,
                          replaces: home.replaces,
                          ...(excluded && { excluded }),
                        },
                      }),
                    };
                    const previous = draft.snapshot().pendingCreate;
                    // An unchanged request can reconcile its original create after
                    // a probe changes the choices. Edited requests use today's pick.
                    if (
                      previous &&
                      restored &&
                      draft.repeatsRequest(
                        JSON.stringify({
                          ...requestInput,
                          ...target,
                          ...pickParameters(restored),
                        }),
                      )
                    ) {
                      await create(previous);
                      return;
                    }
                    // The first turn runs on what the picker shows (LIVE-7).
                    const selectedInput = {
                      ...requestInput,
                      // An edit is a new command. Reuse the prepared checkout instead
                      // of requesting a second checkout on the branch it already owns.
                      ...(preparedWorktree
                        ? {
                            folder: preparedWorktree.path,
                            worktree_id: preparedWorktree.id,
                          }
                        : target),
                      ...pickParameters(pick),
                    };
                    const request = {
                      command_id: draft.requestId(
                        JSON.stringify(selectedInput),
                      ),
                      ...selectedInput,
                    };
                    const { text, tokens, items } = draft.snapshot();
                    const pending: PendingCreate = {
                      request,
                      links,
                      quotes,
                      options: offered,
                      pick,
                      submitted: { text, tokens, items },
                      failure: null,
                    };
                    if (preparedWorktree) {
                      setFolderChoice({
                        path: preparedWorktree.path,
                        worktree: preparedWorktree,
                      });
                      setWorktreeDraft(null);
                    }
                    draft.setPendingCreate(pending);
                    setRestoredPick({
                      targetKey: pickTargetKey(harness.id, accountId),
                      pick,
                    });
                    setFailure(null);
                    await create(pending);
                  }}
                />
              </AgentChatContext>
            </div>
            {home && (
              <AgentHomeStarts
                disabled={saving}
                onStart={(prompt) => {
                  if (draft.setText(prompt, [])) input.current?.focus();
                }}
              />
            )}
            <div className={guide ? "hidden" : "chat-chips"}>
              <div
                className="flex min-w-0 max-w-full items-center gap-1"
                data-chat-folder=""
              >
                {!guide && (!home || displayFolder) && (
                  <DropdownMenu
                    onOpenChange={(open) => {
                      if (open)
                        setFolderMenuOpenings((openings) => openings + 1);
                    }}
                  >
                    <Tooltip
                      content={
                        displayFolder
                          ? selectedWorktree?.branch
                            ? `${selectedWorktree.branch} · ${withoutVerbatim(displayFolder)}`
                            : project && !preparedWorktree
                              ? `${project.title} · ${withoutVerbatim(displayFolder)}`
                              : withoutVerbatim(displayFolder)
                          : "A new empty folder kept by ticketd"
                      }
                    >
                      <DropdownMenuTrigger asChild>
                        <Button
                          variant="ghost"
                          size="xs"
                          className="min-w-0 shrink"
                          disabled={saving}
                          aria-label={
                            displayFolder
                              ? `Folder: ${withoutVerbatim(displayFolder)}`
                              : SCRATCH_FOLDER
                          }
                        >
                          {selectedWorktree || preparedWorktree ? (
                            <GitBranch aria-hidden />
                          ) : project ? (
                            <ProjectIcon project={project} />
                          ) : (
                            <Folder aria-hidden />
                          )}
                          <span className="chat-folder-label truncate">
                            {folderName ? (
                              <>
                                <span className="chat-folder-prefix">
                                  Folder:
                                </span>{" "}
                                {folderName}
                              </>
                            ) : (
                              SCRATCH_FOLDER
                            )}
                          </span>
                          <ChevronDown aria-hidden />
                        </Button>
                      </DropdownMenuTrigger>
                    </Tooltip>
                    <DropdownMenuContent align="start" className="w-72">
                      {folderChoices()}
                    </DropdownMenuContent>
                  </DropdownMenu>
                )}
                {!preparedWorktree &&
                  folder &&
                  worktreeEnabled &&
                  worktreeOptions && (
                    <WorktreeOptions
                      choices={branchChoices}
                      options={worktreeOptions}
                      disabled={saving}
                      onOptions={(options) =>
                        setWorktreeDraft({ folder, enabled: true, options })
                      }
                    />
                  )}
              </div>
              {codex && (!home || (accountId ?? null) !== defaultAccount) && (
                <DropdownMenu
                  open={accountsOpen}
                  onOpenChange={(open) => {
                    setAccountsOpen(open);
                    if (open)
                      setAccountCatalogRequest((previous) => previous + 1);
                  }}
                >
                  <DropdownMenuTrigger asChild>
                    {inTab ? (
                      // As the account reads under every Chat's message box.
                      <button
                        type="button"
                        ref={accountButton}
                        disabled={saving}
                        aria-label={`Account: ${accountName}`}
                        data-chat-account=""
                        className="chat-fine inline-flex min-w-0 cursor-pointer items-center gap-1.5"
                      >
                        <UserRound size={14} aria-hidden className="shrink-0" />
                        <span className="wrap-anywhere">
                          Account: {accountName}
                        </span>
                      </button>
                    ) : (
                      <Button
                        type="button"
                        variant="ghost"
                        size="compact-wrap"
                        ref={accountButton}
                        aria-label={`Account: ${accountName}`}
                        aria-describedby={
                          !accountsOpen &&
                          accountAgent?.status === "ready" &&
                          accountAgent.supports_usage
                            ? accountUsageId
                            : undefined
                        }
                        disabled={saving}
                      >
                        <UserRound aria-hidden />
                        <span className="min-w-0 wrap-anywhere">
                          Account: {accountName}
                        </span>
                        {accountAgent?.status === "ready" &&
                          accountAgent.supports_usage &&
                          !accountsOpen && (
                            <span
                              id={accountUsageId}
                              className="inline-flex min-w-0"
                            >
                              <CodexAccountUsage
                                agent={accountAgent}
                                usage={usage}
                                model={usageModel}
                                meter="trigger"
                              />
                            </span>
                          )}
                        <ChevronDown aria-hidden />
                      </Button>
                    )}
                  </DropdownMenuTrigger>
                  <DropdownMenuContent
                    align="start"
                    className="w-80 min-w-0 max-w-(--radix-dropdown-menu-content-available-width)"
                  >
                    {accountChoices()}
                  </DropdownMenuContent>
                </DropdownMenu>
              )}
              {usageView &&
                (codex ? (
                  <UsageDialog
                    system={harness}
                    accounts={accounts}
                    usage={usage}
                    model={usageModel}
                    view={usageView}
                    onView={setUsageView}
                    returnFocus={accountButton}
                    resolveReturnFocus={() =>
                      detailsOpener.current?.isConnected
                        ? detailsOpener.current
                        : null
                    }
                  />
                ) : (
                  harness && (
                    <UsageDialog
                      system={harness}
                      usage={usage}
                      model={usageModel}
                      view={usageView}
                      onView={setUsageView}
                      returnFocus={input}
                    />
                  )
                ))}
              {!inTab && !guide && (
                <>
                  {currentLinks.map((record) => (
                    <RecordChip
                      key={`${record.kind}:${record.id}`}
                      record={record}
                      onRemove={() =>
                        setLinks((linked) =>
                          linked.filter(
                            (item) =>
                              item.kind !== record.kind ||
                              item.id !== record.id,
                          ),
                        )
                      }
                    />
                  ))}
                  <LinkPicker
                    withLabel
                    {...(home && {
                      open: linking,
                      onOpenChange: setLinking,
                      anchorClassName: "agent-link-anchor",
                    })}
                    linked={currentLinks}
                    onPick={(record) => {
                      setLinks([...links, record]);
                      // A linked Project's folder is where its work happens: chosen
                      // for the Chat unless a folder was already picked.
                      if (record.kind !== "project" || folder !== null) return;
                      void client.projectFolder(record.id).then(
                        (path) => {
                          if (!path) return;
                          setFolderChoice((chosen) =>
                            chosen.path === null
                              ? { path, worktree: null }
                              : chosen,
                          );
                          setLinkedNote(`Using ${record.title}'s folder.`);
                        },
                        () => {},
                      );
                    }}
                  />
                  <NewChatGuide input={input} scope={guideScope} />
                </>
              )}
            </div>
          </div>
          <div>
            {prompt?.kept && (
              <p className="chat-fine">
                Draft kept ·{" "}
                <Button
                  variant="ghost"
                  size="xs"
                  disabled={saving}
                  onClick={() => {
                    if (draft.setText(prompt.text, prompt.tokens, true)) {
                      setComposerKey((count) => count + 1);
                    }
                  }}
                >
                  Use {prompt.label} prompt
                </Button>
              </p>
            )}
            {!inTab &&
              !guide &&
              codex &&
              !accountsOpen &&
              accountAgent?.status === "ready" &&
              accountAgent.supports_usage && (
                <AgentUsageSummary
                  agent={accountAgent}
                  reading={usage.reading(accountAgent)}
                  now={usage.now}
                  model={usageModel}
                  onDetails={(button) => {
                    detailsOpener.current = button;
                    setUsageView(accountId ?? "system");
                  }}
                />
              )}
            {/* Suggestions or the harness's notice, never both: the notice's
              actions come next in Tab order. */}
            {!inTab &&
              !guide &&
              found.length > 0 &&
              (!codex || accountAgent?.status !== "ready") &&
              (Boolean(accountId) ||
                Boolean(harness && !codex && harness.usable)) && (
                <div
                  className="chat-fine chat-new-usage-row flex items-center gap-2 aria-hidden:invisible"
                  aria-hidden={accountsOpen}
                >
                  {accountId && (
                    <>
                      <CodexAccountUsage
                        agent={selectedAgent}
                        usage={usage}
                        model={usageModel}
                      />
                      {selectedAgent?.status === "not_signed_in" &&
                        goToSettings && (
                          <Button
                            variant="ghost"
                            size="compact"
                            onClick={() => goToSettings(agentPageId("codex"))}
                          >
                            Open Accounts
                          </Button>
                        )}
                    </>
                  )}
                  {harness && !codex && harness.usable && (
                    <UsageButton
                      agent={harness}
                      usage={usage}
                      model={usageModel}
                    />
                  )}
                  <IconButton
                    type="button"
                    label={checks.forcing ? "Refreshing…" : "Force refresh"}
                    size="icon-compact"
                    disabled={checks.forcing}
                    onClick={recheckHarnesses}
                  >
                    {checks.forcing ? (
                      <Spinner aria-hidden />
                    ) : (
                      <RefreshCw aria-hidden />
                    )}
                  </IconButton>
                </div>
              )}
            {guide?.below}
            {!inTab &&
              !guide &&
              !design &&
              typed.trim() === "" &&
              !saving &&
              !harnessProblem && (
                <Suggestions
                  supplied={suggestions}
                  folder={folder}
                  linked={links.flatMap((record) =>
                    record.kind === "ticket" ? [record.id] : [],
                  )}
                  onChoose={choose}
                  refresh={seenFocus}
                />
              )}
            {folderMissing && folder === null && (
              <p className="chat-fine">
                {start ? "Project folder" : "Remembered folder"} isn’t on this
                computer. Using a scratch folder.
              </p>
            )}
            {/* While the picker is open it shows this notice itself. */}
            {harness && harnessProblem && !pickerOpen && (
              <ProblemNotice
                problem={harnessProblem}
                harness={harness.name}
                onAction={recheckHarnesses}
              />
            )}
            <p
              className={
                startingWorktree
                  ? "chat-fine flex items-center gap-2"
                  : "sr-only"
              }
              role="status"
            >
              {startingWorktree ? (
                <>
                  <Spinner size={12} aria-hidden />
                  {preparedWorktree || pendingCreate?.request.worktree_id
                    ? "Starting the Chat…"
                    : "Creating worktree…"}
                </>
              ) : // Announce the harness check without moving the picker (LIVE-11).
              harnesses ? (
                linkedNote
              ) : waitingHarnesses ? (
                "Checking which harnesses are installed…"
              ) : (
                ""
              )}
            </p>
            {shownFailure && (
              <FailureAlert
                size="compact"
                actions={
                  shownFailure.code === "disk_nearly_full" &&
                  goToSettings && (
                    <Button
                      type="button"
                      variant="ghost"
                      size="xs"
                      onClick={() => goToSettings("files")}
                    >
                      Open Storage
                    </Button>
                  )
                }
                failure={
                  pendingCreate?.failure &&
                  pendingCreate.preparedWorktree?.path === displayFolder
                    ? {
                        ...shownFailure,
                        sentence: `${shownFailure.sentence} Retry uses the saved prompt and worktree.`,
                      }
                    : shownFailure
                }
                {...(pendingCreate?.failure
                  ? { onRetry: retryCreate }
                  : failure?.retry
                    ? { onRetry: failure.retry }
                    : !failure &&
                      !catalogFailure &&
                      checks.phase === "failed" && {
                        onRetry: recheckHarnesses,
                      })}
              />
            )}
          </div>
        </div>
      </OverlayBoundary>
    </section>
  );
}
