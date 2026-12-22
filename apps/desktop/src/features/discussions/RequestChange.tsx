/** Asking a saved Agent to change the Document or the code a discussion is about. */
import { useEffect, useRef, useState, type FormEvent } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { SegmentedControl } from "@/components/ui/segmented-control";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import { agentsClient, type Agent } from "@/features/agents/client";
import { changes, type ChangeTarget } from "@/lib/api/discussion-changes";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";

export function RequestChange({
  discussionId,
  documentId,
  onSaved,
  onCancel,
}: {
  discussionId: string;
  documentId: string;
  onSaved: () => void;
  onCancel: () => void;
}) {
  const [agents, setAgents] = useState<Agent[] | null>(null);
  const [agentId, setAgentId] = useState("");
  const [words, setWords] = useState("");
  const [inFolder, setInFolder] = useState(false);
  const [folder, setFolder] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const request = useRef<{ key: string; id: string } | null>(null);

  useEffect(() => {
    agentsClient.list().then(
      (found) => {
        setAgents(found);
        setAgentId(found[0]?.id ?? "");
      },
      (reason: unknown) =>
        setFailure(describeFailure(reason, "load your Agents")),
    );
  }, []);

  const target: ChangeTarget | null = !inFolder
    ? { kind: "document", id: documentId }
    : folder
      ? { kind: "folder", path: folder }
      : null;

  const chooseFolder = async () => {
    const chosen = await openDialog({ directory: true });
    if (typeof chosen === "string") setFolder(chosen);
  };

  const send = async (event: FormEvent) => {
    event.preventDefault();
    const question = words.trim();
    if (busy || !question || !agentId || !target) return;
    // The same words to the same place are the same request, however often sent.
    const key = JSON.stringify([agentId, question, target]);
    if (request.current?.key !== key)
      request.current = { key, id: crypto.randomUUID() };
    setBusy(true);
    setFailure(null);
    try {
      await changes.request({
        request_id: request.current.id,
        discussion_id: discussionId,
        agent_id: agentId,
        question,
        excluded: [],
        target,
      });
      onSaved();
    } catch (reason) {
      setFailure(
        describeFailure(reason, "send the request", { readable: true }),
      );
    }
    setBusy(false);
  };

  return (
    <form className="document-discussions-composer" onSubmit={send}>
      {agents?.length === 0 ? (
        <p role="status">Create an Agent first, then ask it for the change.</p>
      ) : (
        <Select value={agentId} onValueChange={setAgentId}>
          <SelectTrigger size="sm" aria-label="Agent">
            <SelectValue>
              {agents?.find((agent) => agent.id === agentId)?.name}
            </SelectValue>
          </SelectTrigger>
          <SelectContent>
            {agents?.map((agent) => (
              <SelectItem key={agent.id} value={agent.id}>
                {agent.name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
      <Textarea
        aria-label="Change to make"
        className="min-h-16"
        value={words}
        onChange={(event) => setWords(event.target.value)}
      />
      <SegmentedControl
        aria-label="What to change"
        value={inFolder ? "folder" : "document"}
        onValueChange={(value) => setInFolder(value === "folder")}
        options={[
          { value: "document", label: "This Document" },
          { value: "folder", label: "Code in a folder" },
        ]}
      />
      {inFolder && (
        <>
          {folder && <p>{folder}</p>}
          <Button
            type="button"
            variant="outline"
            size="compact"
            onClick={() => void chooseFolder()}
          >
            Choose folder
          </Button>
        </>
      )}
      {failure && <FailureAlert size="compact" failure={failure} />}
      <Button
        type="submit"
        size="compact"
        disabled={busy || !words.trim() || !agentId || !target}
      >
        Send request
      </Button>
      <Button type="button" variant="ghost" size="compact" onClick={onCancel}>
        Cancel
      </Button>
    </form>
  );
}
