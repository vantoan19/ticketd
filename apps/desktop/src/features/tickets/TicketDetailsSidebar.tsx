import { Bell, Folder, Layers, MessageSquare, Plus, Tag } from "lucide-react";
import { useContext } from "react";
import { Button } from "@/components/ui/button";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { statusLabel } from "@/features/chats/model";
import { useChatFeature, useLinkedChats } from "@/features/chats/use-chats";
import { useChatAboutTicket } from "@/features/chats/use-ticket-chats";
import { PlanNavigation } from "@/features/documents/navigation";
import { MainObjectDetailsSection } from "@/features/tabs/MainObjectWorkspace";
import {
  isPromoteClick,
  type RecordClickOptions,
} from "@/features/tabs/record-tab-navigation";
import type { Project } from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";
import { linkLabel } from "./linked-work";
import { LinkedWorkDialogs } from "./LinkedWork";
import { useOpenTicket } from "./open-ticket";
import { reminderSummary } from "./reminder-summary";
import { StatusIcon } from "./StatusIcon";
import { useLinkedWork } from "./useLinkedWork";

/**
 * Ticket's own Details panel (`260px` inline column or docked popover when
 * remaining main width < 480px). Holds Properties, Relationships, and Chats
 * in collapsible sections.
 */
export function TicketDetailsSidebar({
  projects,
  plans,
  select,
  onNavigate,
}: {
  projects: Project[];
  plans: Plan[];
  select: (reference: string, options?: RecordClickOptions) => void;
  /** Called after navigating from a docked popover so it closes cleanly. */
  onNavigate?: (() => void) | undefined;
}) {
  const { record: ticket } = useOpenTicket();
  const reminder = useOpenTicket("reminder");
  const work = useLinkedWork();
  const { requestChat } = useChatFeature();
  const openPlan = useContext(PlanNavigation);
  const linkedChats = useLinkedChats({ kind: "ticket", id: ticket.id });
  const chats = linkedChats.list?.chats ?? [];

  const project = projects.find((item) => item.id === ticket.project_id);
  const plan = plans.find((item) => item.id === ticket.plan_id);
  const projectFolder =
    project && !project.archived ? (project.path ?? null) : null;
  const chatAbout = useChatAboutTicket(ticket, projectFolder);

  const relationships = work.rows;
  const reminderText =
    reminder.value && !ticket.trashed ? reminderSummary(reminder.value) : null;

  return (
    <div className="main-details-scroll" data-ticket-details-body="">
      {!ticket.trashed && <LinkedWorkDialogs work={work} />}

      <MainObjectDetailsSection title="Properties">
        <ul className="main-details-list" aria-label="Ticket properties">
          <li className="main-details-row" data-static="">
            <span className="main-details-row-icon" aria-hidden="true">
              <StatusIcon status={ticket.status} size={14} decorative />
            </span>
            <span className="main-details-row-label">{ticket.status}</span>
            <span className="main-details-row-meta">Status</span>
          </li>
          <li className="main-details-row" data-static="">
            <span className="main-details-row-icon" aria-hidden="true">
              <Folder size={14} />
            </span>
            <span className="main-details-row-label">
              {project ? project.name : "No project"}
            </span>
            <span className="main-details-row-meta">Project</span>
          </li>
          {plan && openPlan ? (
            <li>
              <button
                type="button"
                className="main-details-row"
                aria-label={`Open Plan ${plan.name}`}
                onClick={(event) => {
                  onNavigate?.();
                  if (isPromoteClick(event)) {
                    openPlan(plan.id, { promote: true, title: plan.name });
                  } else {
                    openPlan(plan.id);
                  }
                }}
              >
                <span className="main-details-row-icon" aria-hidden="true">
                  <Layers size={14} />
                </span>
                <span className="main-details-row-label">{plan.name}</span>
                <span className="main-details-row-meta">Plan</span>
              </button>
            </li>
          ) : (
            <li className="main-details-row" data-static="">
              <span className="main-details-row-icon" aria-hidden="true">
                <Layers size={14} />
              </span>
              <span className="main-details-row-label">
                {plan ? plan.name : "No plan"}
              </span>
              <span className="main-details-row-meta">Plan</span>
            </li>
          )}
          {ticket.tags.length > 0 && (
            <li className="main-details-row" data-static="">
              <span className="main-details-row-icon" aria-hidden="true">
                <Tag size={14} />
              </span>
              <span className="main-details-row-label">
                {ticket.tags.join(", ")}
              </span>
              <span className="main-details-row-meta">Tags</span>
            </li>
          )}
          {reminderText && (
            <li className="main-details-row" data-static="">
              <span className="main-details-row-icon" aria-hidden="true">
                <Bell size={14} />
              </span>
              <span className="main-details-row-label">{reminderText}</span>
              <span className="main-details-row-meta">Reminder</span>
            </li>
          )}
        </ul>
      </MainObjectDetailsSection>

      <MainObjectDetailsSection
        title="Relationships"
        count={relationships.length}
        actions={
          !ticket.trashed ? (
            <Button
              type="button"
              variant="ghost"
              size="xs"
              aria-label="Link a ticket"
              onClick={() => work.openLink("related")}
            >
              <Plus size={12} aria-hidden="true" />
            </Button>
          ) : undefined
        }
      >
        {relationships.length === 0 ? (
          <p className="main-details-empty">No relationships</p>
        ) : (
          <ul className="main-details-list" aria-label="Ticket relationships">
            {relationships.map((row) => (
              <li key={`${row.kind}:${row.reference}`}>
                <button
                  type="button"
                  className="main-details-row"
                  onClick={(event) => {
                    onNavigate?.();
                    if (isPromoteClick(event)) {
                      select(row.reference, { promote: true });
                    } else {
                      select(row.reference);
                    }
                  }}
                >
                  <span className="main-details-row-icon" aria-hidden="true">
                    <StatusIcon status={row.status} size={14} decorative />
                  </span>
                  <span className="main-details-row-label">
                    {row.reference} · {row.title}
                  </span>
                  <span className="main-details-row-meta">
                    {linkLabel(row.kind)}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </MainObjectDetailsSection>

      <MainObjectDetailsSection
        title="Chats"
        count={chats.length}
        actions={
          chatAbout ? (
            <Button
              type="button"
              variant="ghost"
              size="xs"
              aria-label="Chat about this ticket"
              onClick={() => {
                onNavigate?.();
                chatAbout();
              }}
            >
              <Plus size={12} aria-hidden="true" />
            </Button>
          ) : undefined
        }
      >
        {chats.length === 0 ? (
          <p className="main-details-empty">No linked Chats</p>
        ) : (
          <ul className="main-details-list" aria-label="Ticket Chats">
            {chats.map((chat) => (
              <li
                key={
                  chat.sub_agent ? `${chat.id}:${chat.sub_agent.id}` : chat.id
                }
              >
                <button
                  type="button"
                  className="main-details-row"
                  onClick={() => {
                    onNavigate?.();
                    requestChat({
                      kind: "open",
                      chatId: chat.id,
                      retention: chat.retention,
                      from: ticket.reference,
                    });
                  }}
                >
                  <span className="main-details-row-icon" aria-hidden="true">
                    {chat.harness_id ? (
                      <HarnessMark
                        harness={chat.harness_id}
                        name={chat.harness_name}
                        decorative
                      />
                    ) : (
                      <MessageSquare size={14} />
                    )}
                  </span>
                  <span className="main-details-row-label">{chat.title}</span>
                  <span className="main-details-row-meta">
                    {statusLabel(chat.status)}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </MainObjectDetailsSection>
    </div>
  );
}
