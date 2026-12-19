import {
  Bell,
  ChevronDown,
  Eye,
  Folder,
  Layers,
  List,
  MessageSquare,
  MessagesSquare,
  Paperclip,
  Plus,
} from "lucide-react";
import { useContext, useEffect, useState } from "react";
import { statusLabel } from "@/features/chats/model";
import { useChatFeature, useLinkedChats } from "@/features/chats/use-chats";
import { PlanNavigation } from "@/features/documents/navigation";
import { MainObjectDetailsSection } from "@/features/tabs/MainObjectWorkspace";
import {
  isPromoteClick,
  type RecordClickOptions,
} from "@/features/tabs/record-tab-navigation";
import type { Project } from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";
import { acceptanceSection } from "./acceptance-section";
import { withoutBom } from "./mention-passage";
import { revealTicketDescription } from "./description-navigation";
import { scrollDetailToElement } from "./detail-scroll";
import { linkLabel, type LinkKind } from "./linked-work";
import { TicketCommandPicker } from "./TicketCommandPicker";
import { LinkedWorkDialogs } from "./LinkedWork";
import { useOpenTicket } from "./open-ticket";
import { useFollow } from "./use-follow";
import { reminderSummary } from "./reminder-summary";
import { StatusIcon } from "./StatusIcon";
import { useLinkedWork } from "./useLinkedWork";
import "./properties.css";

/** Details rows are 30px: a short name for the link, the full one in the Linked section. */
function detailsLinkLabel(kind: LinkKind): string {
  return kind === "related" ? "Related" : linkLabel(kind);
}

const TAG_TONES = ["red", "blue", "teal", "purple", "green", "orange"] as const;

/** A stable dot colour per tag name, so a tag looks the same everywhere. */
function tagTone(tag: string): (typeof TAG_TONES)[number] {
  let hash = 0;
  for (const char of tag) hash = (hash * 31 + char.charCodeAt(0)) >>> 0;
  return TAG_TONES[hash % TAG_TONES.length] ?? "red";
}

const PAGE_SECTIONS = [
  {
    key: "files",
    label: "Files",
    icon: Paperclip,
    selector: 'section.ticket-files [data-slot="section-header"] h2',
  },
  {
    key: "activity",
    label: "Activity",
    icon: MessageSquare,
    selector: 'section.activity [data-slot="section-header"] h2',
  },
] as const;

/** The page sections that are on screen now, watched as the page changes. */
function usePageSections(): {
  files: boolean;
  activity: boolean;
} {
  const read = () => ({
    files: Boolean(document.querySelector(PAGE_SECTIONS[0].selector)),
    activity: Boolean(document.querySelector(PAGE_SECTIONS[1].selector)),
  });
  const [present, setPresent] = useState(read);
  useEffect(() => {
    const root =
      document.querySelector(".ticket-detail .detail-scroll") ?? document.body;
    const update = () =>
      setPresent((previous) => {
        const next = read();
        return previous.files === next.files &&
          previous.activity === next.activity
          ? previous
          : next;
      });
    update();
    const observer = new MutationObserver(update);
    observer.observe(root, { childList: true, subtree: true });
    return () => observer.disconnect();
  }, []);
  return present;
}

