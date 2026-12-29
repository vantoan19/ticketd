import { z } from "zod";

export const connectorCallSummarySchema = z.object({
  connector: z.string(),
  target: z.string(),
  outcome: z.enum(["made", "declined", "blocked", "not_made", "not_confirmed"]),
  link: z.string().nullable(),
  why: z.string().nullable(),
});

export type ConnectorCallSummary = z.infer<typeof connectorCallSummarySchema>;

export function connectorName(
  connector: string,
  installed?: ReadonlyMap<string, string>,
) {
  switch (connector) {
    case "linear":
      return "Linear";
    case "github":
      return "GitHub";
    case "notion":
      return "Notion";
    case "atlassian":
      return "Jira and Confluence";
    case "development":
      return "Development";
    default:
      return installed?.get(connector) ?? connector;
  }
}

export function connectorOutcomeLabel(
  outcome: ConnectorCallSummary["outcome"],
) {
  switch (outcome) {
    case "made":
      return "Made";
    case "declined":
      return "Declined";
    case "blocked":
      return "Blocked";
    case "not_made":
      return "Not made";
    case "not_confirmed":
      return "Not confirmed";
  }
}
