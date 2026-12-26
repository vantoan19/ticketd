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
import { ALL, useMemoryDraft } from "@/features/agents/memory-draft";
import type { AgentMemory, MemoryScope } from "@/features/agents/memory";
import type { Project } from "@/lib/api/client";

export function MemoryFields({
  draft,
  projects,
}: {
  draft: ReturnType<typeof useMemoryDraft>;
  projects?: readonly Project[] | undefined;
}) {
  const textId = useId();
  const scopeId = useId();
  const { text, setText, applies, setApplies } = draft;
  const offered = (projects ?? []).filter(
    (project) => !project.archived || project.id === applies,
  );
  return (
    <>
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
          <SelectItem value={ALL}>Across Projects</SelectItem>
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
    </>
  );
}

/** One fact and where it applies, with its own Save and Cancel. */
export function MemoryForm({
  projects,
  initial,
  onSave,
  onCancel,
}: {
  projects?: readonly Project[] | undefined;
  initial?: Pick<AgentMemory, "text" | "scope">;
  /** Resolves once it was saved or could not be. */
  onSave: (text: string, scope: MemoryScope) => Promise<unknown>;
  onCancel: () => void;
}) {
  const draft = useMemoryDraft(initial);
  const [saving, setSaving] = useState(false);
  return (
    <form
      className="agent-profile-field"
      onSubmit={(event) => {
        event.preventDefault();
        // A popover's form is still inside the page's: keep the event here.
        event.stopPropagation();
        // A second press would save it twice.
        if (saving || !draft.text.trim()) return;
        setSaving(true);
        void onSave(draft.text, draft.scope).finally(() => setSaving(false));
      }}
    >
      <MemoryFields draft={draft} projects={projects} />
      <div className="agent-home-actions">
        <Button
          type="submit"
          size="control"
          busy={saving}
          disabled={!draft.text.trim()}
        >
          Save
        </Button>
        <Button type="button" size="control" variant="ghost" onClick={onCancel}>
          Cancel
        </Button>
      </div>
    </form>
  );
}
