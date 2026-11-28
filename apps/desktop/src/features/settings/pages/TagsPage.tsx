import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { GripVertical, Plus } from "lucide-react";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Tooltip } from "@/components/ui/tooltip";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import {
  SettingsList,
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { sectionMeta } from "@/features/settings/settings-sections";
import type {
  TicketTagLook,
  TicketTagVocabulary,
} from "@/lib/api/ticket-tag-groups";
import {
  TicketTagGroupEditDialog,
  type TicketTagGroupEdit,
} from "@/features/settings/tags/TicketTagGroupEditDialog";
import { TagMoveMenu } from "@/features/settings/tags/TagMoveMenu";
import { plural } from "@/lib/format";
import { emptyCopy } from "@/lib/empty-copy";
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
import { TicketTagPill } from "@/features/tickets/TicketTagPill";

export function TagsPage() {
  const [edit, setEdit] = useState<TicketTagGroupEdit | null>(null);
  const opener = useRef<HTMLElement | null>(null);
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
  const saved = useCallback(() => {
    setEdit(null);
    void wrote();
  }, [wrote]);
  const blocked =
    workspaceBlocked ??
    (vocabulary?.read_only ? "This workspace is read-only." : null);
  const actionsBlocked =
    blocked ?? (failure ? "Reload the workspace tags to make changes." : null);
  const groups = vocabulary?.groups ?? [];
  const organize = useTagGroupOrganizing(groups, actionsBlocked !== null);
  const other = vocabulary?.tags.filter((tag) => tag.group_id === null) ?? [];
  const empty = emptyCopy("ticket-tag-groups");
  const activeTag =
    !returned && detail && vocabulary?.tags.find(({ id }) => id === detail.id);
  const activeGroup =
    activeTag && vocabulary?.groups.find(({ id }) => id === activeTag.group_id);
  function tagList(
    tags: TicketTagVocabulary["tags"],
    look: TicketTagLook,
    group: string | null,
  ) {
    return (
      <SettingsList>
        {tags.map((tag) => (
          <SettingsRow
            key={tag.id}
            title={
              <TicketTagPill
                tag={{ ...tag, icon: null, look, group, primary: false }}
                disclosure="none"
              />
            }
            {...(tag.description && { description: tag.description })}
            trailing={
              <>
                <span className="type-caption text-muted-foreground">
                  {plural(tag.usage_count, "ticket")}
                </span>
                {vocabulary && (
                  <TagMoveMenu
                    tag={tag}
                    groups={vocabulary.groups}
                    disabled={!!actionsBlocked || organize.pending}
                    onMove={(destination, name, trigger) => {
                      opener.current = trigger;
                      setEdit({ kind: "move", tag, destination, name });
                    }}
                  />
                )}
              </>
            }
            openLabel={`Open ${tag.name}`}
            onOpen={(button) => {
              setReturned(false);
              setDetail({ id: tag.id, opener: button });
            }}
            leading={
              <SettingsRowTile>
                <TagChoiceIcon color={tag.color} icon={tag.icon} size="tile" />
              </SettingsRowTile>
            }
          />
        ))}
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
          <Button
            size="sm"
            variant="outline"
            disabled={!!actionsBlocked || !vocabulary || organize.pending}
            onClick={(event) => {
              opener.current = event.currentTarget;
              setEdit({ kind: "new-group" });
            }}
          >
            <Plus data-icon="inline-start" aria-hidden />
            New group
          </Button>
        }
      >
        {blocked && (
          <p role="status" className="text-sm text-muted-foreground">
            {blocked}
          </p>
        )}
        {status === "loading" && (
          <p role="status" className="text-sm text-muted-foreground">
            Loading tags…
          </p>
        )}
        {failure && (
          <FailureAlert
            failure={{ ...failure, action: "retry" }}
            onRetry={() => void retry()}
          />
        )}
        {vocabulary && !failure && vocabulary.groups.length === 0 && (
          <SettingsSection title="Groups">
            <SettingsList>
              <SettingsRow title={empty.title} description={empty.sentence} />
            </SettingsList>
          </SettingsSection>
        )}
        {vocabulary?.groups.map((group, index) => {
          const up = groups[index - 1];
          const down = groups[index + 1];
          const tags = vocabulary.tags.filter(
            (tag) => tag.group_id === group.id,
          );
          return (
            <SettingsSection
              key={group.id}
              title={group.name}
              {...(organize.target === group.id && {
                className: "rounded-md ring-1 ring-ring",
              })}
              {...organize.dropTarget(group)}
              actions={
                <>
                  {groups.length > 1 &&
                    !actionsBlocked &&
                    !organize.pending && (
                      <Tooltip content={`Drag to reorder ${group.name}`}>
                        <span
                          aria-hidden
                          className="inline-flex cursor-grab text-muted-foreground active:cursor-grabbing"
                          {...organize.dragHandle(group)}
                        >
                          <GripVertical size={16} />
                        </span>
                      </Tooltip>
                    )}
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={!!actionsBlocked || organize.pending}
                    onClick={(event) => {
                      opener.current = event.currentTarget;
                      setEdit({ kind: "add-tag", group });
                    }}
                  >
                    <Plus data-icon="inline-start" aria-hidden />
                    Add tag
                  </Button>
                  <TagGroupActions
                    group={group}
                    blocked={actionsBlocked}
                    busy={organize.pending}
                    canMoveUp={!!up}
                    canMoveDown={!!down}
                    onMoveUp={() => up && organize.move(group.id, up.id)}
                    onMoveDown={() => down && organize.move(group.id, down.id)}
                    onRemove={() => void organize.remove(group)}
                    lookItems={
                      <TagLookMenuItems
                        groupId={group.id}
                        label={group.name}
                        look={group.look}
                        example={tags.find((tag) => tag.color !== "neutral")}
                        disabled={!!actionsBlocked || organize.pending}
                      />
                    }
                  />
                </>
              }
            >
              {tagList(tags, group.look, group.name)}
            </SettingsSection>
          );
        })}
        {vocabulary && other.length > 0 && (
          <SettingsSection
            title="Other tags"
            actions={
              <TagLookMenu
                groupId={null}
                label="Other tags"
                look={vocabulary.other_look}
                example={other.find((tag) => tag.color !== "neutral")}
                disabled={!!actionsBlocked || organize.pending}
              />
            }
          >
            {tagList(other, vocabulary.other_look, null)}
          </SettingsSection>
        )}
        {edit && vocabulary && (
          <TicketTagGroupEditDialog
            edit={edit}
            vocabulary={vocabulary}
            blocked={actionsBlocked}
            opener={opener}
            onClose={() => setEdit(null)}
            onSaved={saved}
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
