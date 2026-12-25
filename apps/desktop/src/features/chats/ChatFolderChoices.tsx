import { Fragment, useEffect, useState, type ReactNode } from "react";
import { Check, Folder, FolderOpen, FolderPlus, GitBranch } from "@/lib/icons";
import {
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
} from "@/components/ui/dropdown-menu";
import { MidName } from "@/features/chats/MidName";
import { PathText } from "@/components/ui/path-text";
import {
  useChatClient,
  type ProjectFolder,
  type WorktreeFolder,
} from "@/features/chats/client";
import type { TicketRecord } from "@/features/chats/ticket-chat";
import { withoutVerbatim } from "@/lib/paths";
import { worktreeName } from "@/lib/worktree-name";

export const SCRATCH_FOLDER = "Scratch folder";

function FolderOption({
  name,
  detail,
  current,
}: {
  name: string;
  detail: ReactNode;
  current: boolean;
}) {
  return (
    <span className="chat-folder-option">
      <span className="chat-folder-option-line">
        <MidName name={name} className="truncate" />
        {current && (
          <Check className="size-3.5 text-foreground" aria-hidden="true" />
        )}
      </span>
      {detail}
    </span>
  );
}

/** A group with more than three rows shows its total. */
function GroupLabel({
  count,
  children,
}: {
  count: number;
  children: ReactNode;
}) {
  return (
    <DropdownMenuLabel>
      {children}
      {count > 3 && <span className="chat-menu-count">{count}</span>}
    </DropdownMenuLabel>
  );
}

/** Line two names where a branch's folder lives, without saying the branch again. */
function ownerFolder(path: string, branch: string) {
  const last = branch.split("/").at(-1) ?? branch;
  return path.endsWith(`/${last}`) ? path.slice(0, -last.length - 1) : path;
}

function WorktreeChoices({
  label,
  worktrees,
  recent,
  selected,
  pick,
}: {
  label: string;
  worktrees: readonly WorktreeFolder[];
  /** Folders a Chat started in, most recent first. */
  recent: readonly string[];
  selected: string | null;
  pick: (worktree: WorktreeFolder) => void;
}) {
  if (!worktrees.length) return null;
  const lastUse = ({ path }: WorktreeFolder) => {
    const at = recent.indexOf(path);
    return at < 0 ? recent.length : at;
  };
  return (
    <DropdownMenuGroup aria-label={label}>
      <GroupLabel count={worktrees.length}>{label}</GroupLabel>
      {[...worktrees]
        .sort((a, b) => lastUse(a) - lastUse(b))
        .map((worktree) => {
          const shown = withoutVerbatim(worktree.path);
          return (
            <DropdownMenuItem
              key={worktree.id}
              className="items-start"
              aria-label={`${worktree.branch} ${shown}`}
              aria-current={shown === selected || undefined}
              textValue={worktree.branch}
              onSelect={() => pick(worktree)}
            >
              <GitBranch aria-hidden="true" className="mt-0.5" />
              <FolderOption
                name={worktreeName(worktree.branch)}
                detail={
                  <PathText
                    path={ownerFolder(worktree.path, worktree.branch)}
                    tooltip={worktree.path}
                    layout="folder"
                  />
                }
                current={shown === selected}
              />
            </DropdownMenuItem>
          );
        })}
    </DropdownMenuGroup>
  );
}

