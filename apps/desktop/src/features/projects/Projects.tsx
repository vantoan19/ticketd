import {
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { m } from "motion/react";
import { Presence } from "@/components/ui/motion";
import { Folder } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { CopyButton } from "@/components/ui/copy-button";
import { Count } from "@/components/ui/count";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Tooltip } from "@/components/ui/tooltip";
import { DialogShell } from "@/components/ui/dialog-shell";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { LoadingRows } from "@/components/ui/loading-rows";
import { IconButton } from "@/components/ui/icon-button";
import { enter } from "@/components/ui/enter";
import { ManagementPage, PageHeader } from "@/components/ui/page-header";
import { PathText } from "@/components/ui/path-text";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { arrival, departure, rowTokens } from "@/components/ui/row-motion";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import {
  ProjectActionRows,
  ProjectRegisterCheckoutRow,
  type ProjectActions,
} from "./ProjectActionRows";
import { useProjectLifecycle } from "./useProjectLifecycle";
import { useChatRequests } from "@/features/chats/use-chats";
import { requestNewTicket } from "@/features/tickets/new-ticket-request";
import { WorkflowNavigation } from "@/features/workflow/navigation";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { useCopy } from "@/components/ui/use-copy";
import {
  useStatusLine,
  type StatusLine,
} from "@/components/ui/use-status-line";
import { client, type Project } from "@/lib/api/client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { workspaceClient } from "@/lib/api/workspace";
import { emptyCopy } from "@/lib/empty-copy-views";
import { plural } from "@/lib/format";
import { allowRemoval } from "@/lib/removal-guard";
import { fileManagerName } from "@/lib/platform";
import { ProjectIcon } from "@/features/projects/ProjectIcon";
import { useProjectInstructionsSummaries } from "@/features/instructions/api";
import { useVisible } from "@/lib/workspace-reads";
import { ProjectInstructionsEditor } from "@/features/instructions/ProjectInstructionsEditor";
import { projectInstructionOverrides } from "@/features/instructions/project-summary";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { FolderPicker } from "@/features/projects/FolderPicker";
import { ProjectFormDialog } from "@/features/projects/ProjectFormDialog";
import "./projects.css";

type OpenDialog =
  | { kind: "project" }
  | { kind: "edit"; id: string }
  | { kind: "checkout"; id: string };

/** What a project's tickets add up to, once counted. */
type TicketCount = { total: number; open: number };

const COUNT_FILTER = {
  query: "",
  unlinked: false,
  plan: null,
  status: null,
  tags: [],
  availability: null,
  family: null,
  limit: 1,
  offset: 0,
};

/** "10 tickets · 8 open · 2 checkouts", as far as it is known. */
function projectMeta(project: Project, count: TicketCount | undefined) {
  return (
    [
      count && plural(count.total, "ticket"),
      count && count.total > 0 && `${count.open.toLocaleString("en-US")} open`,
      plural(project.paths.length, "checkout"),
    ]
      .filter(Boolean)
      .join(" · ")
      // A count never wraps away from its noun.
      .replace(/(\d+) /g, "$1\u00a0")
  );
}

/** Shows a failure on the page's status line, with Retry when it can work. */
function reportFailure(
  statusLine: StatusLine,
  failure: FailureDescription,
  retry?: () => unknown,
) {
  statusLine.show({
    tone: "error",
    message: `${failure.title}. ${failure.sentence}`,
    details: failure.details,
    ...(retry &&
      failure.action === "retry" && { action: { label: "Retry", run: retry } }),
  });
}

/** Checkouts a project shows before "Show N more". */
const FIRST_CHECKOUTS = 8;

