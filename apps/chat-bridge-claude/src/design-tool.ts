// The Design commands as a tool of a person's own Chat: the request they sent is the
// permission, so a call asks nothing (ADR 0081). It only runs `ticketd design …` with
// the session's own environment, and so the same live session proof. ticketd's core
// still decides what may be saved.

import { execFile } from "node:child_process";
import {
  createSdkMcpServer,
  tool,
  type CanUseTool,
} from "@anthropic-ai/claude-agent-sdk";
import { z } from "zod";
import type { DesignTool } from "./protocol";

/** The name of the server and of its one tool. */
export const DESIGN_TOOL = "ticketd_design";

const MAX_ARGUMENTS = 64;
const MAX_ARGUMENT_BYTES = 64 * 1024;
const MAX_STDIN_BYTES = 1024 * 1024;
const MAX_OUTPUT_BYTES = 256 * 1024;
const RUN_TIMEOUT_MS = 120_000;

interface Call {
  arguments: string[];
  stdin?: string | undefined;
}

/**
 * Whether Claude Code says this call is for the tool this bridge registered. A person
 * can have a server with the same name, so where the server comes from decides:
 * only the SDK host can register one with the source `sdk`. A Claude Code that does
 * not say where a server comes from asks the person, as for any other tool.
 */
export function isDesignTool(
  toolName: string,
  server: Parameters<CanUseTool>[2]["mcpServer"],
) {
  return (
    toolName === `mcp__${DESIGN_TOOL}__${DESIGN_TOOL}` &&
    server?.source === "sdk" &&
    server.name === DESIGN_TOOL
  );
}

/** Why the call is not run; the input is the Agent's and is not trusted. */
function refusal({ verbs, refused_options }: DesignTool, call: Call) {
  const [verb = ""] = call.arguments;
  if (!verbs.includes(verb)) {
    return `give a Design command first: ${verbs.join(", ")}. Run other commands in the shell.`;
  }
  if (
    call.arguments.some(
      (argument) =>
        argument.includes("\0") ||
        Buffer.byteLength(argument) > MAX_ARGUMENT_BYTES,
    )
  ) {
    return "each argument must be a string without NUL under 64 KiB";
  }
  if (
    call.arguments.some((argument) =>
      refused_options.includes(argument.split("=", 1)[0] ?? ""),
    )
  ) {
    return "the Workspace cannot be chosen";
  }
  if (Buffer.byteLength(call.stdin ?? "") > MAX_STDIN_BYTES) {
    return "`stdin` must be a string under 1 MiB";
  }
  return undefined;
}

const answer = (text: string, failed: boolean) => ({
  content: [{ type: "text" as const, text }],
  ...(failed && { isError: true }),
});

/**
 * Runs the program the host named, never one looked up on PATH, with no shell, in the
 * Chat's folder. `stop` ends it with the session or the call.
 */
function run(design: DesignTool, cwd: string, call: Call, stop: AbortSignal) {
  return new Promise<ReturnType<typeof answer>>((resolve) => {
    const failed = (why: string) =>
      resolve(answer(`${DESIGN_TOOL} tool: ${why}`, true));
    const why = refusal(design, call);
    if (why) return failed(why);
    const child = execFile(
      design.cli,
      ["design", ...call.arguments],
      {
        cwd,
        env: process.env,
        maxBuffer: MAX_OUTPUT_BYTES,
        timeout: RUN_TIMEOUT_MS,
        windowsHide: true,
        signal: stop,
      },
      (error, stdout, stderr) => {
        let text = [stdout.trimEnd(), stderr.trimEnd()]
          .filter(Boolean)
          .join("\n");
        if (!error) return resolve(answer(text, false));
        if (error.code === "ERR_CHILD_PROCESS_STDIO_MAXBUFFER") {
          text += `\n[output cut at ${MAX_OUTPUT_BYTES} bytes]`;
        } else if (typeof error.code === "number") {
          text += `\n[exit status: ${error.code}]`;
        } else if (stop.aborted) {
          return failed("the command was stopped");
        } else if (error.killed) {
          return failed(
            `the command took over ${RUN_TIMEOUT_MS / 1000} seconds`,
          );
        } else {
          return failed(
            `could not run the ticketd command line: ${error.message}`,
          );
        }
        resolve(answer(text, true));
      },
    );
    // A command that ends before it reads its input closes the pipe first.
    child.stdin?.on("error", () => {});
    child.stdin?.end(call.stdin ?? "");
  });
}

/** The in-process server of one session, holding its one tool. */
export function designServer(
  design: DesignTool,
  cwd: string,
  ended: AbortSignal,
) {
  return createSdkMcpServer({
    name: DESIGN_TOOL,
    // Claude Code can hide the tools of servers until they are searched for.
    alwaysLoad: true,
    tools: [
      tool(
        DESIGN_TOOL,
        design.description,
        {
          arguments: z
            .array(z.string())
            .min(1)
            .max(MAX_ARGUMENTS)
            .describe(
              "What would follow `ticketd design`, one string each, the command first.",
            ),
          stdin: z
            .string()
            .optional()
            .describe("Text for a command that reads standard input (`-`)."),
        },
        (call, extra) => {
          const signal = (extra as { signal?: AbortSignal }).signal;
          return run(
            design,
            cwd,
            call,
            signal ? AbortSignal.any([ended, signal]) : ended,
          );
        },
      ),
    ],
  });
}
