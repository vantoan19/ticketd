import { TodayMenuItem } from "@/features/today/TodayMenuItem";
import { Fragment, useEffect, useState } from "react";
import {
  Circle,
  Copy,
  Folder,
  Layers,
  Search,
  Tag,
  Trash2,
  X,
} from "@/lib/icons";
import { useMenuParts } from "@/components/ui/menu-parts";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useOwnerEndingGuard } from "@/features/tabs/owner-ending";
import "./bulk-controls.css";
import {
  client,
  type BulkChange,
  type Project,
  type BrowseTicket,
} from "@/lib/api/client";
import { describeFailure } from "@/lib/api/describe-failure";
import { tagVocabularyForCollection } from "@/lib/api/ticket-tag-groups";
import { shortcutLabel } from "@/lib/shortcuts";
import { bulkStatusOptions } from "./bulk-status-options";
import { useWorkspaceStatusColumns } from "./workspace-statuses";
import { skip, ticketTagVocabularyRead, useRead } from "@/lib/workspace-reads";
import { StatusIcon } from "./StatusIcon";
import { TagChoiceIcon } from "./TagChoiceIcon";
import { useTicketChanged } from "./open-ticket";
import {
  ticketsLabel,
  useCopyFromMenu,
  type PlanChoice,
} from "./ticket-actions-support";
import type { BulkEdit } from "./useBulkEdit";

type Detail = Pick<
  BrowseTicket,
  | "reference"
  | "status"
  | "project_status"
  | "project_id"
  | "plan_id"
  | "tags"
  | "source"
>;

/**
 * What each selected ticket has now, by reference: the listed copy at once,
 * and a read of any selected ticket the list does not hold (another page, or
 * filtered out), so a count such as "2 of 3" covers the whole selection.
 */
export function useSelectionDetails(
  selection: string[],
  listed: BrowseTicket[],
) {
  const [read, setRead] = useState<Record<string, Detail>>({});
  const known = new Map(listed.map((ticket) => [ticket.reference, ticket]));
  const missing = selection.filter((reference) => !known.has(reference));
  const missingKey = missing.join(",");
  useEffect(() => {
    let active = true;
    const wanted = missingKey ? missingKey.split(",") : [];
    void Promise.all(
      wanted.map((reference) =>
        client.showTicket(reference).then(
          (ticket) => [reference, ticket] as const,
          () => null,
        ),
      ),
    ).then((found) => {
      if (!active) return;
      setRead(
        Object.fromEntries(found.flatMap((entry) => (entry ? [entry] : []))),
      );
    });
    return () => {
      active = false;
    };
  }, [missingKey]);
  return selection.flatMap((reference) => {
    const ticket = known.get(reference) ?? read[reference];
    return ticket ? [ticket] : [];
  });
}

export type BulkActionsProps = {
  bulk: BulkEdit;
  /** The tickets the list shows, which stand in for a read of the selection. */
  listed: BrowseTicket[];
  projects: Project[];
  plans: PlanChoice[];
  /** "All tags…" opens the add-tag dialog, which the host draws. */
  onAllTags: () => void;
};

/**
 * Smart Bulk: the menu of a checked row while two or more tickets are checked.
 * It acts on the existing bulk selection with today's bulk mutations, and its
 * counts ("2 of 3") say how many of the selected tickets have each value.
 */
