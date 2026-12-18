import type { ReactNode } from "react";
import type { StatusDotTone } from "@/components/ui/status-dot";

export type SyncStatusTone = Extract<
  StatusDotTone,
  "positive" | "attention" | "neutral"
>;

export type SyncStatusLink = {
  label: string;
  onClick: () => void;
  icon?: ReactNode;
  busy?: boolean;
  external?: boolean;
  closeOnSelect?: boolean;
  disabled?: boolean;
};

export type SyncStatusCard = {
  plan?: ReactNode;
  status?: ReactNode;
  description?: ReactNode;
  facts?: readonly { label: string; value: ReactNode }[];
  children?: ReactNode;
  primary?: {
    label: string;
    icon?: ReactNode;
    onClick: () => void;
    busy?: boolean;
    disabled?: boolean;
    closeOnSelect?: boolean;
  };
  links?: readonly SyncStatusLink[];
};

export type SyncStatusRow = {
  /** Stable across reads and unique within the popup. */
  id: string;
  name: string;
  icon: ReactNode;
  detail?: ReactNode;
  /** A dot beside the detail, when the detail is a state. */
  tone?: SyncStatusTone;
  urgency?: "attention" | "offline" | "pending" | "slowed" | "setup";
  /** Work in progress is independent of urgency. */
  busy?: boolean;
  placeholder?: boolean;
  action?: {
    label: string;
    onClick: () => void;
    disabled?: boolean;
    icon?: ReactNode;
    kind?: "text";
    closeOnSelect?: boolean;
  };
  card?: SyncStatusCard;
};

export type SyncStatusGroup = {
  id: string;
  label: string;
  rows: readonly SyncStatusRow[];
  action?: SyncStatusLink;
};
