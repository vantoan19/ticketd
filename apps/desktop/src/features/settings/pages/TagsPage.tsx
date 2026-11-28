import { useCallback, useRef, useState } from "react";
import { Plus, Tag } from "lucide-react";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import {
  SettingsList,
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { sectionMeta } from "@/features/settings/settings-sections";
import type { TicketTagVocabulary } from "@/lib/api/ticket-tag-groups";
import {
  TicketTagGroupEditDialog,
  type TicketTagGroupEdit,
} from "@/features/settings/tags/TicketTagGroupEditDialog";
import { TagMoveMenu } from "@/features/settings/tags/TagMoveMenu";
import { emptyCopy } from "@/lib/empty-copy";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import {
  ticketTagVocabularyRead,
  useRead,
  useWrote,
} from "@/lib/workspace-reads";

export function TagsPage() {
  const [edit, setEdit] = useState<TicketTagGroupEdit | null>(null);
  const opener = useRef<HTMLElement | null>(null);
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
  const other = vocabulary?.tags.filter((tag) => tag.group_id === null) ?? [];
  const empty = emptyCopy("ticket-tag-groups");
  function tagList(tags: TicketTagVocabulary["tags"]) {
    return (
      <SettingsList>
        {tags.map((tag) => (
          <SettingsRow
            key={tag.id}
            title={tag.name}
            trailing={
              vocabulary && (
                <TagMoveMenu
                  tag={tag}
                  groups={vocabulary.groups}
                  disabled={!!blocked || !!failure}
                  onMove={(destination, name, trigger) => {
                    opener.current = trigger;
                    setEdit({ kind: "move", tag, destination, name });
                  }}
                />
              )
            }
            leading={
              <SettingsRowTile>
                <Tag aria-hidden />
              </SettingsRowTile>
            }
          />
        ))}
      </SettingsList>
    );
  }
  return (
    <SettingsPage
      {...sectionMeta("tags")}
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
          }
        >
          {tagList(vocabulary.tags.filter((tag) => tag.group_id === group.id))}
        </SettingsSection>
      ))}
      {other.length > 0 && (
        <SettingsSection title="Other tags">{tagList(other)}</SettingsSection>
      )}
      {edit && vocabulary && (
        <TicketTagGroupEditDialog
          edit={edit}
          vocabulary={vocabulary}
          blocked={blocked}
          opener={opener}
          onClose={() => setEdit(null)}
          onSaved={saved}
        />
      )}
    </SettingsPage>
  );
}