/** Shared by New Chat and the action for replacing a missing folder. */
export function ChatFolderChoices({
  draft,
  unavailableFolder,
  onPick,
  onBrowseError,
}: {
  draft?: {
    folder: string | null;
    recent: string[];
    onScratch: () => void;
    worktrees: readonly WorktreeFolder[];
    tickets: readonly TicketRecord[];
    onWorktree: (worktree: WorktreeFolder) => void;
  };
  unavailableFolder?: string;
  onPick: (path: string) => void;
  onBrowseError: (reason: unknown) => void;
}) {
  const client = useChatClient();
  const [projects, setProjects] = useState<ProjectFolder[] | "failed" | null>(
    null,
  );
  useEffect(() => {
    let current = true;
    void client.listProjectFolders().then(
      (folders) => current && setProjects(folders),
      () => current && setProjects("failed"),
    );
    return () => {
      current = false;
    };
  }, [client]);

  const unavailable = unavailableFolder && withoutVerbatim(unavailableFolder);
  const projectFolders = Array.isArray(projects)
    ? projects.filter(({ path }) => withoutVerbatim(path) !== unavailable)
    : [];
  const selected = draft?.folder ? withoutVerbatim(draft.folder) : null;
  const worktreePaths = new Set(
    draft?.worktrees.map(({ path }) => withoutVerbatim(path)),
  );
  const recentPaths = draft
    ? [
        ...new Set([...(draft.folder ? [draft.folder] : []), ...draft.recent]),
      ].filter((path) => !worktreePaths.has(withoutVerbatim(path)))
    : [];

  return (
    <>
      {draft && (
        <>
          {draft.tickets.map(({ id, reference }) => {
            const linked = draft.worktrees.filter(
              ({ ticket_id }) => ticket_id === id,
            );
            return (
              linked.length > 0 && (
                <Fragment key={id}>
                  <WorktreeChoices
                    label={`Linked to ${reference}`}
                    worktrees={linked}
                    recent={draft.recent}
                    selected={selected}
                    pick={draft.onWorktree}
                  />
                  <DropdownMenuSeparator />
                </Fragment>
              )
            );
          })}
          {recentPaths.map((path) => {
            const shown = withoutVerbatim(path);
            const name = shown.split(/[\\/]/).filter(Boolean).at(-1) ?? shown;
            const parent = shown
              .slice(0, shown.lastIndexOf(name))
              .replace(/[\\/]$/, "");
            return (
              <DropdownMenuItem
                key={path}
                className="items-start"
                aria-current={shown === selected || undefined}
                onSelect={() => onPick(path)}
              >
                <Folder aria-hidden="true" className="mt-0.5" />
                <FolderOption
                  name={name}
                  detail={<small>{parent || shown}</small>}
                  current={shown === selected}
                />
              </DropdownMenuItem>
            );
          })}
          <DropdownMenuItem
            className="items-start"
            aria-current={selected === null || undefined}
            onSelect={draft.onScratch}
          >
            <FolderPlus aria-hidden="true" className="mt-0.5" />
            <FolderOption
              name={SCRATCH_FOLDER}
              detail={<small>A new empty folder kept by ticketd</small>}
              current={selected === null}
            />
          </DropdownMenuItem>
          <DropdownMenuSeparator />
        </>
      )}
      <DropdownMenuItem
        onSelect={() =>
          void client
            .pickFolder()
            .then((path) => path && onPick(path), onBrowseError)
        }
      >
        <FolderOpen aria-hidden="true" />
        Choose a folder…
      </DropdownMenuItem>
      {projectFolders.length > 0 ? (
        <>
          <DropdownMenuSeparator />
          <DropdownMenuGroup aria-label="Project folders">
            <GroupLabel count={projectFolders.length}>
              Project folders
            </GroupLabel>
            {projectFolders.map(({ project, path }) => {
              const shown = withoutVerbatim(path);
              return (
                <DropdownMenuItem
                  key={JSON.stringify([project.id, path])}
                  className="items-start"
                  aria-label={`${project.title} ${shown}`}
                  aria-current={shown === selected || undefined}
                  textValue={project.title}
                  onSelect={() => onPick(path)}
                >
                  <Folder aria-hidden="true" className="mt-0.5" />
                  <FolderOption
                    name={project.title}
                    detail={<PathText path={path} layout="folder" />}
                    current={shown === selected}
                  />
                </DropdownMenuItem>
              );
            })}
          </DropdownMenuGroup>
        </>
      ) : projects === null ? (
        <DropdownMenuLabel>Loading project folders…</DropdownMenuLabel>
      ) : projects === "failed" ? (
        <DropdownMenuLabel>Couldn’t load project folders</DropdownMenuLabel>
      ) : !draft ? (
        <DropdownMenuLabel>No other project folders</DropdownMenuLabel>
      ) : null}
      {draft &&
        draft.worktrees.some(
          ({ ticket_id }) => !draft.tickets.some(({ id }) => id === ticket_id),
        ) && (
          <>
            <DropdownMenuSeparator />
            <WorktreeChoices
              label="Worktrees"
              worktrees={draft.worktrees.filter(
                ({ ticket_id }) =>
                  !draft.tickets.some(({ id }) => id === ticket_id),
              )}
              recent={draft.recent}
              selected={selected}
              pick={draft.onWorktree}
            />
          </>
        )}
    </>
  );
}
