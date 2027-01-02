import type { ProjectSourceSetup } from "@/features/projects/ConnectProjectSource";
import { modifierKeyLabel } from "@/lib/platform";
import { useDraftRecoveryGeneration } from "@/lib/draft-recovery-context";
import {
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import {
  SEARCH_INPUT_ID,
  agentPageId,
  resolveSettingsPage,
  type LegacySettingsPageId,
  type SettingsPageId,
} from "@/features/settings/settings-sections";
import { useSources } from "@/features/settings/sources/use-sources";
import {
  sourcePageId,
  sourceProviderPageId,
} from "@/features/settings/sources/source-rows";
import { TicketTypesPage } from "@/features/settings/pages/TicketTypesPage";
import { TemplatesPage } from "@/features/templates/TemplatesPage";
import { TagsPage } from "@/features/settings/pages/TagsPage";
import type { SourceEntry } from "@/lib/api/sources";
import type { SyncProvider } from "@/lib/sync-api";
import type {
  NavigateSettings,
  SourceControlTarget,
} from "@/lib/settings-navigation";
import { AboutPage } from "@/features/settings/pages/AboutPage";
import { AgentPage } from "@/features/settings/pages/AgentPage";
import { AgentsPage } from "@/features/settings/pages/AgentsPage";
import { AgentSkillsPage } from "@/features/settings/pages/AgentSkillsPage";
import { TodayPage } from "./pages/TodayPage";
import { AppearancePage } from "@/features/settings/pages/AppearancePage";
import { AttentionPage } from "@/features/settings/pages/AttentionPage";
import { BrowserPage } from "@/features/settings/pages/BrowserPage";
import { TerminalPage } from "@/features/settings/pages/TerminalPage";
import { QuickCapturePage } from "@/features/settings/pages/QuickCapturePage";
import { AutomationsPage } from "@/features/settings/pages/AutomationsPage";
import { BackupsExportPage } from "@/features/settings/pages/BackupsExportPage";
import { CommandLinePage } from "@/features/settings/pages/CommandLinePage";
import { DiagnosticsPage } from "@/features/settings/pages/DiagnosticsPage";
import { FilesPage } from "@/features/settings/pages/FilesPage";
import { InstructionsPage } from "@/features/settings/pages/InstructionsPage";
import { WorkspaceSyncPage } from "@/features/settings/pages/WorkspaceSyncPage";
import { KeyboardShortcutsPage } from "@/features/settings/pages/KeyboardShortcutsPage";
import { SearchPage } from "@/features/settings/pages/SearchPage";
import { SetupPage } from "@/features/settings/pages/SetupPage";
import { GithubPage } from "@/features/settings/pages/GithubPage";
import { SourceControlPage } from "@/features/settings/pages/SourceControlPage";
import { SourcePage } from "@/features/settings/pages/SourcePage";
import { PluginsPage } from "@/features/settings/pages/PluginsPage";
import { SourcesPage } from "@/features/settings/pages/SourcesPage";
import { useFadeThrough } from "@/features/settings/fade-through";
import { showSetting } from "@/features/settings/settings-highlight";
import { useSettingsState } from "@/features/settings/use-settings-state";
import { SettingsWorkflow } from "@/features/workflow/SettingsWorkflow";
import {
  WorkflowNavigation,
  type StatusFlowIntent,
  type WorkflowDestination,
  type WorkflowTab,
} from "@/features/workflow/navigation";
import { useIsMobile } from "@/hooks/use-mobile";
import { browserClient, useBrowserSupported } from "@/lib/api/browser";
import type { Project } from "@/lib/api/client";
// The keyframes of the page's own entrance (settings-layout.css plays them).
import "@/components/ui/enter";
import "@/features/settings/settings.css";

/** True for the platform's find chord: ⌘F on macOS, Ctrl+F elsewhere. */
function isFindShortcut(event: KeyboardEvent) {
  const mac = modifierKeyLabel() === "⌘";
  return (
    (mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey) &&
    !event.altKey &&
    !event.shiftKey &&
    event.key.toLowerCase() === "f"
  );
}

/**
 * The Settings content: the page for the selected section, one at a time.
 * Each page is its own file in `pages/` and renders inside `SettingsPage`.
 */
export function SettingsView({
  onRestore,
  onWorkspaceReplaced,
  onSourcesChanged,
  onSelect,
  onOpenAutomations,
  projectSourceSetup,
  onProjectSourceSaved,
  onProjectSourceCancel,
  onProjectLinked,
  syncSetupProvider,
  sourceControlTarget,
  instructionProjectId,
  pluginFolderRevision,
  onPluginFolderReviewChange,
  workflowProjects = [],
  workflowTab,
  workflowField,
  workflowStatusEdit,
  workflowStatusVisit,
  workflowDestination,
  onWorkflowStatusEditConsumed,
  selected: chosenName = "appearance",
}: {
  /** The open page, under its current or an old name (`resolveSettingsPage`). */
  selected?: SettingsPageId | LegacySettingsPageId;
  /** Preselects storage when Settings was opened from Workspace sync setup. */
  syncSetupProvider?: SyncProvider | undefined;
  sourceControlTarget?: SourceControlTarget | undefined;
  instructionProjectId?: string | undefined;
  pluginFolderRevision?: number | undefined;
  onPluginFolderReviewChange?: ((open: boolean) => void) | undefined;
  workflowProjects?: Project[];
  workflowTab?: WorkflowTab | undefined;
  workflowField?: string | undefined;
  workflowStatusEdit?: StatusFlowIntent | undefined;
  workflowStatusVisit?: number | undefined;
  workflowDestination?: WorkflowDestination | undefined;
  onWorkflowStatusEditConsumed?: (() => void) | undefined;
  /** Opens another page, for links between pages and for ⌘F. */
  onSelect?: NavigateSettings;
  /** Leaves Settings for the Automations view. */
  onOpenAutomations?: () => void;
  /** Called after anything replaced the Workspace: a restore, or a download from Drive. */
  onRestore: () => Promise<void>;
  /** Called as soon as the replacement succeeds, before refreshing views. */
  onWorkspaceReplaced?: (() => void) | undefined;
  onSourcesChanged?: (added?: SourceEntry) => Promise<void>;
  projectSourceSetup?: ProjectSourceSetup;
  onProjectSourceSaved?: (connection: string) => void;
  onProjectSourceCancel?: () => void;
  onProjectLinked?: (projectId: string, connection: string) => void;
}) {
  // The parent mounts this only while Settings is open, so every page reads
  // fresh data on each visit. A restore or a download replaces the workspace
  // under an open page, so source pages (the only ones kept mounted) start over
  // afterwards.
  const openWorkflow = useContext(WorkflowNavigation);
  const [restores, setRestores] = useState(0);
  const recoveryGeneration = useDraftRecoveryGeneration();
  const replaced = async () => {
    setRestores((count) => count + 1);
    await onRestore();
  };
  const {
    entries: sources,
    catalogFailure,
    github,
    githubFailure,
    githubReadinessFailure,
    readCatalog,
    refreshGithubReadiness,
    checkGithubReadiness,
  } = useSources();
  const {
    target,
    clearTarget,
    setNavOpen,
    reopened = 0,
    browserSupported: contextBrowserSupported,
  } = useSettingsState();
  const detectedBrowserSupported = useBrowserSupported(
    browserClient,
    contextBrowserSupported === undefined,
  );
  const browserSupported = contextBrowserSupported ?? detectedBrowserSupported;
  const chosen = resolveSettingsPage(chosenName, { browserSupported });
  // Choosing another page fades the open one out, then the next arrives.
  const { shown: selected, leaving } = useFadeThrough(chosen);
  const [activeProvider, setActiveProvider] = useState<{
    entry: SourceEntry;
    restores: number;
  } | null>(null);
  const rememberedProvider =
    activeProvider?.restores === restores &&
    sourceProviderPageId(activeProvider.entry.source.provider) === selected
      ? activeProvider.entry
      : null;
  const listedProvider = sources.find(
    (entry) =>
      !entry.saved && entry.extension && sourcePageId(entry) === selected,
  );
  // After a competing first save, the catalog lists connections instead of the
  // provider. Keep the active form on its provider route with the latest next ID.
  const currentProvider = sources.find(
    (entry) =>
      entry.source.provider ===
        (listedProvider ?? rememberedProvider)?.source.provider &&
      entry.next_id &&
      !entry.unavailable,
  );
  if (currentProvider && currentProvider !== rememberedProvider)
    setActiveProvider({ entry: currentProvider, restores });
  else if (activeProvider && !rememberedProvider) setActiveProvider(null);
  const retainedProvider =
    rememberedProvider && (!listedProvider || !currentProvider)
      ? { ...(currentProvider ?? rememberedProvider), saved: null }
      : null;
  const sourcePages = retainedProvider
    ? [...sources.filter((entry) => entry !== listedProvider), retainedProvider]
    : sources;
  // Every page shares one scroll container, so a page would otherwise open at
  // the scroll offset the previous one was left at. Before paint: no jump.
  const scroller = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (scroller.current) scroller.current.scrollTop = 0;
  }, [selected]);
  // A result of Search opens its page and shows the setting there. The page
  // is `selected` once the old one has faded out. Going elsewhere first drops
  // the request, so it never fires on a later visit.
  const shownSetting = useRef<(() => void) | null>(null);
  useEffect(() => {
    if (target && target.page !== chosen) clearTarget?.();
  }, [target, chosen, clearTarget]);
  useEffect(() => {
    if (!target || target.page !== selected || !scroller.current) return;
    shownSetting.current?.();
    shownSetting.current = showSetting(scroller.current, target.title);
    clearTarget?.();
  }, [target, selected, clearTarget]);
  useEffect(() => () => shownSetting.current?.(), []);
  // ⌘F and Ctrl+F search the settings, not the page, while Settings is open.
  // On a narrow window the field is in the nav sheet, which is closed: open it,
  // then focus the field once the sheet has mounted it.
  const mobile = useIsMobile();
  const focusing = useRef(0);
  useEffect(() => () => cancelAnimationFrame(focusing.current), []);
  useEffect(() => {
    function focusField(framesLeft: number) {
      const field = document.getElementById(SEARCH_INPUT_ID);
      if (field) {
        field.focus();
        if (field instanceof HTMLInputElement) field.select();
      } else if (framesLeft > 0) {
        focusing.current = requestAnimationFrame(() =>
          focusField(framesLeft - 1),
        );
      }
    }
    function onKeyDown(event: KeyboardEvent) {
      if (!isFindShortcut(event) || event.defaultPrevented) return;
      const dialog =
        event.target instanceof Element
          ? event.target.closest("[role=dialog], [role=alertdialog]")
          : null;
      if (dialog && !dialog.hasAttribute("data-settings-nav-sheet")) return;
      event.preventDefault();
      onSelect?.("search");
      if (mobile && !document.getElementById(SEARCH_INPUT_ID))
        setNavOpen?.(true);
      cancelAnimationFrame(focusing.current);
      focusField(mobile ? 20 : 0);
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onSelect, mobile, setNavOpen]);
  return (
    <div
      ref={scroller}
      className="settings-page"
      data-own-entrance=""
      data-github={
        selected === "source-github" ||
        selected === "source-control" ||
        undefined
      }
      data-leaving={leaving || undefined}
      // Fading out, the page is out of reach: nothing in it takes focus or a click.
      inert={leaving || undefined}
    >
      {selected === "setup" && <SetupPage />}
      {selected === "appearance" && <AppearancePage />}
      {selected === "today" && <TodayPage />}
      {selected === "attention" && <AttentionPage />}
      {selected === "terminal" && <TerminalPage />}
      {selected === "browser" && browserSupported && <BrowserPage />}
      {selected === "quick-capture" && <QuickCapturePage />}
      {selected === "files" && <FilesPage key={restores} />}
      {selected === "tags" && <TagsPage key={restores} />}
      {selected === "ticket-types" && (
        <TicketTypesPage
          key={restores}
          projects={workflowProjects}
          onOpenWorkflow={(id) =>
            openWorkflow
              ? openWorkflow({ destination: { id } })
              : onSelect?.("workflow")
          }
        />
      )}
      {selected === "templates" && (
        <TemplatesPage key={restores} projects={workflowProjects} />
      )}
      {selected === "workflow" && (
        <SettingsWorkflow
          key={`${recoveryGeneration}:${workflowTab ?? ""}:${workflowField ?? ""}:${workflowStatusVisit ?? 0}`}
          projects={workflowProjects}
          initialTab={workflowTab}
          initialField={workflowField}
          initialStatusEdit={workflowStatusEdit}
          initialDestination={workflowDestination}
          onInitialStatusEditConsumed={onWorkflowStatusEditConsumed}
        />
      )}
      {selected === "backups-export" && (
        <BackupsExportPage
          onRestore={replaced}
          onWorkspaceReplaced={onWorkspaceReplaced}
          onOpenSync={() => onSelect?.("workspace-sync")}
        />
      )}
      {selected === "command-line" && <CommandLinePage />}
      {selected === "agent-skills" && <AgentSkillsPage />}
      {selected === "agents" && (
        <AgentsPage onOpen={(id) => onSelect?.(agentPageId(id))} />
      )}
      {selected === "instructions" && (
        <InstructionsPage
          key={`${recoveryGeneration}:${instructionProjectId ?? ""}`}
          initialProjectId={instructionProjectId}
        />
      )}
      {selected.startsWith("agent:") && (
        <AgentPage
          id={selected.slice("agent:".length)}
          onBack={() => onSelect?.("agents")}
        />
      )}
      {selected === "automations" && (
        <AutomationsPage onOpenAutomations={() => onOpenAutomations?.()} />
      )}
      {selected === "workspace-sync" && (
        <WorkspaceSyncPage
          setupProvider={syncSetupProvider}
          onReplaced={() => {
            onWorkspaceReplaced?.();
            return replaced();
          }}
        />
      )}
      {selected === "keyboard-shortcuts" && <KeyboardShortcutsPage />}
      {selected === "diagnostics" && <DiagnosticsPage />}
      {selected === "about" && <AboutPage />}
      {selected === "search" && <SearchPage />}
      <SourceControlPage
        key={`source-control:${restores}`}
        hidden={selected !== "source-control"}
        integration={github}
        failure={githubFailure}
        readinessFailure={githubReadinessFailure}
        target={sourceControlTarget}
        onCheck={() => checkGithubReadiness?.()}
        onRetryLocal={() => readCatalog?.()}
        onChanged={() => {
          if (onSourcesChanged) void onSourcesChanged();
          else readCatalog?.();
          void refreshGithubReadiness?.(false);
        }}
      />
      {(selected === "plugins" || selected === "plugin-linear") && (
        <PluginsPage
          key={`${selected}:${reopened}`}
          initialLinear={selected === "plugin-linear"}
          onBackToPlugins={() => onSelect?.("plugins")}
          onOpenTicketSources={() => onSelect?.("ticket-sources")}
          sources={catalogFailure ? [] : sources}
          onOpenSavedSource={(page) => onSelect?.(page)}
          onOpenSourceControl={() => onSelect?.("source-control")}
          folderRevision={pluginFolderRevision}
          onFolderReviewChange={onPluginFolderReviewChange}
        />
      )}
      {selected === "ticket-sources" && (
        <SourcesPage
          active={chosen === "ticket-sources"}
          onOpen={(pageId) => onSelect?.(pageId)}
          onChanged={onSourcesChanged}
          {...(projectSourceSetup &&
            projectSourceSetup.provider !== "github" &&
            onProjectSourceSaved &&
            onProjectSourceCancel && {
              projectSetup: {
                setup: projectSourceSetup,
                onSaved: onProjectSourceSaved,
                onCancel: onProjectSourceCancel,
              },
            })}
        />
      )}
      <GithubPage
        key={`github:${restores}`}
        hidden={selected !== "source-github"}
        integration={github}
        failure={githubFailure}
        readinessFailure={githubReadinessFailure}
        onCheck={() => checkGithubReadiness?.()}
        onRetryLocal={() => readCatalog?.()}
        onBack={() => onSelect?.("ticket-sources")}
        onOpenSourceControl={(githubHost) =>
          onSelect?.("source-control", { githubHost })
        }
        {...(projectSourceSetup?.provider === "github" &&
          onProjectSourceSaved &&
          onProjectSourceCancel && {
            projectSetup: {
              repository: projectSourceSetup.repository,
              projectId: projectSourceSetup.projectId,
              onSaved: () => onProjectSourceSaved("github"),
              onCancel: onProjectSourceCancel,
            },
          })}
        onChanged={() => {
          if (onSourcesChanged) void onSourcesChanged();
          else readCatalog?.();
          void refreshGithubReadiness?.(false);
        }}
      />
      {sourcePages
        .filter(({ source }) => source.provider !== "github")
        .map((entry) => {
          const pageId = sourcePageId(entry);
          return (
            <SourcePage
              key={`${restores}:${pageId}`}
              entry={entry}
              catalogMissing={entry === retainedProvider && !currentProvider}
              active={selected === pageId}
              onBack={() => onSelect?.("ticket-sources")}
              {...(onSourcesChanged && {
                onChanged: (added?: SourceEntry) => onSourcesChanged(added),
              })}
              onOpen={(nextPageId) => onSelect?.(nextPageId)}
              {...(onProjectLinked && { onProjectLinked })}
            />
          );
        })}
    </div>
  );
}
