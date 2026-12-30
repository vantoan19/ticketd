import { invoke } from "@/lib/api/bridge-failure";
import { g, type Infer } from "@/lib/wire-guard";

const logLevelSchema = g.object({
  /** `info`, `debug`, or the TICKETD_LOG filter itself. */
  level: g.string(),
  /** Detailed logging is on. */
  debug: g.boolean(),
  /** The TICKETD_LOG filter that overrides detailed logging, if one was set at launch. */
  env_override: g.string().nullable(),
  /**
   * When the open report started, while one is open. Detailed logging stays on, across a
   * restart, until the report is saved or cancelled.
   */
  report_started_at: g.string().nullable(),
});
export type LogLevel = Infer<typeof logLevelSchema>;

const errorGroupsSchema = g.array(
  g.object({
    target: g.string(),
    kind: g.string(),
    level: g.enum(["ERROR", "WARN"]),
    count: g.number(),
    first_seen: g.string(),
    last_seen: g.string(),
  }),
);
export type ErrorGroup = Infer<typeof errorGroupsSchema>[number];

const exportedSchema = g.object({ path: g.string(), bytes: g.number() });
export type DiagnosticsExport = Infer<typeof exportedSchema>;

const issueDetailsSchema = g.object({
  version: g.string(),
  environment: g.string(),
});
/** What GitHub's bug form takes for its own `version` and `environment` fields. */
export type IssueDetails = Infer<typeof issueDetailsSchema>;

/** Settings → Diagnostics: the local logs, and the redacted report made from them. */
export const diagnosticsClient = {
  async logLevel() {
    return logLevelSchema.parse(await invoke("diagnostics_log_level"));
  },
  /** Opens a report: detailed logging stays on, across a restart, until it is saved or cancelled. */
  async startReport() {
    return logLevelSchema.parse(await invoke("diagnostics_start_report"));
  },
  /** Cancels the open report and turns detailed logging off. */
  async cancelReport() {
    return logLevelSchema.parse(await invoke("diagnostics_cancel_report"));
  },
  /** Shows the logs folder in the file manager. */
  async openLogsFolder() {
    await invoke("diagnostics_open_logs_folder");
  },
  /** Warnings and errors grouped by kind, most recently seen first. */
  async recentErrors() {
    return errorGroupsSchema.parse(await invoke("diagnostics_recent_errors"));
  },
  /** The file name a new export suggests in the save dialog. */
  async exportFileName() {
    return g.string().parse(await invoke("diagnostics_export_file_name"));
  },
  /** The version and system for GitHub's bug form. */
  async issueDetails() {
    return issueDetailsSchema.parse(await invoke("diagnostics_issue_details"));
  },
  /**
   * Writes the redacted report to `destination`, then ends the open report. A report that
   * cannot be written stays open. Nothing is sent anywhere.
   */
  async saveReport(destination: string) {
    return exportedSchema.parse(
      await invoke("diagnostics_save_report", { destination }),
    );
  },
};
