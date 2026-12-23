import { useId, useState } from "react";
import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import type { MemoryScope } from "@/features/agents/memory";
import type { Project } from "@/lib/api/client";

const ALL = "all";

/** One fact and where it applies. */
export function MemoryForm({
  projects,
  initial,
  onSave,
  onCancel,
}: {
  projects?: readonly Project[] | undefined;
  initial?: { text: string; scope: MemoryScope | null };
  onSave: (text: string, scope: MemoryScope) => void;
  onCancel: () => void;
}) {
  const textId = useId();
  const scopeId = useId();
  const [text, setText] = useState(initial?.text ?? "");
  const [applies, setApplies] = useState(
    initial?.scope?.kind === "project" ? initial.scope.project_id : ALL,
  );
  const offered = (projects ?? []).filter(
    (project) => !project.archived || project.id === applies,
  );
  return (
    <form
      className="agent-field"
      onSubmit={(event) => {
        event.preventDefault();
        // A popover's form is still inside the page's: keep the event here.
        event.stopPropagation();
        if (!text.trim()) return;
        onSave(
          text,
          applies === ALL
            ? { kind: "all_projects" }
            : { kind: "project", project_id: applies },
        );
      }}
    >
      <Label htmlFor={textId}>Memory</Label>
      <Textarea
        id={textId}
        autoFocus
        maxLength={1000}
        value={text}
        onChange={(event) => setText(event.target.value)}
      />
      <Label htmlFor={scopeId}>Applies to</Label>
      <Select value={applies} onValueChange={setApplies}>
        <SelectTrigger id={scopeId}>
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectItem value={ALL}>All Projects</SelectItem>
          {offered.map((project) => (
            <SelectItem key={project.id} value={project.id}>
              {project.name}
            </SelectItem>
          ))}
          {applies !== ALL &&
            !offered.some((project) => project.id === applies) && (
              <SelectItem value={applies}>
                Project not on this computer
              </SelectItem>
            )}
        </SelectContent>
      </Select>
      <div className="agent-home-actions">
        <Button type="submit" size="sm" disabled={!text.trim()}>
          Save
        </Button>
        <Button type="button" size="sm" variant="ghost" onClick={onCancel}>
          Cancel
        </Button>
      </div>
    </form>
  );
}