/**
 * Ticket's own Details panel (`260px` inline column or docked popover when
 * remaining main width < 480px). Holds Properties, Attention, Linked, and Chats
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
  const { record: ticket, changed } = useOpenTicket();
  const reminder = useOpenTicket("reminder");
  const follow = useFollow(ticket.trashed ? null : ticket.reference);
  const work = useLinkedWork();
  const { requestChat } = useChatFeature();
  const openPlan = useContext(PlanNavigation);
  const linkedChats = useLinkedChats({ kind: "ticket", id: ticket.id });
  const chats = linkedChats.list?.chats ?? [];

  const project = projects.find((item) => item.id === ticket.project_id);
  const plan = plans.find((item) => item.id === ticket.plan_id);

  const picker = { ticket, projects, plans, refresh: changed };
  const present = usePageSections();
  const hasAcceptance =
    (acceptanceSection(withoutBom(ticket.body))?.total ?? 0) > 0;
  const relationships = work.rows;
  const reminderText =
    reminder.value && !ticket.trashed ? reminderSummary(reminder.value) : null;

  return (
    <div className="main-details-scroll" data-ticket-details-body="">
      {!ticket.trashed && <LinkedWorkDialogs work={work} />}

      <MainObjectDetailsSection title="Properties">
        <div role="list" aria-label="Ticket properties">
          <div className="main-details-fact" role="listitem">
            <span className="main-details-fact-key">Status</span>
            <TicketCommandPicker
              {...picker}
              scope="Status"
              trigger={
                <button
                  type="button"
                  className="main-details-fact-value main-details-fact-value-btn"
                  aria-label={`Status: ${ticket.status}`}
                  disabled={ticket.trashed}
                >
                  <span className="main-details-fact-icon" aria-hidden="true">
                    <StatusIcon status={ticket.status} size={15} decorative />
                  </span>
                  <span className="main-details-fact-text">
                    {ticket.status}
                  </span>
                  <ChevronDown
                    size={12}
                    className="ticket-details-chevron"
                    aria-hidden="true"
                  />
                </button>
              }
            />
          </div>
          <div className="main-details-fact" role="listitem">
            <span className="main-details-fact-key">Project</span>
            <TicketCommandPicker
              {...picker}
              scope="Project"
              trigger={
                <button
                  type="button"
                  className="main-details-fact-value main-details-fact-value-btn"
                  aria-label={`Project: ${project ? project.name : "none"}`}
                  disabled={ticket.trashed}
                >
                  <span className="main-details-fact-icon" aria-hidden="true">
                    <Folder size={14} />
                  </span>
                  <span className="main-details-fact-text">
                    {project ? project.name : "No project"}
                  </span>
                </button>
              }
            />
          </div>
          <div className="main-details-fact" role="listitem">
            <span className="main-details-fact-key">Plan</span>
            {plan && openPlan ? (
              <button
                type="button"
                className="main-details-fact-value main-details-fact-value-btn"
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
                <span className="main-details-fact-icon" aria-hidden="true">
                  <Layers size={14} />
                </span>
                <span className="main-details-fact-text">{plan.name}</span>
              </button>
            ) : (
              <TicketCommandPicker
                {...picker}
                scope="Plan"
                trigger={
                  <button
                    type="button"
                    className="main-details-fact-value main-details-fact-value-btn"
                    aria-label={`Plan: ${plan ? plan.name : "none"}`}
                    disabled={ticket.trashed}
                  >
                    <span className="main-details-fact-icon" aria-hidden="true">
                      <Layers size={14} />
                    </span>
                    <span className="main-details-fact-text">
                      {plan ? plan.name : "No plan"}
                    </span>
                  </button>
                }
              />
            )}
          </div>
          <div className="main-details-fact" role="listitem">
            <span className="main-details-fact-key">Tags</span>
            <TicketCommandPicker
              {...picker}
              scope="Tags"
              trigger={
                <button
                  type="button"
                  className="main-details-fact-value main-details-fact-value-btn"
                  aria-label={`Tags: ${ticket.tags.length ? ticket.tags.join(", ") : "none"}`}
                  disabled={ticket.trashed}
                >
                  {ticket.tags.length > 0 ? (
                    <span className="main-details-tagset">
                      {ticket.tags.map((tag) => (
                        <span key={tag} className="main-details-tag">
                          <span
                            className="main-details-tag-dot"
                            data-tag-tone={tagTone(tag)}
                            aria-hidden="true"
                          />
                          {tag}
                        </span>
                      ))}
                    </span>
                  ) : (
                    <span className="main-details-fact-text">No tags</span>
                  )}
                </button>
              }
            />
          </div>
        </div>
      </MainObjectDetailsSection>

      {(reminderText || follow.following) && (
        <MainObjectDetailsSection title="Attention">
          <ul className="main-details-list" aria-label="Ticket attention">
            {reminderText && (
              <li className="main-details-row" data-static="">
                <span className="main-details-row-icon" aria-hidden="true">
                  <Bell size={14} />
                </span>
                <span className="main-details-row-label">{reminderText}</span>
              </li>
            )}
            {follow.following && (
              <li className="main-details-row" data-static="">
                <span className="main-details-row-icon" aria-hidden="true">
                  <Eye size={14} />
                </span>
                <span className="main-details-row-label">Following</span>
              </li>
            )}
          </ul>
        </MainObjectDetailsSection>
      )}

      <MainObjectDetailsSection title="Linked" count={relationships.length}>
        {relationships.length === 0 && ticket.trashed ? (
          <p className="main-details-empty">Nothing linked</p>
        ) : relationships.length === 0 ? null : (
          <ul className="main-details-list" aria-label="Linked tickets">
            {relationships.map((row) => (
              <li key={`${row.kind}:${row.reference}`}>
                <button
                  type="button"
                  className="main-details-row"
                  // Design v4 shows the reference and a short link name; the title is read out.
                  aria-label={`${row.reference} ${row.title}, ${detailsLinkLabel(row.kind)}`}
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
                    {row.reference}
                  </span>
                  <span className="main-details-row-meta">
                    {detailsLinkLabel(row.kind)}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}
        {!ticket.trashed && (
          <button
            type="button"
            className="main-details-row"
            onClick={() => work.openLink("related")}
          >
            <span className="main-details-row-icon" aria-hidden="true">
              <Plus size={14} />
            </span>
            <span className="main-details-row-label">Link ticket</span>
          </button>
        )}
      </MainObjectDetailsSection>

      <MainObjectDetailsSection title="Chats" count={chats.length}>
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
                    <MessagesSquare size={14} />
                  </span>
                  <span className="main-details-row-label">
                    {chat.title}
                    <span className="sr-only">
                      , {chat.harness_name}, {statusLabel(chat.status)}
                    </span>
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </MainObjectDetailsSection>

      {(hasAcceptance || present.files || present.activity) && (
        <MainObjectDetailsSection title="On this page">
          <ul className="main-details-list" aria-label="On this page">
            {hasAcceptance && (
              <li>
                <button
                  type="button"
                  className="main-details-row"
                  onClick={() => {
                    onNavigate?.();
                    revealTicketDescription(ticket.id, "acceptance");
                  }}
                >
                  <span className="main-details-row-icon" aria-hidden="true">
                    <List size={14} />
                  </span>
                  <span className="main-details-row-label">
                    Acceptance criteria
                  </span>
                </button>
              </li>
            )}
            {PAGE_SECTIONS.filter(({ key }) => present[key]).map(
              ({ key, label, icon: Icon, selector }) => (
                <li key={key}>
                  <button
                    type="button"
                    className="main-details-row"
                    onClick={() => {
                      onNavigate?.();
                      const target =
                        document.querySelector<HTMLElement>(selector);
                      const scroller =
                        target?.closest<HTMLElement>(".detail-scroll");
                      if (!target) return;
                      target.tabIndex = -1;
                      target.focus({ preventScroll: true });
                      if (scroller) scrollDetailToElement(scroller, target, 24);
                    }}
                  >
                    <span className="main-details-row-icon" aria-hidden="true">
                      <Icon size={14} />
                    </span>
                    <span className="main-details-row-label">{label}</span>
                  </button>
                </li>
              ),
            )}
          </ul>
        </MainObjectDetailsSection>
      )}
    </div>
  );
}
