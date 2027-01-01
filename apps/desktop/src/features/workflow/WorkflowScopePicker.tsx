import { useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { ChoiceList } from "@/components/ui/choice-list";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectSeparator,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Tooltip } from "@/components/ui/tooltip";
import { preserveNewerFocus } from "@/components/ui/use-focus-return";
import type { Project } from "@/lib/api/client";

// The list needs string keys. Only actual Project IDs leave this control.
const WORKSPACE = "workspace";

function scopeChoices(projects: Project[]) {
  const places = projects.map(({ id, name, path, paths, remote }) => ({
    id,
    name,
    folder: path || paths[0],
    remote,
  }));
  const byName = new Map<string, typeof places>();
  for (const place of places) {
    const key = place.name.toLowerCase();
    const sameName = byName.get(key);
    if (sameName) sameName.push(place);
    else byName.set(key, [place]);
  }
  return places
    .sort((a, b) => a.name.localeCompare(b.name))
    .map(({ id, name, folder, remote }) => {
      const sameName = byName.get(name.toLowerCase())!;
      const ambiguous = sameName.length > 1 || name.toLowerCase() === WORKSPACE;
      const detail = ambiguous
        ? ([folder, remote].find(
            (value) =>
              value &&
              sameName.every(
                (other) =>
                  other.id === id ||
                  ![other.folder, other.remote, other.id].includes(value),
              ),
          ) ?? id)
        : undefined;
      return {
        value: `project:${id}`,
        label: detail ? `${name} — ${detail}` : name,
        icon: <DesktopIcon name="Folder" size={14} />,
      };
    });
}

export function WorkflowScopePicker({
  projects,
  project,
  onSelect,
}: {
  projects: Project[];
  project: Project | undefined;
  onSelect: (projectId: string | undefined) => void;
}) {
  const [open, setOpen] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const picked = useRef(false);
  const current = project ? `project:${project.id}` : WORKSPACE;
  const workspace = {
    value: WORKSPACE,
    label: "Workspace",
    icon: <DesktopIcon name="Globe" size={14} />,
  };
  const projectChoices = scopeChoices(projects);
  const name =
    projectChoices.find(({ value }) => value === current)?.label ??
    workspace.label;
  const label = `Workflow settings for ${name}`;
  const pick = (value: string) =>
    onSelect(projects.find(({ id }) => `project:${id}` === value)?.id);
  function restoreAfterPick(event: Event) {
    if (!picked.current) return;
    picked.current = false;
    if (preserveNewerFocus(event)) return;
    event.preventDefault();
    trigger.current?.focus({ preventScroll: true });
  }
  const currentLabel = (
    <>
      <DesktopIcon name={project ? "Folder" : "Globe"} size={14} />
      <Tooltip
        content={name}
        overflowOnly
        focusTarget={(label) => label.closest("button")}
      >
        <span className="min-w-0 truncate">{name}</span>
      </Tooltip>
    </>
  );

  if (projects.length === 0)
    return (
      <span
        data-wf-scope-trigger=""
        className="flex min-w-0 items-center gap-2 text-sm"
      >
        {currentLabel}
      </span>
    );

  if (projects.length <= 4)
    return (
      <Select
        value={current}
        onValueChange={(value) => {
          picked.current = true;
          pick(value);
        }}
      >
        <SelectTrigger
          ref={trigger}
          size="compact"
          aria-label={label}
          data-focus-target=""
          data-wf-scope-trigger=""
        >
          <SelectValue>{currentLabel}</SelectValue>
        </SelectTrigger>
        <SelectContent
          position="popper"
          align="start"
          data-wf-scope-options=""
          onCloseAutoFocus={restoreAfterPick}
        >
          <SelectItem value={WORKSPACE}>
            {workspace.icon}
            {workspace.label}
          </SelectItem>
          <SelectSeparator />
          <SelectGroup>
            <SelectLabel>Projects</SelectLabel>
            {projectChoices.map(({ value, label, icon }) => (
              <SelectItem key={value} value={value}>
                {icon}
                <span className="wf-scope-name">{label}</span>
              </SelectItem>
            ))}
          </SelectGroup>
        </SelectContent>
      </Select>
    );

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button
          ref={trigger}
          type="button"
          variant="outline"
          size="compact"
          aria-label={label}
          data-focus-target=""
          data-wf-scope-trigger=""
        >
          {currentLabel}
          <DesktopIcon name="ChevronDown" size={14} />
        </Button>
      </PopoverTrigger>
      <PopoverContent
        variant="list"
        align="start"
        aria-label="Workflow scope"
        onCloseAutoFocus={restoreAfterPick}
      >
        <ChoiceList
          label="Search projects"
          groups={[
            { choices: [workspace] },
            { heading: "Projects", choices: projectChoices },
          ]}
          selected={current}
          searchPlaceholder="Search projects"
          unmatched="No matches"
          wrapLabels
          onSelect={(value) => {
            picked.current = true;
            pick(value);
            setOpen(false);
          }}
        />
      </PopoverContent>
    </Popover>
  );
}