export function BulkActions({
  bulk,
  listed,
  projects,
  plans,
  onAllTags,
}: BulkActionsProps) {
  const {
    Item,
    CheckboxItem,
    Sub,
    SubTrigger,
    SubContent,
    RadioGroup,
    RadioItem,
    Separator,
    Shortcut,
    Meta,
    Label,
  } = useMenuParts();
  const { selection } = bulk;
  const count = selection.length;
  const statusLine = useStatusLine();
  const ownerEnding = useOwnerEndingGuard();
  const changed = useTicketChanged();
  const copyFromMenu = useCopyFromMenu();
  const details = useSelectionDetails(selection, listed);
  const { value: sharedVocabulary } = useRead(
    ticketTagVocabularyRead,
    count > 0 ? null : skip,
  );
  const vocabulary = tagVocabularyForCollection(sharedVocabulary, "tickets");
  const organize = (change: BulkChange, summary: string) =>
    void bulk.applyOrganization(change, summary);

  /** One mutually exclusive row inside a `<RadioGroup>`: checked when every selected ticket has it. */
  function radioChoice(
    key: string,
    n: number,
    icon: React.ReactNode,
    label: string,
    onSelect?: () => void,
  ) {
    const all = n === count;
    return (
      <RadioItem
        key={key}
        value={key}
        disabled={bulk.pending}
        {...(onSelect && { onSelect })}
      >
        {icon}
        {label}
        {n > 0 && !all && (
          <Meta>
            {n} of {count}
          </Meta>
        )}
      </RadioItem>
    );
  }
  const withTag = (name: string) =>
    details.filter((ticket) => ticket.tags.includes(name)).length;
  const activeProjects = projects.filter((project) => !project.archived);
  const activePlans = plans.filter((plan) => !plan.archived);
  const groupedNames = new Set(
    vocabulary?.tags.filter((tag) => tag.group_id).map((tag) => tag.name),
  );
  const freeTagsByName = new Map(
    vocabulary?.tags
      .filter((tag) => !tag.group_id)
      .map((tag) => [tag.name, tag] as const) ?? [],
  );
  const otherTags = [
    ...new Set([
      ...(vocabulary?.tags.filter((tag) => !tag.group_id).map((t) => t.name) ??
        []),
      ...details.flatMap((ticket) => ticket.tags),
    ]),
  ]
    .filter((name) => !groupedNames.has(name))
    .sort();
  const statuses = bulkStatusOptions(
    details,
    count,
    projects,
    useWorkspaceStatusColumns(),
  );
  const selectedStatus =
    statuses.choices.find((choice) => statuses.having(choice) === count)?.id ??
    "";
  const noProjectCount = details.filter((ticket) => !ticket.project_id).length;
  const selectedProject =
    activeProjects.find(
      (project) =>
        details.filter((t) => t.project_id === project.id).length === count,
    )?.id ?? (noProjectCount === count ? "none" : "");
  const noPlanCount = details.filter((ticket) => !ticket.plan_id).length;
  const selectedPlan =
    activePlans.find(
      (plan) => details.filter((t) => t.plan_id === plan.id).length === count,
    )?.id ?? (noPlanCount === count ? "none" : "");

  async function trashSelected() {
    const references = [...selection];
    const done: string[] = [];
    try {
      // Each ticket with running terminals gets the same warning as moving one
      // ticket to Trash; cancelling it keeps that ticket and its sessions.
      for (const reference of references) {
        await ownerEnding.guard(
          {
            owner: { kind: "ticket", id: reference },
            name: listed.find((ticket) => ticket.reference === reference)
              ?.title,
            action: "trash",
          },
          async () => {
            await changed(await client.setTrashed(reference, true));
            done.push(reference);
          },
        );
      }
    } catch (reason) {
      bulk.clearSelection();
      const failure = describeFailure(
        reason,
        `move ${ticketsLabel(references.length)} to Trash`,
      );
      statusLine.show({
        tone: "error",
        message: `${failure.title}. ${failure.sentence}${done.length ? ` ${done.length} of ${references.length} were moved.` : ""}`,
        details: failure.details,
        ...(done.length > 0 && {
          action: { label: "Undo", run: () => restore(done) },
        }),
      });
      return;
    }
    bulk.clearSelection();
    if (done.length === 0) return;
    statusLine.show({
      message: `Moved ${ticketsLabel(done.length)} to Trash`,
      undo: () => restore(done),
    });
  }
  async function restore(references: string[]) {
    for (const reference of references)
      await changed(await client.setTrashed(reference, false));
  }

  return (
    <>
      <Label>{ticketsLabel(count)} selected</Label>
      <Sub>
        <SubTrigger aria-label="Status">
          <Circle aria-hidden="true" />
          Status
        </SubTrigger>
        <SubContent indicators>
          <RadioGroup
            value={selectedStatus}
            onValueChange={(id) => {
              const choice = statuses.choices.find((item) => item.id === id);
              if (choice)
                void bulk.applyStatus(
                  choice.kind,
                  `Set ${ticketsLabel(count)} to ${choice.name}`,
                  ...statuses.write(choice),
                );
            }}
          >
            {statuses.choices.map((choice) =>
              radioChoice(
                choice.id,
                statuses.having(choice),
                <StatusIcon status={choice.kind} decorative />,
                choice.name,
              ),
            )}
          </RadioGroup>
        </SubContent>
      </Sub>
      <Sub>
        <SubTrigger aria-label="Project">
          <Folder aria-hidden="true" />
          Project
        </SubTrigger>
        <SubContent indicators>
          <RadioGroup
            value={selectedProject}
            onValueChange={(value) => {
              if (value === "none") {
                organize(
                  { project_id: null },
                  `Removed ${ticketsLabel(count)} from their project`,
                );
                return;
              }
              const project = activeProjects.find((p) => p.id === value);
              if (project)
                organize(
                  { project_id: project.id },
                  `Moved ${ticketsLabel(count)} to ${project.name}`,
                );
            }}
          >
            {activeProjects.map((project) =>
              radioChoice(
                project.id,
                details.filter((ticket) => ticket.project_id === project.id)
                  .length,
                <Folder aria-hidden="true" />,
                project.name,
              ),
            )}
            {activeProjects.length > 0 && <Separator />}
            {radioChoice(
              "none",
              noProjectCount,
              <X aria-hidden="true" />,
              "No project",
            )}
          </RadioGroup>
        </SubContent>
      </Sub>
      <Sub>
        <SubTrigger aria-label="Plan">
          <Layers aria-hidden="true" />
          Plan
        </SubTrigger>
        <SubContent indicators>
          <RadioGroup
            value={selectedPlan}
            onValueChange={(value) => {
              if (value === "none") {
                organize(
                  { plan_id: null },
                  `Removed ${ticketsLabel(count)} from their Plan`,
                );
                return;
              }
              const plan = activePlans.find((p) => p.id === value);
              if (plan)
                organize(
                  { plan_id: plan.id },
                  `Added ${ticketsLabel(count)} to ${plan.name}`,
                );
            }}
          >
            {activePlans.map((plan) =>
              radioChoice(
                plan.id,
                details.filter((ticket) => ticket.plan_id === plan.id).length,
                <Layers aria-hidden="true" />,
                plan.name,
              ),
            )}
            {activePlans.length > 0 && <Separator />}
            {radioChoice(
              "none",
              noPlanCount,
              <X aria-hidden="true" />,
              "Remove from Plan",
            )}
          </RadioGroup>
        </SubContent>
      </Sub>
      <Sub>
        <SubTrigger aria-label="Tags">
          <Tag aria-hidden="true" />
          Tags
        </SubTrigger>
        <SubContent indicators>
          {vocabulary?.groups.map((group, index) => {
            const groupTags = vocabulary.tags.filter(
              (tag) => tag.group_id === group.id,
            );
            const selectedGroupTag =
              groupTags.find((tag) => withTag(tag.name) === count)?.id ?? "";
            return (
              <Fragment key={group.id}>
                {index > 0 && <Separator />}
                <Label>{group.name}</Label>
                <RadioGroup
                  value={selectedGroupTag}
                  onValueChange={(tagId) => {
                    const tag = groupTags.find((t) => t.id === tagId);
                    if (!tag) return;
                    organize(
                      {
                        set_tag_group: {
                          group_id: group.id,
                          tag_id: tag.id,
                        },
                      },
                      `Set ${group.name} to ${tag.name} on ${ticketsLabel(count)}`,
                    );
                  }}
                >
                  {groupTags.map((tag) => {
                    const n = withTag(tag.name);
                    return radioChoice(
                      tag.id,
                      n,
                      <TagChoiceIcon color={tag.color} icon={tag.icon} />,
                      tag.name,
                      () => {
                        if (n === count)
                          organize(
                            {
                              set_tag_group: {
                                group_id: group.id,
                                tag_id: null,
                              },
                            },
                            `Cleared ${group.name} on ${ticketsLabel(count)}`,
                          );
                      },
                    );
                  })}
                </RadioGroup>
              </Fragment>
            );
          })}
          {otherTags.length > 0 && (
            <>
              {(vocabulary?.groups.length ?? 0) > 0 && <Separator />}
              <Label>Tags</Label>
              {otherTags.map((name) => {
                const n = withTag(name);
                const all = n === count;
                const tag = freeTagsByName.get(name);
                return (
                  <CheckboxItem
                    key={name}
                    checked={all}
                    keepOpen={false}
                    disabled={bulk.pending}
                    onCheckedChange={() =>
                      all
                        ? organize(
                            { remove_tags: [name] },
                            `Removed tag “${name}” from ${ticketsLabel(count)}`,
                          )
                        : organize(
                            { add_tags: [name] },
                            `Added tag “${name}” to ${ticketsLabel(count)}`,
                          )
                    }
                  >
                    <TagChoiceIcon
                      {...(tag && {
                        color: tag.color,
                        ...(tag.icon !== undefined && { icon: tag.icon }),
                      })}
                    />
                    {name}
                    {n > 0 && !all && (
                      <Meta>
                        {n} of {count}
                      </Meta>
                    )}
                  </CheckboxItem>
                );
              })}
            </>
          )}
          {((vocabulary?.groups.length ?? 0) > 0 || otherTags.length > 0) && (
            <Separator />
          )}
          <Item disabled={bulk.pending} onSelect={onAllTags}>
            <Search aria-hidden="true" />
            All tags…
          </Item>
        </SubContent>
      </Sub>
      <Separator />
      <TodayMenuItem kind="ticket" references={selection} />
      <Item
        onSelect={() =>
          void copyFromMenu(`${count} references`, selection.join(", "))
        }
      >
        <Copy aria-hidden="true" />
        Copy {count} references
      </Item>
      <Item aria-label="Clear selection" onSelect={bulk.clearSelection}>
        <X aria-hidden="true" />
        Clear selection
        <Shortcut>{shortcutLabel("list-clear-selection")}</Shortcut>
      </Item>
      <Separator />
      <Item
        variant="destructive"
        disabled={bulk.pending}
        onSelect={() => void trashSelected()}
      >
        <Trash2 aria-hidden="true" />
        Move {count} tickets to Trash
      </Item>
    </>
  );
}
