import { spawn } from "node:child_process";
import { once } from "node:events";
import { appendFileSync, existsSync, readFileSync } from "node:fs";
import { createConnection } from "node:net";
import { createInterface } from "node:readline";
import { setTimeout as pause } from "node:timers/promises";

async function fixtureConnection(port) {
  const socket = createConnection(Number(port), "127.0.0.1");
  await once(socket, "connect");
  // The controller may close a held connection after canceling its request.
  socket.on("error", () => {});
  return socket;
}

async function waitForRelease(socket, signal) {
  socket.setTimeout(30_000, () =>
    socket.destroy(new Error("fixture release timed out")),
  );
  const released = once(socket, "end", { signal });
  socket.write("ready");
  try {
    await released;
  } finally {
    socket.setTimeout(0);
  }
}

if (process.argv[2] === "descendant") {
  process.on("SIGTERM", () => {});
  const socket = await fixtureConnection(process.argv[3]);
  socket.write("ready");
  process.send?.("ready");
  // A broken test can keep this helper alive for at most six seconds.
  await pause(6_000);
  socket.end();
  process.exit(0);
}

const now = "2026-02-01T00:00:00Z";
const provider = "scripted";
const schema = {
  fields: [
    { key: "mode", label: "Mode", type: "text", required: true },
    { key: "address", label: "Address", type: "text" },
    { key: "baseUrl", label: "Instance", type: "text" },
    { key: "site_name", label: "Site name", type: "text" },
    {
      key: "teams",
      label: "Teams",
      type: "multi_select",
      max_items: 5,
      options: { source: "dynamic", depends_on: ["address"] },
    },
    { key: "port", label: "Fixture port", type: "text" },
    { key: "hold_page", label: "Discovery page to hold", type: "text" },
    {
      key: "page_key",
      label: "Page key",
      type: "secret",
      show_if: "hold_page",
    },
    {
      key: "fixture_key",
      label: "Fixture key",
      type: "secret",
      show_if: "mode",
      pattern: {
        regex: "^(private-|mv3k2$)",
        message: "must start with private-",
      },
    },
  ],
};
if (process.argv[2] === "extra-key") {
  schema.fields.push({ key: "extra_key", label: "Extra key", type: "secret" });
}
if (process.argv[2] === "required-key") {
  schema.fields.find(({ key }) => key === "fixture_key").required = true;
}
if (process.argv[2] === "future-field") {
  schema.fields[0].type = "future_field";
}
const hangHelloFlag = process.argv[2] === "hang-hello" ? process.argv[3] : null;
const hangHelloMode = () =>
  hangHelloFlag && existsSync(hangHelloFlag)
    ? readFileSync(hangHelloFlag, "utf8").trim()
    : null;
const handshakePortFile =
  process.argv[2] === "hold-handshake" ? process.argv[3] : null;
const holdingHandshake = () =>
  handshakePortFile && existsSync(handshakePortFile);
const replacement = process.argv[2] === "first-save-replacement";
const description = {
  provider,
  name: replacement ? process.argv[3] : "Scripted source",
  contract_version: 2,
  capabilities: ["discover", "fetch", "publish", "comments"],
  schema,
  presentation: {},
};

function issue(id, title, category = "open", name = "Done", author = "octo") {
  return {
    reference: {
      identity: { provider, id },
      locator: "o/r#" + id,
      partition: "o/r",
    },
    display: "o/r#" + id,
    title,
    state: { category, name },
    url: "https://example.invalid/issues/" + id,
    body: "",
    assignees: [],
    labels: [],
    author,
    created_at: now,
    updated_at: now,
  };
}
const first = issue("1", "First issue");
const last = issue("2", "Issue after the empty page");
const moved = { ...first, title: "First issue after a move" };
const closure = {
  1: issue("1", "Issue state probe", "open", "Done"),
  2: issue("2", "Issue state probe", "completed", "Released"),
  3: issue("3", "Issue state probe", "unknown", "Closed"),
  4: issue("4", "Issue state probe", "unknown", "Completed"),
};
const problem = (kind, message, classification, detail) => ({
  error: {
    code: -32000,
    message,
    data: { code: kind, class: classification, message, detail },
  },
});
let reads = 0;
const published = [];
const lifetimeSockets = [];
const retirementSockets = new Map();

