import { useCallback, useLayoutEffect, useState } from "react";
import { GripVertical, Plus, Search } from "@/features/settings/icons";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import { Tooltip } from "@/components/ui/tooltip";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import {
  SettingsList,
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { sectionMeta } from "@/features/settings/settings-sections";
import {
  tagCollectionLabels,
  type TicketTagGroup,
  type TicketTagVocabulary,
} from "@/lib/api/ticket-tag-groups";
import {
  TicketTagGroupEditDialog,
  type TicketTagGroupEdit,
} from "@/features/settings/tags/TicketTagGroupEditDialog";
import { AddTagPopover } from "@/features/settings/tags/AddTagPopover";
import { TagMoveMenu } from "@/features/settings/tags/TagMoveMenu";
import { emptyCopy } from "@/lib/empty-copy-views";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import {
  ticketTagVocabularyRead,
  useRead,
  useWrote,
} from "@/lib/workspace-reads";

import { TagAppearancePage } from "./TagAppearancePage";
import { TagLookMenu, TagLookMenuItems } from "./TagLookMenu";
import { TagGroupActions } from "./TagGroupActions";
import { useTagGroupOrganizing } from "./use-tag-group-organizing";
import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import { TagScopeDialog } from "@/features/settings/tags/TagScopeDialog";
import "./tags-page.css";

/** From this many tags the page searches them and shows each group's most used. */
const MANY_TAGS = 20;
/** How many a long group shows before "Show more". */
const SHOWN_TAGS = 5;

export function TagsPage() {
  const [query, setQuery] = useState("");
  const [opened, setOpened] = useState<ReadonlySet<string>>(new Set());
  const [editor, setEditor] = useState<{
    edit: TicketTagGroupEdit;
    opener: HTMLElement | null;
  } | null>(null);
  const [scopeEditor, setScopeEditor] = useState<{
    group: TicketTagGroup;
    opener: React.RefObject<HTMLElement | null>;
  } | null>(null);
  const [detail, setDetail] = useState<{
    id: string;
    opener: HTMLButtonElement | null;
  }>();
  const [returned, setReturned] = useState(false);
  useLayoutEffect(() => {
    if (detail && returned) detail.opener?.focus({ preventScroll: false });
  }, [detail, returned]);
  const workspaceBlocked = editingBlockedReason(useWorkspaceState());
  const {
    value: vocabulary,
    failure,
    status,
    retry,
  } = useRead(ticketTagVocabularyRead, null);
  const wrote = useWrote();
  const refresh = useCallback(() => void wrote(), [wrote]);
  const saved = useCallback(() => {
    setEditor(null);
    refresh();
  }, [refresh]);
  const blocked =
    workspaceBlocked ??
    (vocabulary?.read_only ? "This workspace is read-only." : null);
  const actionsBlocked =
    blocked ?? (failure ? "Reload the workspace tags to make changes." : null);
  const groups = vocabulary?.groups ?? [];
  const organize = useTagGroupOrganizing(
    groups,
    actionsBlocked !== null || editor !== null || scopeEditor !== null,
  );
  const organizing =
    organize.pending || editor !== null || scopeEditor !== null;
  const visibleTags = (vocabulary?.tags ?? []).filter(
    (tag) =>
      !tag.converted_to_type ||
      tag.document_usage_count > 0 ||
      tag.file_usage_count > 0 ||
      tag.note_usage_count > 0 ||
      groups.some(
        (group) =>
          group.id === tag.group_id &&
          group.scope.some((collection) => collection !== "tickets"),
      ),
  );
  const other = visibleTags.filter((tag) => tag.group_id === null);
  const empty = emptyCopy("ticket-tag-groups");
  const many = visibleTags.length >= MANY_TAGS;
  const needle = many ? query.trim().toLowerCase() : "";
  /** A long vocabulary reads most used first; a short one as it was made. */
  function ordered(tags: TicketTagVocabulary["tags"]) {
    return many
      ? [...tags].sort((a, b) => b.usage_count - a.usage_count)
      : tags;
  }
  const matching = (tags: TicketTagVocabulary["tags"]) =>
    needle
      ? tags.filter((tag) => tag.name.toLowerCase().includes(needle))
      : tags;
  const count = (tags: unknown[]) =>
    many && <span className="tags-count">{tags.length}</span>;
  const activeTag =
    !returned && detail && visibleTags.find(({ id }) => id === detail.id);
  const activeGroup =
    activeTag && vocabulary?.groups.find(({ id }) => id === activeTag.group_id);
  function openEditor(edit: TicketTagGroupEdit, opener: HTMLElement | null) {
    setEditor((current) => current ?? { edit, opener });
  }

  function openDetail(id: string, button: HTMLButtonElement | null) {
    setReturned(false);
    setDetail({ id, opener: button });
  }

  function tagList(
    key: string,
    label: string,
    all: TicketTagVocabulary["tags"],
  ) {
    const found = matching(ordered(all));
    const short =
      many && !needle && !opened.has(key) && found.length > SHOWN_TAGS + 1;
    const tags = short ? found.slice(0, SHOWN_TAGS) : found;
    return (
      <SettingsList
        className="settings-tag-list"
        role="list"
        aria-label={label}
      >
        {tags.map((tag) => (
          <SettingsRow
            key={tag.id}
            role="listitem"
            tight={!tag.description}
            title={tag.name}
            {...(tag.description && { description: tag.description })}
            detail={
              <div
                className="settings-tag-usage tabular-nums text-muted-foreground"
                role="group"
                aria-label="Usage by collection"
              >
                {tag.usage_count +
                  tag.document_usage_count +
                  tag.file_usage_count +
                  tag.note_usage_count ===
                0 ? (
                  <span className="tags-unused">Not used</span>
                ) : (
                  <>
                    {!tag.converted_to_type && (
                      <span>Tickets {tag.usage_count.toLocaleString()}</span>
                    )}
                    <span>
                      Documents {tag.document_usage_count.toLocaleString()}
                    </span>
                    <span>Files {tag.file_usage_count.toLocaleString()}</span>
                    <span>Notes {tag.note_usage_count.toLocaleString()}</span>
                  </>
                )}
              </div>
            }
            trailing={
              <>
                {vocabulary && (
                  <TagMoveMenu
                    tag={tag}
                    groups={vocabulary.groups}
                    disabled={!!actionsBlocked || organizing}
                    onEdit={(trigger) => openDetail(tag.id, trigger)}
                    onMove={(destination, name, trigger) =>
                      openEditor(
                        { kind: "move", tag, destination, name },
                        trigger,
                      )
                    }
                  />
                )}
              </>
            }
            openLabel={`Edit ${tag.name}`}
            onOpen={(button) => openDetail(tag.id, button)}
            leading={
              <SettingsRowTile>
                <TagChoiceIcon color={tag.color} icon={tag.icon} size="tile" />
              </SettingsRowTile>
            }
          />
        ))}
        {short && (
          <button
            type="button"
            className="settings-more"
            onClick={() => setOpened(new Set([...opened, key]))}
          >
            Show {found.length - SHOWN_TAGS} more
          </button>
        )}
      </SettingsList>
    );
  }
  return (
    <>
      <SettingsPage
        {...sectionMeta("tags")}
        hidden={!!activeTag}
        focusTitle={!returned}
        endSlot={
          vocabulary &&
          !failure && (
            <Button
              size="sm"
              variant="outline"
              disabled={!!actionsBlocked || organize.pending}
              aria-disabled={organizing || undefined}
              onClick={(event) => {
                if (!organizing)
                  openEditor({ kind: "new-group" }, event.currentTarget);
              }}
            >
              <Plus data-icon="inline-start" aria-hidden />
              New group
            </Button>
          )
        }
      >
        {many && !failure && (
          <label className="tags-find">
            <Search aria-hidden />
            <Input
              type="search"
              placeholder="Find a tag"
              aria-label="Find a tag"
              value={query}
              onChange={(event) => setQuery(event.currentTarget.value)}
            />
          </label>
        )}
        {needle && matching(visibleTags).length === 0 && (
          <p role="status" className="text-sm text-muted-foreground">
            No tags match.
          </p>
        )}
        {blocked && (
          <p role="status" className="text-sm text-muted-foreground">
            {blocked}
          </p>
        )}
        {status === "loading" && !vocabulary && !failure && (
          <SettingsList aria-busy="true" aria-label="Loading tags">
            <SettingsRow title={<Skeleton className="h-4 w-32" />} />
            <SettingsRow title={<Skeleton className="h-4 w-24" />} />
          </SettingsList>
        )}
        {failure && (
          <SettingsList>
            <SettingsRow
              title={<span role="alert">Couldn't load tags</span>}
              description="Your tags and groups are safe. ticketd couldn't read them just now."
              trailing={
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => void retry()}
                >
                  Retry
                </Button>
              }
            />
          </SettingsList>
        )}
        {vocabulary && !failure && vocabulary.groups.length === 0 && (
          <SettingsList>
            <SettingsRow title={empty.title} description={empty.sentence} />
          </SettingsList>
        )}
        {!failure &&
          vocabulary?.groups.map((group, index) => {
            const up = groups[index - 1];
            const down = groups[index + 1];
            const scope = group.scope.map(
              (collection) => tagCollectionLabels[collection],
            );
            const tags = visibleTags.filter((tag) => tag.group_id === group.id);
            if (needle && matching(tags).length === 0) return null;
            return (
              <SettingsSection
                key={group.id}
                title={group.name}
                headingDetails={
                  <>
                    {count(tags)}
                    <span
                      className="flex flex-wrap items-center gap-1"
                      role="group"
                      aria-label={`Applies to ${scope.join(", ") || "no collections"}`}
                    >
                      {(scope.length ? scope : ["No collections"]).map(
                        (label) => (
                          <Badge key={label} size="sm">
                            {label}
                          </Badge>
                        ),
                      )}
                    </span>
                  </>
                }
                {...(organize.target === group.id && {
                  className: "rounded-md ring-1 ring-ring",
                })}
                {...organize.dropTarget(group)}
                actions={
                  <>
                    {groups.length > 1 && !actionsBlocked && (
                      <Tooltip content={`Drag to reorder ${group.name}`}>
                        <span
                          aria-hidden
                          className="inline-flex cursor-grab text-muted-foreground active:cursor-grabbing"
                          {...organize.dragHandle(group)}
                          draggable={!organizing}
                        >
                          <GripVertical size={16} />
                        </span>
                      </Tooltip>
                    )}
                    <AddTagPopover
                      group={group}
                      vocabulary={vocabulary}
                      disabled={!!actionsBlocked}
                      busy={organizing}
                      onMove={(tag, trigger) =>
                        openEditor(
                          {
                            kind: "move",
                            tag,
                            destination: { kind: "group", id: group.id },
                            name: group.name,
                          },
                          trigger,
                        )
                      }
                    />
                    <TagGroupActions
                      group={group}
                      blocked={actionsBlocked}
                      busy={organizing}
                      canMoveUp={!!up}
                      canMoveDown={!!down}
                      onMoveUp={() => up && organize.move(group.id, up.id)}
                      onMoveDown={() =>
                        down && organize.move(group.id, down.id)
                      }
                      onRemove={() => void organize.remove(group)}
                      onEditScope={(opener) =>
                        setScopeEditor({ group, opener })
                      }
                      lookItems={
                        <TagLookMenuItems
                          groupId={group.id}
                          label={group.name}
                          look={group.look}
                          example={tags[0]}
                          disabled={!!actionsBlocked || organizing}
                        />
                      }
                    />
                  </>
                }
              >
                {tagList(group.id, group.name, tags)}
              </SettingsSection>
            );
          })}
        {vocabulary && !failure && (!needle || matching(other).length > 0) && (
          <SettingsSection
            title={groups.length ? "Other tags" : "Tags"}
            headingDetails={count(other)}
            actions={
              <TagLookMenu
                groupId={null}
                label="Other tags"
                look={vocabulary.other_look}
                example={
                  other.find((tag) => tag.color !== "neutral") ?? other[0]
                }
                disabled={!!actionsBlocked || organizing}
              />
            }
          >
            {other.length ? (
              tagList("other", "Other tags", other)
            ) : (
              <SettingsList role="list" aria-label="Other tags">
                <SettingsRow
                  role="listitem"
                  tight
                  title="No other tags"
                  description="Workspace tags outside groups show here."
                />
              </SettingsList>
            )}
          </SettingsSection>
        )}
        {scopeEditor && (
          <TagScopeDialog
            group={scopeEditor.group}
            opener={scopeEditor.opener}
            blocked={actionsBlocked}
            onClose={() => setScopeEditor(null)}
            onSaved={() => {
              setScopeEditor(null);
              refresh();
            }}
            onRefresh={refresh}
          />
        )}
        {editor && vocabulary && (
          <TicketTagGroupEditDialog
            edit={editor.edit}
            vocabulary={vocabulary}
            blocked={actionsBlocked}
            opener={editor.opener}
            onClose={() => setEditor(null)}
            onSaved={saved}
            onRefresh={refresh}
          />
        )}
      </SettingsPage>
      {activeTag && (
        <TagAppearancePage
          key={activeTag.id}
          tag={activeTag}
          group={activeGroup ? activeGroup.name : "Other tags"}
          blocked={actionsBlocked}
          onBack={() => setReturned(true)}
        />
      )}
    </>
  );
}