function CheckoutList({
  name,
  paths,
  row,
}: {
  name: string;
  paths: string[];
  row: (path: string) => ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const more = paths.length - FIRST_CHECKOUTS;
  return (
    <ul className="checkout-list" aria-label={`Checkouts of ${name}`}>
      {(open ? paths : paths.slice(0, FIRST_CHECKOUTS)).map(row)}
      {more > 0 && (
        <li>
          <Button
            type="button"
            variant="ghost"
            size="quiet"
            aria-expanded={open}
            onClick={() => setOpen(!open)}
          >
            {open ? "Show fewer" : `Show ${more} more`}
          </Button>
        </li>
      )}
    </ul>
  );
}

/** One checkout: its path (muted, shortened in the middle) and its actions. */
function CheckoutRow({
  path,
  first,
  disabled,
  onRemove,
}: {
  path: string;
  first: boolean;
  disabled: boolean;
  onRemove?: () => void;
}) {
  const manager = fileManagerName();
  const statusLine = useStatusLine();
  const reveal = () =>
    void workspaceClient
      .reveal(path)
      .catch((reason) =>
        reportFailure(
          statusLine,
          describeFailure(reason, `show it in ${manager}`),
          reveal,
        ),
      );
  return (
    <li className="checkout-row">
      <span className="shrink-0 text-muted-foreground">
        <DesktopIcon name="Folder" />
      </span>
      <span className="checkout-path">
        <PathText path={path} layout="inline" />
      </span>
      {first && <span className="checkout-note">First checkout</span>}
      <span className="checkout-actions">
        <CopyButton
          label="Copy path"
          subject={path}
          text={path}
          disabled={disabled}
        />
        <IconButton
          label={`Show in ${manager}: ${path}`}
          tooltipLabel={`Show in ${manager}`}
          onClick={reveal}
          disabled={disabled}
        >
          <DesktopIcon name="FolderOpen" />
        </IconButton>
        {onRemove && (
          <IconButton
            label="Remove checkout"
            onClick={onRemove}
            disabled={disabled}
          >
            <DesktopIcon name="X" />
          </IconButton>
        )}
      </span>
    </li>
  );
}

/**
 * The Projects page (DESIGN.md section 10): a management page of calm project
 * rows (icon, name, "10 tickets · 8 open · 2 checkouts", Open tickets, one
 * "…") that open to their checkouts. Removing a checkout acts at once with
 * Undo; write failures stay in their dialog.
 */
export function Projects({
  projects,
  archived = false,
  onArchivedChange,
  loading,
  known,
  failure = null,
  retry,
  onChange,
  onProjectCommitted,
  onOpenTickets,
  onShowUnassigned,
  onConnectSource,
  createDisabledReason = null,
}: {
  projects: Project[];
  archived?: boolean;
  onArchivedChange?: (archived: boolean) => void;
  loading: boolean;
  known?: boolean;
  failure?: FailureDescription | null;
  retry?: () => Promise<void>;
  onChange: () => Promise<void>;
  onProjectCommitted?: (project: Project) => void;
  /** Shows that project's tickets. */
  onOpenTickets?: (project: Project) => void;
  /** Opens the tickets that belong to no project. */
  onShowUnassigned?: () => void;
  onConnectSource?: (projectId: string) => void;
  /** Why New ticket can't open now, if it can't. */
  createDisabledReason?: string | null;
}) {
  const { requestChat } = useChatRequests();
  const openSettings = useContext(SettingsNavigation);
  const openWorkflow = useContext(WorkflowNavigation);
  const statusLine = useStatusLine();
  const { copy } = useCopy();
  const { value: summaries } = useProjectInstructionsSummaries(archived);
  const byProject = new Map(
    summaries?.map((summary) => [summary.project_id, summary]),
  );
  const shown = projects.filter(
    (project) => Boolean(project.archived) === archived,
  );
  const rowActions = useRef(new Map<string, HTMLButtonElement>());
  const focusedRow = useRef<{
    id: string;
    owner: HTMLElement;
    neighbor: string | undefined;
  } | null>(null);
  const focusAfterChange = useRef(
    new Map<
      string,
      {
        archived: boolean;
        target?: string;
        owner: Element | null;
        trigger: Element | null;
      }
    >(),
  );
  const lastArchive = useRef(0);
  const lifecycle = useProjectLifecycle(onChange, onProjectCommitted);
  const tokens = rowTokens();
  const page = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const visible = page.current && !page.current.closest("[hidden]");
    const isShown = (id: string) =>
      projects.some(
        (project) =>
          project.id === id && Boolean(project.archived) === archived,
      );
    const restoreFocus = (targetId?: string) => {
      const action =
        targetId && isShown(targetId)
          ? rowActions.current.get(targetId)
          : undefined;
      const target =
        action && !action.disabled
          ? action
          : page.current?.querySelector<HTMLElement>("#projects-heading");
      target?.focus();
    };
    for (const [id, focus] of focusAfterChange.current) {
      const project = projects.find((item) => item.id === id);
      if (!project || Boolean(project.archived) !== focus.archived) continue;
      focusAfterChange.current.delete(id);
      const active = document.activeElement;
      if (
        visible &&
        (active === document.body ||
          active === focus.owner ||
          active === focus.trigger)
      )
        restoreFocus(focus.target);
    }
    const focused = focusedRow.current;
    if (focused && !isShown(focused.id)) {
      focusedRow.current = null;
      const active = document.activeElement;
      if (visible && (active === focused.owner || active === document.body))
        restoreFocus(focused.neighbor);
    }
  }, [archived, projects]);
  const [dialog, setDialog] = useState<OpenDialog | null>(null);
  const activeDialog = useRef<OpenDialog | null>(null);
  useLayoutEffect(() => {
    activeDialog.current = dialog;
  }, [dialog]);
  const [closedForArchive, setClosedForArchive] = useState(false);
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [captureProject, setCaptureProject] = useState<string | null>(null);
  // Capture is portaled. Keep its expanded row mounted if an archive transition
  // moves it out of the visible list while the editor has a draft.
  const captureRow = projects.find(({ id }) => id === captureProject);
  const rows =
    captureRow && !shown.includes(captureRow) ? [...shown, captureRow] : shown;
  const [editingId, setEditingId] = useState<string | null>(null);
  const sourceReview = useRef<string | null>(null);
  const [checkoutDrafts, setCheckoutDrafts] = useState<Record<string, string>>(
    {},
  );
  // A failed write: shown above the dialog footer, never on a valid field.
  const [error, setError] = useState<FailureDescription | null>(null);
  const [pending, setPending] = useState(false);
  const [counts, setCounts] = useState<Record<string, TicketCount>>({});
  const [unassigned, setUnassigned] = useState(0);
  // A second click lands on the row that moved up: ignore it for 400ms (P7).
  const lastRemoval = useRef(0);

  const pageVisible = useVisible();
  useEffect(() => {
    if (!pageVisible) return;
    let active = true;
    const projectCounts = projects.map((item) =>
      client.countTickets({ ...COUNT_FILTER, project: item.id }).then((c) => ({
        id: item.id,
        total: c.total,
        open: c.total - c.done - c.canceled - c.duplicate,
      })),
    );
    const unassignedCount = client
      .countTickets({ ...COUNT_FILTER, project: null, unlinked: true })
      .then((c) => c.total);
    void Promise.allSettled([
      Promise.allSettled(projectCounts),
      unassignedCount,
    ]).then(([projectResults, unassignedResult]) => {
      if (!active) return;
      if (projectResults.status === "fulfilled") {
        const updates: Record<string, TicketCount> = {};
        let hasUpdates = false;
        for (const result of projectResults.value) {
          if (result.status === "fulfilled") {
            updates[result.value.id] = {
              total: result.value.total,
              open: result.value.open,
            };
            hasUpdates = true;
          }
        }
        if (hasUpdates) {
          setCounts((old) => {
            let next: Record<string, TicketCount> | null = null;
            for (const [id, count] of Object.entries(updates)) {
              const prev = old[id];
              if (prev?.total === count.total && prev.open === count.open)
                continue;
              next ??= { ...old };
              next[id] = count;
            }
            return next ?? old;
          });
        }
      }
      if (
        unassignedResult.status === "fulfilled" &&
        typeof unassignedResult.value === "number"
      ) {
        setUnassigned(unassignedResult.value);
      }
    });
    return () => {
      active = false;
    };
  }, [projects, pageVisible]);

  const editing = projects.find((item) => item.id === editingId);
  const checkoutProject =
    dialog?.kind === "checkout"
      ? projects.find((item) => item.id === dialog.id)
      : undefined;
  const checkoutPath = checkoutProject
    ? (checkoutDrafts[checkoutProject.id] ?? "")
    : "";

  const archivedDialog =
    (dialog?.kind === "edit" && editing?.archived) || checkoutProject?.archived;
  if (archivedDialog) {
    setClosedForArchive(true);
    closeDialog();
  }

  function closeDialog(owner = dialog) {
    setDialog((current) => (current === owner ? null : current));
  }

  function open(next: OpenDialog) {
    sourceReview.current = null;
    setClosedForArchive(false);
    setError(null);
    setPending(false);
    if (next.kind !== "checkout")
      setEditingId(next.kind === "edit" ? next.id : null);
    setDialog(next);
  }
  function projectSaved(project: Project) {
    void onChange();
    if (
      activeDialog.current === dialog &&
      project.remote &&
      project.remote !== editing?.remote
    )
      sourceReview.current = project.id;
  }

  async function registerCheckout() {
    const owner = dialog;
    if (owner?.kind !== "checkout" || !checkoutProject) return;
    setPending(true);
    setError(null);
    try {
      await client.registerCheckout(checkoutProject.id, checkoutPath);
      await onChange();
      if (activeDialog.current !== owner) return;
      setCheckoutDrafts((old) => {
        const next = { ...old };
        delete next[checkoutProject.id];
        return next;
      });
      setExpanded((old) => ({ ...old, [checkoutProject.id]: true }));
      closeDialog(owner);
    } catch (reason) {
      if (activeDialog.current === owner)
        setError(describeFailure(reason, "register the checkout"));
    } finally {
      if (activeDialog.current === owner) setPending(false);
    }
  }
  /** Removing a checkout is reversible (register it again): act, then Undo. */
  async function removeCheckout(project: Project, path: string) {
    if (!allowRemoval(lastRemoval)) return;
    const folder =
      path
        .replace(/[\\/]+$/, "")
        .split(/[\\/]/)
        .pop() || path;
    try {
      await client.removeCheckout(project.id, path);
      await onChange();
      statusLine.show({
        message: `Removed checkout ${folder}`,
        undo: async () => {
          await client.registerCheckout(project.id, path);
          await onChange();
        },
      });
    } catch (reason) {
      reportFailure(
        statusLine,
        describeFailure(reason, `remove the checkout ${folder}`),
        () => removeCheckout(project, path),
      );
    }
  }
  function changeArchiveState(project: Project) {
    if (!archived && !allowRemoval(lastArchive)) return;
    const index = shown.findIndex(({ id }) => id === project.id);
    const neighbor = shown[index + 1] ?? shown[index - 1];
    const owner = document.activeElement;
    const trigger = rowActions.current.get(project.id) ?? null;
    void lifecycle.change(project, !archived, {
      beforeRefresh: () => {
        focusAfterChange.current.set(project.id, {
          archived: !archived,
          ...(neighbor && { target: neighbor.id }),
          owner,
          trigger,
        });
      },
      beforeUndoRefresh: () => {
        const neighborAction = rowActions.current.get(neighbor?.id ?? "");
        focusAfterChange.current.set(project.id, {
          archived,
          target: project.id,
          owner: document.activeElement,
          // Dismissing the status line can return focus here before the list commits.
          trigger:
            neighborAction && !neighborAction.disabled
              ? neighborAction
              : (page.current?.querySelector("#projects-heading") ?? null),
        });
      },
    });
  }

  async function copyId(project: Project) {
    const done = await copy("Project ID", project.id);
    statusLine.show(
      done
        ? { message: `Copied the project ID of ${project.name}` }
        : {
            tone: "error",
            message: "Couldn't copy the project ID. Your clipboard refused it.",
          },
    );
  }

  /** The Project's rows, the same for its ⋯ menu and its right-click menu. */
  function actionsOf(item: Project, menu = false): ProjectActions {
    const checkout = item.path || item.paths[0];
    return {
      ...(menu &&
        onOpenTickets && { open: { run: () => onOpenTickets(item) } }),
      showInFinder: {
        run: () => revealProject(checkout ?? ""),
        ...(!checkout && { reason: "No checkout is registered." }),
      },
      ...(!archived && {
        newTicket: {
          run: () => void requestNewTicket({ body: "", project: item.id }),
          ...(createDisabledReason && { reason: createDisabledReason }),
        },
        newChat: () =>
          requestChat({
            kind: "new",
            start: {
              project: { kind: "project", id: item.id, title: item.name },
              folder: checkout ?? null,
            },
          }),
        edit: () => open({ kind: "edit", id: item.id }),
        extra: (
          <ProjectRegisterCheckoutRow
            onSelect={() => open({ kind: "checkout", id: item.id })}
          />
        ),
        ...(openSettings && {
          instructions: () =>
            openSettings("instructions", { projectId: item.id }),
        }),
        ...(openWorkflow && { workflow: () => openWorkflow(item.id) }),
      }),
      copyId: () => void copyId(item),
      archive: { archived, run: () => changeArchiveState(item) },
    };
  }
  function revealProject(path: string) {
    void workspaceClient
      .reveal(path)
      .catch((reason) =>
        reportFailure(
          statusLine,
          describeFailure(reason, `show it in ${fileManagerName()}`),
          () => revealProject(path),
        ),
      );
  }

  const projectsKnown = known ?? !loading;
  const retryProjects = () => void (retry ? retry() : onChange());

  const newProject = (
    <Button type="button" size="sm" onClick={() => open({ kind: "project" })}>
      <DesktopIcon name="Plus" size={14} />
      New project
    </Button>
  );
  const blocked = pending ? "Saving…" : null;
  const returnFocus = () => {
    const header =
      page.current?.querySelector<HTMLElement>("#projects-heading");
    return closedForArchive ? (header ?? null) : null;
  };

  return (
    // The page stays mounted while another is shown; its entrance (enter.ts)
    // plays again each time it comes back from `hidden`.
    <ManagementPage ownEntrance aria-labelledby="projects-heading">
      <div ref={page} {...enter(0)}>
        <PageHeader
          title={
            <>
              <DesktopIcon name="Folder" />
              Projects
            </>
          }
          titleId="projects-heading"
          {...(projects.length > 0 && { actions: newProject })}
        />
      </div>
      {projects.length > 0 && (
        <div className="projects-directory">
          <h2>
            Repositories
            <Count>{shown.length}</Count>
          </h2>
          {onArchivedChange && (
            <SegmentedControl
              aria-label="Which projects"
              value={archived ? "archived" : "active"}
              onValueChange={(value) => onArchivedChange(value === "archived")}
              options={[
                { value: "active", label: "Active" },
                { value: "archived", label: "Archived" },
              ]}
            />
          )}
          <p>
            {archived
              ? "Archived projects keep their tickets, checkouts and instructions. Reactivate one to assign new work."
              : "Each project links tickets to a repository. On the command line, your checkout folder selects the project."}
          </p>
        </div>
      )}
      {projects.length === 0 && failure ? (
        <FailureState failure={failure} onRetry={retryProjects} />
      ) : !projectsKnown && projects.length === 0 ? (
        <LoadingRows kind="wide" count={5} label="Loading projects" />
      ) : projects.length === 0 ? (
        <EmptyState
          icon={<Folder aria-hidden />}
          title={emptyCopy("projects").title}
          description={emptyCopy("projects").sentence}
          action={newProject}
        />
      ) : (
        <>
          {failure && (
            <FailureAlert
              size="compact"
              failure={failure}
              onRetry={retryProjects}
            />
          )}
          <ul className="project-list" aria-label="Projects">
            <Presence initial={false}>
              {rows.map((item, index) => {
                const changing = lifecycle.pending.has(item.id);
                const keepAction = (button: HTMLButtonElement | null) => {
                  if (button) rowActions.current.set(item.id, button);
                  else rowActions.current.delete(item.id);
                };
                const isOpen = expanded[item.id] ?? false;
                const details = `project-${item.id}-details`;
                const summary = byProject.get(item.id);
                const overrides = summary
                  ? projectInstructionOverrides(summary)
                  : "";
                return (
                  <ContextMenuTarget
                    key={item.id}
                    label={`${item.name} actions`}
                    ring="card"
                    menu={() => (
                      <ProjectActionRows actions={actionsOf(item, true)} />
                    )}
                  >
                    <m.li
                      className="project-row"
                      data-project={item.id}
                      hidden={Boolean(item.archived) !== archived}
                      data-open={isOpen || undefined}
                      onFocusCapture={(event) => {
                        focusedRow.current = {
                          id: item.id,
                          owner: event.target,
                          neighbor: (shown[index + 1] ?? shown[index - 1])?.id,
                        };
                      }}
                      onBlurCapture={(event) => {
                        if (
                          event.relatedTarget &&
                          !event.currentTarget.contains(event.relatedTarget)
                        )
                          focusedRow.current = null;
                      }}

                      {...arrival(0, { space: true }, tokens)}
                      {...departure({ space: true }, tokens)}
                    >
                      <div {...enter(index + 1)}>
                        <div className="project-row-main">
                          <h2 className="project-row-heading">
                            <button
                              type="button"
                              className="project-row-toggle"
                              aria-expanded={isOpen}
                              disabled={changing}
                              aria-controls={details}
                              onClick={() =>
                                setExpanded((old) => ({
                                  ...old,
                                  [item.id]: !isOpen,
                                }))
                              }
                            >
                              <DesktopIcon name="ChevronRight" size={14} />
                              <ProjectIcon
                                project={{ id: item.id, title: item.name }}
                                size={20}
                              />
                              <span className="project-row-text">
                                <span className="project-identity">
                                  <Tooltip content={item.name} overflowOnly>
                                    <span
                                      className={
                                        archived
                                          ? "project-row-name text-muted-foreground"
                                          : "project-row-name"
                                      }
                                    >
                                      {item.name}
                                    </span>
                                  </Tooltip>
                                  <Tooltip
                                    content={item.remote || "No remote"}
                                    overflowOnly
                                  >
                                    <span className="project-remote">
                                      {item.remote || "No remote"}
                                    </span>
                                  </Tooltip>
                                </span>
                                <span className="project-facts">
                                  <span className="project-row-meta">
                                    {changing && !archived
                                      ? "Archiving…"
                                      : projectMeta(item, counts[item.id])}
                                  </span>
                                  {overrides && (
                                    <Tooltip content={overrides} overflowOnly>
                                      <span className="project-override">
                                        {overrides.replace(
                                          /^Guide: /,
                                          "Guide · ",
                                        )}
                                      </span>
                                    </Tooltip>
                                  )}
                                </span>
                              </span>
                            </button>
                          </h2>
                          <span className="project-row-actions">
                            {onOpenTickets && (
                              <Button
                                type="button"
                                variant="ghost"
                                size="sm"
                                aria-label={`Open tickets of ${item.name}`}
                                disabled={changing}
                                onClick={() => onOpenTickets(item)}
                              >
                                Open tickets
                              </Button>
                            )}
                            {archived ? (
                              <Button
                                ref={keepAction}
                                type="button"
                                variant="outline"
                                size="sm"
                                disabled={changing}
                                aria-label={`Reactivate ${item.name}`}
                                onClick={() => changeArchiveState(item)}
                              >
                                <DesktopIcon name="ArchiveArrowUp" size={14} />
                                {changing ? "Reactivating…" : "Reactivate"}
                              </Button>
                            ) : (
                              <DropdownMenu>
                                <DropdownMenuTrigger asChild>
                                  <IconButton
                                    ref={keepAction}
                                    disabled={changing}
                                    label={`Actions for ${item.name}`}
                                  >
                                    <DesktopIcon name="Ellipsis" />
                                  </IconButton>
                                </DropdownMenuTrigger>
                                <DropdownMenuContent align="end">
                                  <ProjectActionRows
                                    actions={actionsOf(item)}
                                  />
                                </DropdownMenuContent>
                              </DropdownMenu>
                            )}
                          </span>
                        </div>
                        <div
                          id={details}
                          className="project-checkouts"
                          hidden={!isOpen}
                        >
                          {isOpen && (
                            <span className="project-expanded-remote">
                              {item.remote || "No remote"}
                            </span>
                          )}
                          <div className="mb-3">
                            <SettingsSection
                              title="Checkouts"
                              level={3}
                              actions={
                                !archived &&
                                item.paths.length > 0 && (
                                  <Button
                                    type="button"
                                    variant="ghost"
                                    size="sm"
                                    data-register-checkout=""
                                    disabled={changing}
                                    onClick={() =>
                                      open({ kind: "checkout", id: item.id })
                                    }
                                  >
                                    <DesktopIcon name="Plus" size={14} />
                                    Register checkout
                                  </Button>
                                )
                              }
                            >
                              {item.paths.length === 0 && archived ? (
                                <p className="project-checkouts-empty">
                                  No checkouts.
                                </p>
                              ) : item.paths.length === 0 ? (
                                <p className="project-checkouts-empty">
                                  No checkouts. Register one so the command line
                                  finds {item.name} from its folder.{" "}
                                  <Button
                                    type="button"
                                    variant="link"
                                    size="inline"
                                    disabled={changing}
                                    onClick={() =>
                                      open({ kind: "checkout", id: item.id })
                                    }
                                  >
                                    Register checkout…
                                  </Button>
                                </p>
                              ) : (
                                <CheckoutList
                                  name={item.name}
                                  paths={item.paths}
                                  row={(path) => (
                                    <CheckoutRow
                                      key={path}
                                      path={path}
                                      first={path === item.path}
                                      disabled={changing}
                                      {...(!archived && {
                                        onRemove: () =>
                                          void removeCheckout(item, path),
                                      })}
                                    />
                                  )}
                                />
                              )}
                            </SettingsSection>
                          </div>
                          {isOpen && (
                            <SettingsSection
                              title="Instructions"
                              level={3}
                              caption={
                                archived
                                  ? `${item.name} is archived. Reactivate it to edit its instructions.`
                                  : undefined
                              }
                            >
                              <ProjectInstructionsEditor
                                projectId={item.id}
                                inline
                                archived={Boolean(item.archived)}
                                onCaptureChange={(open) =>
                                  setCaptureProject(open ? item.id : null)
                                }
                              />
                            </SettingsSection>
                          )}
                        </div>
                      </div>
                    </m.li>
                  </ContextMenuTarget>
                );
              })}
            </Presence>
          </ul>
          {shown.length === 0 && (
            <EmptyState
              icon={<Folder aria-hidden />}
              title={
                emptyCopy(archived ? "projects-archived" : "projects-active")
                  .title
              }
              description={
                emptyCopy(archived ? "projects-archived" : "projects-active")
                  .sentence
              }
            />
          )}
        </>
      )}
      {!archived &&
        projectsKnown &&
        !failure &&
        unassigned > 0 &&
        onShowUnassigned && (
          <p className="projects-unassigned">
            {plural(unassigned, "ticket")} {unassigned === 1 ? "has" : "have"}{" "}
            no project.{" "}
            <Button
              type="button"
              variant="link"
              size="inline"
              onClick={onShowUnassigned}
            >
              Show {unassigned === 1 ? "it" : "them"}
            </Button>
          </p>
        )}
      <ProjectFormDialog
        open={
          dialog?.kind === "project" || (dialog?.kind === "edit" && !!editing)
        }
        {...(editing && { project: editing })}
        resolveReturnFocus={returnFocus}
        onOpenChange={(next) => !next && closeDialog()}
        onSaved={projectSaved}
        onExitComplete={() => {
          const projectId = sourceReview.current;
          sourceReview.current = null;
          if (
            projectId &&
            !closedForArchive &&
            !projects.find(({ id }) => id === projectId)?.archived
          )
            onConnectSource?.(projectId);
        }}
      />
      <DialogShell
        size="sm"
        open={!!checkoutProject}
        resolveReturnFocus={returnFocus}
        onOpenChange={(next) => !next && closeDialog()}
        title="Register checkout"
        description={`Choose another folder where ${checkoutProject?.name ?? "this project"} is checked out.`}
        primaryLabel="Register checkout"
        busy={pending}
        blockedReason={
          blocked ??
          (!checkoutPath ? "Choose the checkout folder to continue." : null)
        }
        error={
          error && (
            <FailureAlert
              size="compact"
              failure={error}
              onRetry={() => void registerCheckout()}
            />
          )
        }
        onSubmit={() => void registerCheckout()}
      >
        <div data-project-form="">
          <FolderPicker
            label="Folder"
            path={checkoutPath}
            title="Choose the checkout folder"
            onChoose={(path) =>
              checkoutProject &&
              setCheckoutDrafts((old) => ({
                ...old,
                [checkoutProject.id]: path,
              }))
            }
          />
        </div>
      </DialogShell>
    </ManagementPage>
  );
}
