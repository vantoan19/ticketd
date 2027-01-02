import { useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { useStatusLine } from "@/components/ui/use-status-line";
import type { Project } from "@/lib/api/client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads/use-wrote";
import { RouteArt } from "../RouteArt";
import { readTemplate, type Template } from "../template-file";
import { BuilderPage } from "./BuilderPage";
import { draftsClient, useDrafts, type StoredDraft } from "./draft-client";
import { blankFile } from "./draft-model";
import "./builder.css";

/**
 * Building templates on the Templates page: "Build your own", a copy of a
 * template to change, and the drafts you have. `page` replaces the library while
 * one is open.
 */
export function useBuilder(projects: readonly Project[]) {
  const drafts = useDrafts();
  const [open, setOpen] = useState<StoredDraft | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [busy, setBusy] = useState(false);
  const wrote = useWrote();
  const line = useStatusLine();

  async function start(file: string) {
    if (busy) return;
    setBusy(true);
    setFailure(null);
    try {
      const saved = await draftsClient.save(null, file);
      setOpen(saved.draft);
      void wrote();
    } catch (reason) {
      setFailure(describeFailure(reason, "start a draft"));
    } finally {
      setBusy(false);
    }
  }

  async function remove(draft: StoredDraft) {
    setFailure(null);
    try {
      await draftsClient.remove(draft.id);
      void wrote();
      line.show({
        message: "Draft deleted",
        undo: async () => {
          await draftsClient.save(null, draft.file);
          await wrote();
        },
      });
    } catch (reason) {
      setFailure(describeFailure(reason, "delete the draft"));
    }
  }

  const build = () => void start(blankFile());
  const list = drafts.value ?? [];

  const shelf: ReactNode = (
    <>
      {failure && <FailureAlert failure={failure} />}
      {drafts.failure && (
        <FailureAlert failure={drafts.failure} onRetry={drafts.retry} />
      )}
      {list.length > 0 && (
        <section className="tpl-drafts" aria-label="Drafts">
          <h2 className="tpl-shelf-title">Drafts</h2>
          <ul className="covers">
            {list.map((draft) => {
              const template = readTemplate(draft.file);
              return (
                <li key={draft.id} className="tpl-draft-card">
                  <button
                    type="button"
                    className="cover"
                    onClick={() => setOpen(draft)}
                  >
                    <span className="cover-art">
                      <RouteArt template={template} />
                    </span>
                    <span className="cover-name">
                      <strong>{template.data.name}</strong>
                    </span>
                    <small>
                      {draft.missing.length ? "Not finished" : "Ready to use"}
                    </small>
                  </button>
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <IconButton
                        label={`More for the draft ${template.data.name}`}
                        size="icon-compact"
                      >
                        <DesktopIcon name="Ellipsis" size={14} />
                      </IconButton>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="end">
                      <DropdownMenuItem
                        variant="destructive"
                        onSelect={() => void remove(draft)}
                      >
                        <DesktopIcon name="Trash2" size={14} />
                        Delete draft
                      </DropdownMenuItem>
                    </DropdownMenuContent>
                  </DropdownMenu>
                </li>
              );
            })}
          </ul>
        </section>
      )}
    </>
  );

  return {
    page: open ? (
      <BuilderPage
        key={open.id}
        stored={list.find(({ id }) => id === open.id) ?? open}
        projects={projects}
        onBack={() => {
          setOpen(null);
          void wrote();
        }}
      />
    ) : null,
    shelf,
    action: (
      <Button
        type="button"
        variant="outline"
        size="compact"
        disabled={busy}
        onClick={build}
      >
        <DesktopIcon name="Plus" size={14} />
        Build your own
      </Button>
    ),
    tile: (
      <button type="button" className="cover" disabled={busy} onClick={build}>
        <span className="cover-art tpl-own-art" aria-hidden="true">
          <DesktopIcon name="Sparkles" size={24} />
        </span>
        <span className="cover-name">
          <strong>Build your own</strong>
        </span>
        <small>Start from nothing, or from what you have.</small>
      </button>
    ),
    /** A copy of a template to change, which leaves the template as it is. */
    customize: (template: Template) => (
      <Button
        type="button"
        variant="outline"
        size="compact"
        disabled={busy}
        onClick={() => void start(template.file)}
      >
        Customize
      </Button>
    ),
  };
}