async function dispatch({ id, method, params }, signal) {
  if (method === "describe") {
    if (holdingHandshake()) {
      const socket = await fixtureConnection(
        readFileSync(handshakePortFile, "utf8"),
      );
      try {
        await waitForRelease(socket, signal);
      } finally {
        socket.end();
      }
    }
    const helloMode = hangHelloMode();
    if (helloMode) {
      await pause(
        30_000,
        undefined,
        helloMode === "cooperative" ? { signal } : {},
      );
      return null;
    }
    const accepts = params.contract_versions.includes(2);
    return {
      result: {
        contract_versions: [2],
        contract_version: accepts ? 2 : null,
        version: "0.0.1",
        description: accepts ? description : null,
      },
    };
  }
  if (
    typeof params.connection_id !== "string" ||
    params.connection_id.length === 0
  ) {
    return problem("protocol", "missing connection ID", "system");
  }
  const { mode, port, fixture_key: credential } = params.config;
  const replacingKey = process.argv[2] === "replace-key";
  const knownCredential =
    credential === "private-first" ||
    (replacingKey && credential === "private-second");
  if (
    process.env.TICKETD_SOURCE_SCRIPTED_FIXTURE_KEY ||
    process.env.TICKETD_SOURCE_SCRIPTED_FIXTURE_KEY_COMMAND ||
    (typeof credential === "string" &&
      Object.values(process.env).includes(credential))
  ) {
    return problem(
      "protocol",
      "credential reached the process environment",
      "system",
    );
  }
  if (typeof credential === "string") {
    const middle = Math.floor(credential.length / 2);
    process.stderr.write(`fragment ${credential.slice(0, middle)}`);
    await pause(10);
    process.stderr.write(
      `${credential.slice(middle)}\nencoded ${Buffer.from(credential).toString("base64")}\n`,
    );
    if (mode === "secret_stdout") {
      process.stdout.write(
        `not RPC: ${credential} ${encodeURIComponent(credential)}\n`,
      );
      return null;
    }
    if (mode === "secret_error") {
      return problem(
        "unauthenticated",
        `tracker refused ${credential}`,
        "auth",
      );
    }
    if (mode === "safe_detail") {
      return problem(
        "protocol",
        "could not read the tracker",
        "system",
        "fixture_response_missing",
      );
    }
    if (mode === "private_detail") {
      return problem(
        "protocol",
        "could not read the tracker",
        "system",
        "Private ticket for someone@example.invalid",
      );
    }
    if (mode === "credential_detail") {
      return problem(
        "protocol",
        "could not read the tracker",
        "system",
        credential,
      );
    }
    if (mode === "secret_result") {
      return { result: { unexpected: credential } };
    }
    if (mode === "embedded_secret_result") {
      return { result: { title: `prefix${credential}suffix` } };
    }
  }
  if (mode === "broken") {
    process.stdout.write("not a protocol message\n");
    return null;
  }
  if (mode === "oversized") {
    process.stdout.write("x".repeat(4 * 1024 * 1024 + 1));
    await pause(6_000);
    return null;
  }
  if (mode === "hang") {
    await pause(6_000);
    return null;
  }
  if (mode === "crash") process.exit(42);
  if (mode === "orphan") {
    const child = spawn(
      process.execPath,
      [import.meta.filename, "descendant", port],
      {
        stdio: ["ignore", "inherit", "inherit", "ipc"],
      },
    );
    await new Promise((resolve, reject) => {
      child.once("message", resolve);
      child.once("error", reject);
    });
    process.exit(42);
  }

  if (process.argv[2] === "refresh-approval") {
    const refreshing = existsSync(process.argv[3]);
    const label = process.argv[4];
    if (method === "discover") {
      const first = issue(
        "1",
        `${label} ${refreshing ? "updated" : "fixture"}`,
      );
      if (refreshing)
        first.updated_at =
          label === "B" ? "2026-02-03T00:00:00Z" : "2026-02-02T00:00:00Z";
      const issues =
        refreshing && label === "A" ? [first, issue("2", "A import")] : [first];
      const skipped =
        refreshing && label !== "Z"
          ? [
              {
                code: process.argv[5] ?? "forbidden",
                class: "auth",
                message: label + " warning",
                partition: "o/hidden",
              },
            ]
          : [];
      return { result: { issues, next_cursor: null, skipped } };
    }
    if (method === "conversation") {
      if (refreshing && label === "Z") {
        await waitForRelease(await fixtureConnection(port));
      }
      return { result: { comments: [], events: [] } };
    }
  }
  if (
    process.argv[2] === "hold-reply" &&
    method === process.argv[3] &&
    existsSync(process.argv[4]) &&
    (method !== "discover" || params.cursor === "2")
  ) {
    const socket = await fixtureConnection(port);
    try {
      await waitForRelease(socket);
    } finally {
      socket.end();
    }
    if (process.argv[5] === "reject-credentials") {
      return problem("unauthenticated", "fixture credentials rejected", "auth");
    }
  }
  if (replacingKey && method === process.argv[3]) {
    const flag = process.argv[4];
    if (method === "publish") {
      appendFileSync(`${flag}.requests`, "request\n");
    }
    if (credential === "private-first" && existsSync(flag)) {
      if (readFileSync(flag, "utf8") === "expired") {
        return problem(
          "unauthenticated",
          "fixture credentials rejected",
          "auth",
        );
      }
      if (method !== "discover" || params.cursor === "2") {
        const socket = await fixtureConnection(port);
        try {
          await waitForRelease(socket);
        } finally {
          socket.end();
        }
        return problem(
          "unauthenticated",
          "fixture credentials rejected",
          "auth",
        );
      }
    }
  }
  switch (method) {
    case "check_connection":
      if (mode === "lifetime") {
        const socket = await fixtureConnection(port);
        lifetimeSockets.push(socket);
        socket.write("ready");
      }
      if (mode === "noisy") process.stderr.write("x".repeat(150_000));
      return {
        result: {
          connection: {
            account: ["session", "idle_noise", "lifetime"].includes(mode)
              ? `${params.connection_id}:${process.pid}`
              : mode === "credential_account" && !knownCredential
                ? "another-account"
                : replacement
                  ? process.argv[4]
                  : "octo",
            site: "fixture",
          },
          derived: {
            partitions: ["o/r"],
            discovery_scope: "",
            publication: { destinations: ["o/r"], case_insensitive: false },
          },
        },
      };
    case "validate":
    case "options":
      return { result: [] };
    case "discover": {
      const holdPage = params.config?.hold_page;
      const holding =
        holdPage === undefined ||
        params.cursor === (holdPage === "final" ? "2" : null);
      if (
        holding &&
        !replacement &&
        (process.argv[2] !== "hold-discovery" || existsSync(process.argv[3])) &&
        (mode === "retire_cooperative" || mode === "retire_ignore")
      ) {
        const socket = await fixtureConnection(port);
        retirementSockets.set(id, {
          socket,
          cooperative: mode === "retire_cooperative",
        });
        if (mode === "retire_ignore") process.on("SIGTERM", () => {});
        await waitForRelease(socket, signal);
      }
      if (mode === "missing_creation") {
        return {
          result: {
            issues: [{ ...first, created_at: "" }],
            next_cursor: null,
            skipped: [],
          },
        };
      }
      if (["slow_progress", "cooperative", "ignore_cancel"].includes(mode)) {
        const repeats = mode === "slow_progress" ? 6 : 100;
        for (let completed = 1; completed <= repeats; completed += 1) {
          await pause(90, undefined, { signal });
          process.stdout.write(
            JSON.stringify({
              jsonrpc: "2.0",
              method: "progress",
              params: { id, completed, total: repeats },
            }) + "\n",
          );
        }
      }
      const pages = new Map([
        [null, [[first], "1"]],
        ["1", [[], "2"]],
        ["2", [[moved, last], null]],
      ]);
      const [issues, next_cursor] = pages.get(params.cursor) ?? [[], null];
      return {
        result: {
          issues,
          next_cursor: holdPage === "only" ? null : next_cursor,
          skipped: [],
        },
      };
    }
    case "fetch": {
      const id = params.reference.identity.id;
      if (
        id === "33" &&
        ["hold-publication", "hold-publication-confirmed"].includes(mode)
      ) {
        return { result: issue("33", "Publish once") };
      }
      const found =
        mode === "closure" ? closure[id] : id === "1" ? first : last;
      if (found && mode === "malformed_update") {
        return { result: { ...found, updated_at: "unknown" } };
      }
      return found
        ? { result: found }
        : problem(
            id === "5" ? "not_found" : "forbidden",
            "issue unavailable",
            id === "5" ? "config" : "auth",
          );
    }
    case "conversation": {
      if (mode === "rate_limited_conversation") {
        return problem("rate_limited", "conversation read paused", "transient");
      }
      const comment = (id, body) => ({
        id,
        author: "alice",
        body,
        url: first.url,
        created_at: now,
        updated_at: now,
      });
      reads += 1;
      return {
        result: {
          comments: [
            comment("101", reads === 1 ? "original" : "edited"),
            comment("102", "second"),
          ],
          events:
            mode === "future_events"
              ? [
                  {
                    id: "201",
                    kind: { event: "future_event", category: { extra: true } },
                    actor: null,
                    subject: null,
                    created_at: now,
                  },
                  {
                    id: "202",
                    kind: { event: "assigned" },
                    actor: null,
                    subject: "alice",
                    created_at: now,
                  },
                ]
              : [],
        },
      };
    }
    case "publish":
      if (["hold-publication", "hold-publication-confirmed"].includes(mode)) {
        const socket = await fixtureConnection(port);
        try {
          await waitForRelease(socket, signal);
        } catch (error) {
          // The tracker has already created the issue by the time cancel arrives.
          if (mode !== "hold-publication-confirmed" || !signal.aborted) {
            throw error;
          }
        } finally {
          socket.end();
        }
        return { result: issue("33", params.request.title) };
      }
      if (mode === "credential_account") {
        return knownCredential
          ? { result: issue("33", params.request.title) }
          : problem(
              "forbidden",
              "credential belongs to another account",
              "auth",
            );
      }
      if (mode === "create_then_rate_limit") {
        published.push(
          issue(String(30 + published.length), params.request.title),
        );
        return problem(
          "rate_limited",
          "could not read the receipt",
          "transient",
        );
      }
      if (mode === "refuse") return problem("rejected", "no access", "config");
      if (mode === "not_sent")
        return problem("not_sent", "request was never sent", "transient");
      return problem("unavailable", "response lost", "transient");
    case "locate":
      if (mode === "reconcile") {
        return { result: issue("33", "Recover publication") };
      }
      return problem("unsupported", "method not implemented", "system");
    case "find_published":
      if (mode === "reconcile") {
        return { result: { matches: [], recent: [], complete: true } };
      }
      if (mode === "create_then_rate_limit") {
        return { result: { matches: published, recent: [], complete: false } };
      }
      return {
        result:
          mode === "complete"
            ? {
                matches: [
                  issue("1", "Conformance publication"),
                  issue(
                    "2",
                    "Issue originally sent as Conformance publication",
                  ),
                ],
                recent: [issue("3", "Recent issue with different content")],
                complete: true,
              }
            : { matches: [], recent: [], complete: false },
      };
    default:
      return problem("unsupported", "method not implemented", "system");
  }
}

