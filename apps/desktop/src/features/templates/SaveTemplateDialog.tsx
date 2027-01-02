import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { useStatusLine } from "@/components/ui/use-status-line";
import type { Project } from "@/lib/api/client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { plural } from "@/lib/format";
import { useWrote } from "@/lib/workspace-reads/use-wrote";
import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import { countParts, readTemplate } from "./template-file";
import { useShareTemplate } from "./use-share";
import {
  fileName,
  yoursClient,
  type BuiltTemplate,
  type TemplateOf,
} from "./yours-api";
import "./yours.css";

const ICONS = {
  link: "Link",
  folder: "FolderOpen",
  address: "Mail",
  key: "KeyRound",
} as const;

const KINDS = {
  link: "Link",
  folder: "Folder",
  address: "Address",
  key: "Key",
};

const EVERYTHING = "everything";

/** Makes one of your templates. What may be private is left out until you keep it. */
export function SaveTemplateDialog({
  projects,
  onClose,
  onSaved,
}: {
  projects: readonly Project[];
  onClose: () => void;
  onSaved: () => void;
}) {
  const setup = useWorkflowSetup();
  const types = setup.value?.ticket_types ?? [];
  const live = projects.filter(({ archived }) => !archived);
  const [from, setFrom] = useState(EVERYTHING);
  const [typed, setName] = useState<string | null>(null);
  const [audience, setAudience] = useState("");
  const [author, setAuthor] = useState("");
  const [keep, setKeep] = useState<string[]>([]);
  const [seeing, setSeeing] = useState(false);
  const [built, setBuilt] = useState<BuiltTemplate | null>(null);
  // Which request the shown file answers: nothing older is saved.
  const [answered, setAnswered] = useState("");
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [busy, setBusy] = useState(false);
  const [tries, setTries] = useState(0);
  const wrote = useWrote();
  const line = useStatusLine();
  const share = useShareTemplate();

  const [kind, id] = from.split(":", 2);
  const type = kind === "type" ? types.find((entry) => entry.id === id) : null;
  const project = kind === "project" ? live.find((p) => p.id === id) : null;
  const name = typed ?? type?.name ?? project?.name ?? "My setup";
  const source: TemplateOf = type
    ? { kind: "type", name: type.name }
    : project
      ? { kind: "project", id: project.id }
      : { kind: "everything" };
  const request = JSON.stringify({
    source,
    name: name.trim(),
    audience: audience.trim() || null,
    author: author.trim() || "Not given",
    keep,
  });
  const unnamed = !name.trim();
  // An older file can still hold a text that was unchecked since.
  const outdated = answered !== request;

  useEffect(() => {
    if (unnamed) return;
    let current = true;
    yoursClient.build(JSON.parse(request)).then(
      (next) => {
        if (!current) return;
        setBuilt(next);
        setAnswered(request);
        setFailure(null);
      },
      (reason: unknown) => {
        if (current)
          setFailure(describeFailure(reason, "read what the template holds"));
      },
    );
    return () => {
      current = false;
    };
  }, [request, unnamed, tries]);

  async function submit() {
    if (!built || busy || outdated) return;
    setBusy(true);
    setFailure(null);
    try {
      await yoursClient.keep(built.file);
      void wrote();
      const saved = built.file;
      line.show({
        message: `Saved ${name.trim()} to Yours`,
        action: {
          label: "Share…",
          run: () => share(name.trim(), saved),
        },
      });
      onSaved();
    } catch (reason) {
      setFailure(describeFailure(reason, "save the template"));
    } finally {
      setBusy(false);
    }
  }

  const counts = built && countParts(readTemplate(built.file));

  return (
    <DialogShell
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title={seeing ? fileName(name) : "Save as template"}
      description={
        seeing
          ? "All that is in the template. You can share this file."
          : "It stays on this computer until you share its file."
      }
      primaryLabel="Save template"
      blockedReason={
        unnamed
          ? "Give it a name."
          : outdated && failure
            ? "Couldn’t read what it holds."
            : !built
              ? "Reading what it holds."
              : null
      }
      busy={busy || (!unnamed && built !== null && outdated && !failure)}
      onSubmit={() => void submit()}
      error={
        failure && (
          <FailureAlert
            failure={failure}
            {...(outdated && {
              onRetry: () => {
                setFailure(null);
                setTries(tries + 1);
              },
            })}
          />
        )
      }
      footerLeading={
        <Button
          type="button"
          variant="ghost"
          size="sm"
          disabled={!built}
          onClick={() => setSeeing(!seeing)}
        >
          {seeing && <DesktopIcon name="ArrowLeft" size={14} />}
          {seeing ? "Back" : "See the file"}
        </Button>
      }
    >
      {seeing ? (
        <pre className="tpl-file q-scroll" tabIndex={0} aria-label="The file">
          {built?.file}
        </pre>
      ) : (
        <div className="tpl-save">
          <label className="tpl-save-field">
            <span>What to save</span>
            <Select
              value={from}
              onValueChange={(value) => {
                setFrom(value);
                setName(null);
                setKeep([]);
              }}
            >
              <SelectTrigger aria-label="What to save">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value={EVERYTHING}>Everything</SelectItem>
                {types.map((entry) => (
                  <SelectItem key={entry.id} value={`type:${entry.id}`}>
                    Ticket type: {entry.name}
                  </SelectItem>
                ))}
                {live.map((entry) => (
                  <SelectItem key={entry.id} value={`project:${entry.id}`}>
                    Project: {entry.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </label>
          <label className="tpl-save-field">
            <span>Name</span>
            <Input
              value={name}
              onChange={(event) => setName(event.target.value)}
            />
          </label>
          <label className="tpl-save-field">
            <span>What it’s for</span>
            <Input
              value={audience}
              onChange={(event) => setAudience(event.target.value)}
            />
          </label>
          <label className="tpl-save-field">
            <span>Made by</span>
            <Input
              value={author}
              placeholder="Not given"
              onChange={(event) => setAuthor(event.target.value)}
            />
          </label>

          {built && built.found.length > 0 && (
            <section className="tpl-save-part">
              <p className="tpl-save-note">
                These may be private, so they are left out. Check one to keep
                it.
              </p>
              <ul className="tpl-private">
                {built.found.map((entry) => (
                  <li key={entry.text}>
                    <label>
                      <input
                        type="checkbox"
                        aria-label={`Keep ${entry.text}`}
                        checked={keep.includes(entry.text)}
                        onChange={(event) =>
                          setKeep(
                            event.target.checked
                              ? [...keep, entry.text]
                              : keep.filter((text) => text !== entry.text),
                          )
                        }
                      />
                      <DesktopIcon name={ICONS[entry.kind]} size={14} />
                      <span className="sr-only">{KINDS[entry.kind]}</span>
                      <code data-out={!keep.includes(entry.text) || undefined}>
                        {entry.text}
                      </code>
                      <small>{entry.places.join(", ")}</small>
                    </label>
                  </li>
                ))}
              </ul>
            </section>
          )}

          <section className="tpl-save-part">
            {counts && (
              <>
                <p className="tpl-save-note">What’s inside</p>
                <p className="tpl-save-counts">
                  {[
                    plural(counts.types, "type"),
                    plural(counts.workflows, "workflow"),
                    plural(counts.fields, "field"),
                    plural(counts.tags, "tag"),
                    plural(counts.instructions, "instruction"),
                    plural(counts.agents, "Agent"),
                  ].join(" · ")}
                </p>
              </>
            )}
            <p className="tpl-save-note">
              Its Agents can only read at first. Your tickets, Projects, files,
              sign-ins and Chats are never in a template.
            </p>
            <p className="tpl-save-note">
              ticketd can miss something private in your texts. See the file
              before you share it.
            </p>
          </section>
        </div>
      )}
    </DialogShell>
  );
}
