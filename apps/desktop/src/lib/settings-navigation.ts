import { createContext } from "react";
import type { SettingsPageId } from "@/features/settings/settings-sections";

export type SourceControlTarget = { githubHost: string; projectId?: string };

export type SettingsTarget = SourceControlTarget | { projectId: string };

export type NavigateSettings = (
  page: SettingsPageId,
  target?: SettingsTarget,
) => void;

/**
 * Opens one Settings page from anywhere, for a fix that lives there: "Change
 * limit" opens Attachments, "Set up Google Drive" opens Google Drive. Null
 * outside the app shell (a test, a preview), where the link is left out.
 */
export const SettingsNavigation = createContext<NavigateSettings | null>(null);

/** Leaves Settings for a view of the app. Null outside the app shell. */
export const ViewNavigation = createContext<
  ((view: "agents" | "automations") => void) | null
>(null);
