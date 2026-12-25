import { useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import { PaneHeader } from "@/components/ui/list-header";
import { artifacts, type ArtifactView } from "@/lib/api/artifacts";
import { compactAgo } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import { fileIcon, roleLabel, typeNames } from "./artifact-words";
import { ArtifactThumb, type ThumbSource } from "./ArtifactThumb";
import { useArtifactWrite } from "./use-artifact-write";

function Section({ name, children }: { name: string; children: ReactNode }) {
  const [open, setOpen] = useState(true);
  return (
    <section className="artifact-section">
      <h3>
        <button
          type="button"
          aria-expanded={open}
          onClick={() => setOpen((value) => !value)}
        >
          <DesktopIcon name={open ? "ChevronDown" : "ChevronRight"} size={13} />
          {name}
        </button>
      </h3>
      {open && <div>{children}</div>}
    </section>
  );
}

const linkIcons = {
  ticket: "CircleDot",
  plan: "Layers",
  document: "FileText",
} as const;

export interface ArtifactLinkTargets {
  ticket: (reference: string) => void;
  plan: (id: string) => void;
  document: (id: string) => void;
}

function Rename({
  view,
  onClose,
}: {
  view: ArtifactView;
  onClose: () => void;
}) {
  const [title, setTitle] = useState(view.title);
  const { write, failure } = useArtifactWrite();
  const [busy, setBusy] = useState(false);
  return (
    <DialogShell
      open
      onOpenChange={(open) => !open && onClose()}
      size="sm"
      title="Rename Artifact"
      primaryLabel="Save"
      blockedReason={title.trim() ? null : ""}
      busy={busy}
      error={failure && <FailureAlert size="compact" failure={failure} />}
      onSubmit={() => {
        setBusy(true);
        void write(() =>
          artifacts.edit(view.id, {
            title: title.trim(),
            summary: null,
            add_tags: [],
            remove_tags: [],
          }),
        ).then((saved) => {
          setBusy(false);
          if (saved) onClose();
        });
      }}
    >
      <label className="artifact-field">
        Artifact title
        <Input
          value={title}
          onChange={(event) => setTitle(event.target.value)}
        />
      </label>
    </DialogShell>
  );
}

export function ArtifactDetails({
  view,
  cover,
  member,
  knownTags,
  retrying,
  links,
  onKeepOpen,
  onMember,
  onVersion,
  onHistory,
  onRetry,
  narrow,
  onClose,
}: {
  view: ArtifactView;
  /** The picture the library shows for this Artifact. */
  cover: ThumbSource;
  member: string | null;
  knownTags: string[];
  retrying: boolean;
  links: ArtifactLinkTargets;
  /** Stay on this Artifact when a change takes it out of the library's list. */
  onKeepOpen: () => void;
  onMember: (name: string | null) => void;
  onVersion: (version: string | null) => void;
  onHistory: () => void;
  onRetry: () => void;
  /** The panel covers the whole page, so it takes focus. */
  narrow: boolean;
  onClose: () => void;
}) {
  const now = useNow();
  const [renaming, setRenaming] = useState(false);
  const { write, failure, retry } = useArtifactWrite();
  const age = compactAgo(view.updated_at, now);
  const missing = view.files.filter((file) => file.missing !== null);
  const tags = [...new Set([...view.tags, ...knownTags])].sort();
  return (
    <aside className="artifacts-details" aria-label="Artifact details">
      <PaneHeader
        title="Artifact details"
        titleLevel={2}
        actions={
          <IconButton
            label="Close Artifact details"
            autoFocus={narrow}
            onClick={onClose}
          >
            <DesktopIcon name="X" />
          </IconButton>
        }
      />
      <div className="artifact-info">
        <div className="artifact-info-title">
          <ArtifactThumb
            type={view.artifact_type}
            primary={view.files.find((file) => file.primary)?.filename}
            thumbnail={cover}
          />
          <div>
            <button type="button" onClick={() => setRenaming(true)}>
              <b>{view.title}</b>
              <DesktopIcon name="Pencil" size={13} />
              <span className="sr-only">Rename Artifact</span>
            </button>
            {view.summary && <p>{view.summary}</p>}
          </div>
        </div>
        {failure && (
          <FailureAlert
            size="compact"
            failure={failure}
            onRetry={() => void retry()}
          />
        )}
        <Section name="Artifact">
          <dl className="artifact-facts">
            <dt>Type</dt>
            <dd>{typeNames[view.artifact_type]}</dd>
            <dt>Tag</dt>
            <dd>
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <button type="button" className="artifact-pick is-fact">
                    <span className="sr-only">Workspace tag: </span>
                    <span className="truncate">
                      {view.tags.join(", ") || "None"}
                    </span>
                    <DesktopIcon name="ChevronDown" size={13} />
                  </button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="start">
                  {tags.map((tag) => (
                    <DropdownMenuCheckboxItem
                      key={tag}
                      checked={view.tags.includes(tag)}
                      onCheckedChange={(checked) =>
                        void write(() =>
                          artifacts.edit(view.id, {
                            title: null,
                            summary: null,
                            add_tags: checked ? [tag] : [],
                            remove_tags: checked ? [] : [tag],
                          }),
                        )
                      }
                    >
                      {tag}
                    </DropdownMenuCheckboxItem>
                  ))}
                </DropdownMenuContent>
              </DropdownMenu>
            </dd>
            <dt>Created by</dt>
            <dd>{view.created_by ?? "You"}</dd>
            <dt>Updated</dt>
            <dd>{age === "now" ? "Just now" : `${age} ago`}</dd>
            <dt>Current</dt>
            <dd>
              <button
                type="button"
                className="artifact-fact-link"
                aria-label="Open current version"
                onClick={() => onVersion(null)}
              >
                v{view.current_number}
                <DesktopIcon name="ArrowUpRight" size={14} />
              </button>
            </dd>
            {view.approved && (
              <>
                <dt>Approved</dt>
                <dd>
                  <button
                    type="button"
                    className="artifact-fact-link"
                    aria-label="Open latest approved version"
                    onClick={() => onVersion(view.approved?.version_id ?? null)}
                  >
                    v{view.approved.number}
                    <span className="artifact-approved">
                      <DesktopIcon name="CircleCheck" size={14} />
                    </span>
                  </button>
                </dd>
              </>
            )}
          </dl>
        </Section>
        <Section name={`Files in v${view.number}`}>
          {view.files.map((file) => {
            const shown = member ? file.name === member : file.primary;
            return (
              <button
                key={file.name}
                type="button"
                className="artifact-row"
                aria-current={shown ? "true" : undefined}
                onClick={() => onMember(file.primary ? null : file.name)}
              >
                <DesktopIcon name={fileIcon(file.filename)} />
                <span className="artifact-row-name">{file.name}</span>
                <span
                  className="artifact-row-end"
                  data-missing={file.missing !== null || undefined}
                >
                  {file.missing !== null
                    ? "Missing"
                    : roleLabel(file.role, file.primary)}
                </span>
              </button>
            );
          })}
          {missing.length > 0 && (
            <div className="artifact-repair" role="status">
              <DesktopIcon name="TriangleAlert" />
              {retrying
                ? `Getting ${missing[0]?.filename}…`
                : "Incomplete version"}
              {!retrying && (
                <Button variant="outline" size="compact" onClick={onRetry}>
                  Retry
                </Button>
              )}
            </div>
          )}
        </Section>
        <Section name="Linked work">
          {view.links.map((link) => (
            <button
              key={`${link.kind} ${link.record}`}
              type="button"
              className="artifact-row"
              onClick={() => links[link.kind](link.record)}
            >
              <DesktopIcon name={linkIcons[link.kind]} />
              <span className="artifact-row-name">{link.label}</span>
              <DesktopIcon name="ArrowUpRight" size={14} />
            </button>
          ))}
          {view.links.length === 0 && (
            <p className="artifact-none">No ticket or Plan linked</p>
          )}
        </Section>
        <Section name="Actions">
          <button type="button" className="artifact-row" onClick={onHistory}>
            <DesktopIcon name="History" />
            <span className="artifact-row-name">Version history</span>
          </button>
          <button
            type="button"
            className="artifact-row"
            onClick={() =>
              void write(() => artifacts.setFavorite(view.id, !view.favorite))
            }
          >
            <DesktopIcon name="Star" />
            <span className="artifact-row-name">
              {view.favorite ? "Remove from favorites" : "Add to favorites"}
            </span>
          </button>
          <button
            type="button"
            className="artifact-row"
            onClick={() => {
              onKeepOpen();
              void write(() => artifacts.setArchived(view.id, !view.archived));
            }}
          >
            <DesktopIcon name="Archive" />
            <span className="artifact-row-name">
              {view.archived ? "Restore from archive" : "Archive"}
            </span>
          </button>
        </Section>
      </div>
      {renaming && <Rename view={view} onClose={() => setRenaming(false)} />}
    </aside>
  );
}
