import { useId, useState } from "react";
import { ChevronDown, GitBranch, GitCommitHorizontal } from "lucide-react";
import { Button } from "@/components/ui/button";
import { ChoiceList } from "@/components/ui/choice-list";
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { IconButton } from "@/components/ui/icon-button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import type {
  NewWorktree,
  WorktreeBranchChoices,
} from "@/features/chats/client";

function refLabel(reference: string) {
  return reference.replace(/^refs\/(heads|remotes)\//, "");
}

function BranchFrom({
  choices,
  value,
  onChange,
}: {
  choices: WorktreeBranchChoices | null;
  value: string;
  onChange: (value: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const search = query.trim();
  const local = (choices?.local_branches ?? []).map((branch) => ({
    value: `refs/heads/${branch}`,
    label: branch,
    icon: <GitBranch aria-hidden />,
  }));
  const refs =
    choices && !local.some(({ value }) => value === choices.default_ref)
      ? [
          {
            value: choices.default_ref,
            label: refLabel(choices.default_ref),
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
    <Popover
      open={open && choices !== null}
      onOpenChange={(next) => {
        setOpen(next);
        if (next) setQuery("");
      }}
    >
      <PopoverTrigger asChild>
        <Button
          type="button"
          variant="outline"
          aria-label="Branch from"
          disabled={!choices}
          className="min-w-0 justify-start"
        >
          <GitBranch data-icon="inline-start" aria-hidden />
          <span className="min-w-0 flex-1 truncate text-left">
            {refLabel(value)}
          </span>
          <ChevronDown data-icon="inline-end" aria-hidden />
        </Button>
      </PopoverTrigger>
      <PopoverContent variant="list" align="start" aria-label="Branch from">
        <ChoiceList
          label="Starting branch or commit"
          groups={[
            ...matching.map((ref) => ({ ...ref, group: "Local refs" })),
            ...(commit
              ? [
                  {
                    value: commit,
                    label: `Commit ${commit}`,
                    icon: <GitCommitHorizontal aria-hidden />,
                  },
                ]
              : []),
          ]}
          selected={value}
          query={query}
          onQueryChange={setQuery}
          searchPlaceholder="Find a branch or enter a commit"
          onSelect={(reference) => {
            onChange(reference);
            setOpen(false);
          }}
          empty="No matching branch"
        />
      </PopoverContent>
    </Popover>
  );
}

export function WorktreeControls({
  choices,
  options,
  enabled,
  disabled,
  onToggle,
  onOptions,
}: {
  choices: WorktreeBranchChoices | null;
  options: NewWorktree;
  enabled: boolean;
  disabled: boolean;
  onToggle: (enabled: boolean) => void;
  onOptions: (options: NewWorktree) => void;
}) {
  const branchName = useId();
  return (
    <>
      <label className="flex items-center gap-1.5 whitespace-nowrap">
        <input
          type="checkbox"
          checked={enabled}
          disabled={disabled}
          onChange={(event) => onToggle(event.currentTarget.checked)}
        />
        New worktree
      </label>
      {enabled && (
        <Popover>
          <PopoverTrigger asChild>
            <IconButton
              label="Worktree options"
              variant="ghost"
              size="icon-xs"
              disabled={disabled}
            >
              <GitBranch aria-hidden />
            </IconButton>
          </PopoverTrigger>
          <PopoverContent aria-label="Worktree options">
            <FieldGroup>
              <Field>
                <span className="text-sm font-medium">Branch from</span>
                <BranchFrom
                  choices={choices}
                  value={options.base_ref}
                  onChange={(base_ref) => onOptions({ ...options, base_ref })}
                />
              </Field>
              <Field>
                <FieldLabel htmlFor={branchName}>Branch name</FieldLabel>
                <Input
                  id={branchName}
                  spellCheck={false}
                  value={options.branch}
                  onChange={(event) =>
                    onOptions({ ...options, branch: event.currentTarget.value })
                  }
                />
              </Field>
            </FieldGroup>
          </PopoverContent>
        </Popover>
      )}
    </>
  );
}
