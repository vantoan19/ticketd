import { useLayoutEffect, useRef, useState } from "react";
import { Plus } from "lucide-react";
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { TagPicker } from "@/components/ui/tag-picker";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import {
  SettingsList,
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { sectionMeta } from "@/features/settings/settings-sections";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  ticketTagGroupsClient,
  type TicketTagGroup,
  type TicketTagLook,
  type TicketTagVocabulary,
} from "@/lib/api/ticket-tag-groups";
import { plural } from "@/lib/format";
import { emptyCopy } from "@/lib/empty-copy";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import {
  ticketTagVocabularyRead,
  useRead,
  useWrote,
} from "@/lib/workspace-reads";

import { TagAppearancePage } from "./TagAppearancePage";
import { TagLookMenu } from "./TagLookMenu";
import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import { TicketTagPill } from "@/features/tickets/TicketTagPill";

type Edit = { kind: "new-group" } | { kind: "add-tag"; group: TicketTagGroup };
export function TagsPage() {
  const [edit, setEdit] = useState<Edit | null>(null);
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
  const blocked =
    workspaceBlocked ??
    (vocabulary?.read_only ? "This workspace is read-only." : null);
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
                tag={{ ...tag, look, group, primary: false }}
                disclosure="none"
              />
            }
            {...(tag.description && { description: tag.description })}
            trailing={
              <span className="type-caption text-muted-foreground">
                {plural(tag.usage_count, "ticket")}
              </span>
            }
            openLabel={`Open ${tag.name}`}
            onOpen={(button) => {
              setReturned(false);
              setDetail({ id: tag.id, opener: button });
            }}
            leading={
              <SettingsRowTile>
                <TagChoiceIcon color={tag.color} size="tile" />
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
            disabled={!!blocked || !vocabulary || !!failure}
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
        {vocabulary?.groups.map((group) => (
          <SettingsSection
            key={group.id}
            title={group.name}
            actions={
              <>
                <Button
                  size="sm"
                  variant="outline"
                  disabled={!!blocked || !!failure}
                  onClick={(event) => {
                    opener.current = event.currentTarget;
                    setEdit({ kind: "add-tag", group });
                  }}
                >
                  <Plus data-icon="inline-start" aria-hidden />
                  Add tag
                </Button>
                <TagLookMenu
                  groupId={group.id}
                  label={group.name}
                  look={group.look}
                  example={vocabulary.tags.find(
                    (tag) =>
                      tag.group_id === group.id && tag.color !== "neutral",
                  )}
                  disabled={!!blocked || !!failure}
                />
              </>
            }
          >
            {tagList(
              vocabulary.tags.filter((tag) => tag.group_id === group.id),
              group.look,
              group.name,
            )}
          </SettingsSection>
        ))}
        {vocabulary && other.length > 0 && (
          <SettingsSection
            title="Other tags"
            actions={
              <TagLookMenu
                groupId={null}
                label="Other tags"
                look={vocabulary.other_look}
                example={other.find((tag) => tag.color !== "neutral")}
                disabled={!!blocked || !!failure}
              />
            }
          >
            {tagList(other, vocabulary.other_look, null)}
          </SettingsSection>
        )}
        {edit && (
          <TagGroupDialog
            edit={edit}
            blocked={blocked}
            opener={opener}
            onClose={() => setEdit(null)}
            onSaved={() => {
              setEdit(null);
              void wrote();
            }}
          />
        )}
      </SettingsPage>
      {activeTag && (
        <TagAppearancePage
          key={activeTag.id}
          tag={activeTag}
          group={activeGroup ? activeGroup.name : "Other tags"}
          blocked={
            blocked ??
            (failure ? "Reload the workspace tags before editing." : null)
          }
          onBack={() => setReturned(true)}
        />
      )}
    </>
  );
}

function TagGroupDialog({
  edit,
  blocked,
  opener,
  onClose,
  onSaved,
}: {
  edit: Edit;
  blocked: string | null;
  opener: React.RefObject<HTMLElement | null>;
  onClose: () => void;
  onSaved: () => void;
}) {
  const [name, setName] = useState("");
  const [tags, setTags] = useState<string[]>([]);
  const [error, setError] = useState("");
  const [pending, setPending] = useState(false);
  const creating = edit.kind === "new-group";
  async function save() {
    if (pending || blocked || !name.trim()) return;
    setPending(true);
    setError("");
    try {
      if (edit.kind === "new-group") {
        await ticketTagGroupsClient.create(name, tags);
      } else {
        await ticketTagGroupsClient.addTag(edit.group.id, name);
      }
      onSaved();
    } catch (reason) {
      const failure = describeFailure(
        reason,
        creating ? "create the group" : "add the tag",
        { readable: true },
      );
      setError(`${failure.title}. ${failure.sentence}`);
    } finally {
      setPending(false);
    }
  }
  return (
    <DialogShell
      open
      title={
        edit.kind === "new-group"
          ? "New group"
          : `Add tag to ${edit.group.name}`
      }
      {...(creating && {
        description: "A ticket gets at most one tag from a group.",
      })}
      primaryLabel={creating ? "Create group" : "Add tag"}
      blockedReason={blocked ?? (name.trim() ? null : "")}
      error={error}
      busy={pending}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      onSubmit={() => void save()}
      returnFocus={opener}
    >
      <FieldGroup>
        <Field>
          <FieldLabel htmlFor="ticket-tag-name">
            {creating ? "Group name" : "Tag name"}
          </FieldLabel>
          <Input
            id="ticket-tag-name"
            value={name}
            maxLength={100}
            placeholder={creating ? "Type" : "research"}
            disabled={pending || !!blocked}
            onChange={(event) => setName(event.target.value)}
          />
        </Field>
        {creating && (
          <Field>
            <FieldLabel>New tags</FieldLabel>
            <TagPicker
              label="New tags"
              values={tags}
              placeholder="Add new tags"
              disabled={pending || !!blocked}
              onChange={setTags}
            />
          </Field>
        )}
      </FieldGroup>
    </DialogShell>
  );
}
