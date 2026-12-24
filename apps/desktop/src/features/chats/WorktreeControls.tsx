import { useId, useLayoutEffect, useRef, useState } from "react";
import {
  ArrowLeft,
  ChevronDown,
  GitBranch,
  GitCommitHorizontal,
} from "@/features/chats/icons";
import { Button } from "@/components/ui/button";
import { ChoiceList } from "@/components/ui/choice-list";
import { FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { IconButton } from "@/components/ui/icon-button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Tooltip } from "@/components/ui/tooltip";
import { useCompactChatPicker } from "@/features/chats/compact-picker";
import type {
  NewWorktree,
  WorktreeBranchChoices,
} from "@/features/chats/client";

function refLabel(reference: string) {
  return reference.replace(/^refs\/(heads|remotes)\//, "");
}

function WorktreeRefs({
  choices,
  value,
  onChange,
}: {
  choices: WorktreeBranchChoices | null;
  value: string;
  onChange: (value: string) => void;
}) {
  const [query, setQuery] = useState("");
  const search = query.trim();
  const local = (choices?.local_branches ?? []).map((branch) => {
    const ref = `refs/heads/${branch}`;
    return {
      value: ref,
      label: branch,
      ...(ref === choices?.default_ref && { meta: "Default" }),
      icon: <GitBranch aria-hidden />,
    };
  });
  const refs =
    choices && !local.some(({ value }) => value === choices.default_ref)
      ? [
          {
            value: choices.default_ref,
            label: refLabel(choices.default_ref),
            meta: "Default",
            icon: <GitBranch aria-hidden />,
          },
          ...local,
        ]
      : local;
  const matching = refs.filter(({ label }) =>
    label.toLowerCase().includes(search.toLowerCase()),
  );
  const commit = /^[0-9a-f]{4,64}$/i.test(search) ? search : "";
  return (
    <ChoiceList
      label="Starting branch or commit"
      groups={[
        ...matching.map((ref) => ({ ...ref, group: "Local branches" })),
        ...(commit
          ? [
              {
                value: commit,
                label: commit,
                group: "Commit",
                icon: <GitCommitHorizontal aria-hidden />,
              },
            ]
          : []),
      ]}
      selected={value}
      query={query}
      onQueryChange={setQuery}
      searchPlaceholder="Find a branch or enter a commit"
      onSelect={onChange}
      empty="No matching branch"
      wrapLabels
    />
  );
}

export function WorktreeToggle({
  options,
  enabled,
  disabled,
  onToggle,
}: {
  options: NewWorktree;
  enabled: boolean;
  disabled: boolean;
  onToggle: (enabled: boolean) => void;
}) {
  const baseName = refLabel(options.base_ref).split("/").at(-1);
  const worktreeLabel = enabled ? options.branch.trim() || baseName : "Off";
  return (
    <label className="worktree-chip" data-active={enabled ? "" : undefined}>
      <input
        type="checkbox"
        aria-label="New worktree"
        className="sr-only"
        checked={enabled}
        disabled={disabled}
        onChange={(event) => onToggle(event.currentTarget.checked)}
      />
      <GitBranch aria-hidden />
      <span className="truncate">
        <span className="worktree-chip-prefix">Worktree · </span>
        {worktreeLabel}
      </span>
    </label>
  );
}

export function WorktreeOptions({
  choices,
  options,
  disabled,
  onOptions,
}: {
  choices: WorktreeBranchChoices | null;
  options: NewWorktree;
  disabled: boolean;
  onOptions: (options: NewWorktree) => void;
}) {
  const branchName = useId();
  const compact = useCompactChatPicker();
  const [choosingRef, setChoosingRef] = useState(false);
  const branchFrom = useRef<HTMLButtonElement>(null);
  const returning = useRef(false);
  const base = refLabel(options.base_ref);
  const baseName = base.slice(base.lastIndexOf("/") + 1);

  function showOptions() {
    returning.current = true;
    setChoosingRef(false);
  }

  useLayoutEffect(() => {
    if (!choosingRef && returning.current) {
      returning.current = false;
      branchFrom.current?.focus();
    }
  }, [choosingRef]);

  return (
    <Popover
      onOpenChange={(open) => {
        if (!open) setChoosingRef(false);
      }}
    >
      <Tooltip content={`Branch from ${base}`}>
        <PopoverTrigger asChild>
          <Button
            type="button"
            variant="ghost"
            size="compact"
            className="max-w-40 min-w-0 shrink"
            aria-label={`Worktree options: From ${baseName}`}
            aria-description={baseName === base ? undefined : base}
            disabled={disabled}
          >
            <GitBranch aria-hidden />
            <span className="truncate">From {baseName}</span>
            <ChevronDown aria-hidden />
          </Button>
        </PopoverTrigger>
      </Tooltip>
      <PopoverContent
        align="start"
        side={compact ? "top" : "bottom"}
        {...(compact && { collisionBoundary: [], collisionPadding: 8 })}
        variant={choosingRef ? "list" : compact ? "form-footer" : "form"}
        className="w-72"
        aria-label={choosingRef ? "Branch from" : "Worktree options"}
        onEscapeKeyDown={(event) => {
          if (event.isComposing || event.keyCode === 229) {
            event.preventDefault();
          } else if (choosingRef) {
            event.preventDefault();
            showOptions();
          }
        }}
      >
        {choosingRef ? (
          <>
            <div className="flex items-center gap-1 text-sm font-medium">
              <IconButton
                label="Back to worktree options"
                size="icon-xs"
                onClick={showOptions}
              >
                <ArrowLeft aria-hidden />
              </IconButton>
              Branch from
            </div>
            <WorktreeRefs
              choices={choices}
              value={options.base_ref}
              onChange={(base_ref) => {
                onOptions({ ...options, base_ref });
                showOptions();
              }}
            />
          </>
        ) : (
          <div
            className={
              compact ? "flex flex-col gap-3 p-2" : "flex flex-col gap-4"
            }
          >
            <div
              role="group"
              className={
                compact ? "flex flex-col gap-1" : "flex flex-col gap-2"
              }
            >
              <span className="text-sm font-medium">Branch from</span>
              <Button
                ref={branchFrom}
                type="button"
                variant="outline"
                aria-label="Branch from"
                aria-description={base}
                disabled={!choices}
                className="min-w-0 justify-start"
                onClick={() => setChoosingRef(true)}
              >
                <GitBranch data-icon="inline-start" aria-hidden />
                <span className="min-w-0 flex-1 truncate text-left">
                  {base}
                </span>
                <ChevronDown data-icon="inline-end" aria-hidden />
              </Button>
            </div>
            <div
              role="group"
              className={
                compact ? "flex flex-col gap-1" : "flex flex-col gap-2"
              }
            >
              <FieldLabel htmlFor={branchName}>Branch name</FieldLabel>
              <Input
                id={branchName}
                spellCheck={false}
                value={options.branch}
                onChange={(event) =>
                  onOptions({
                    ...options,
                    branch: event.currentTarget.value,
                  })
                }
              />
            </div>
          </div>
        )}
      </PopoverContent>
    </Popover>
  );
}