const pending = new Map();
async function handle(request, signal) {
  let message;
  try {
    message = await dispatch(request, signal);
  } catch (error) {
    if (!signal?.aborted) throw error;
    message = { error: { code: -32800, message: "Request canceled" } };
  }
  if (message) {
    const response =
      JSON.stringify({ jsonrpc: "2.0", id: request.id, ...message }) +
      (request.params.config?.mode === "idle_noise"
        ? "\nfixture idle output\n"
        : "\n");
    await new Promise((resolve) => process.stdout.write(response, resolve));
  }
}

const lines = createInterface({ input: process.stdin, crlfDelay: Infinity });
for await (const line of lines) {
  const request = JSON.parse(line);
  if (request.method === "cancel") {
    const retiring = retirementSockets.get(request.params.id);
    if (retiring) {
      retiring.socket.write(
        retiring.cooperative ? "cancel received\n" : "cancel ignored\n",
      );
    }
    pending.get(request.params.id)?.abort();
    continue;
  }
  const mode = request.params.config?.mode;
  const cooperative =
    (request.method === "describe" &&
      (holdingHandshake() || hangHelloMode() === "cooperative")) ||
    (request.method === "publish" &&
      ["hold-publication", "hold-publication-confirmed"].includes(mode)) ||
    (request.method === "discover" &&
      ["cooperative", "retire_cooperative"].includes(mode));
  const unacked =
    request.method === "discover" &&
    ["ignore_cancel", "retire_ignore"].includes(mode);
  if (cooperative || unacked) {
    const controller = new AbortController();
    if (cooperative) pending.set(request.id, controller);
    void handle(request, controller.signal).finally(() =>
      pending.delete(request.id),
    );
    continue;
  }
  await handle(request);
  if (mode === "stop_reading") {
    lines.close();
    process.stdin.pause();
    await pause(6_000);
  }
}
for (const controller of pending.values()) controller.abort();

for (const socket of lifetimeSockets) socket.end();
for (const { socket, cooperative } of retirementSockets.values()) {
  if (cooperative) socket.end();
}
