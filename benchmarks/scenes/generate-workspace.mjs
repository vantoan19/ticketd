#!/usr/bin/env node
// Deterministic synthetic Workspace generator for ticketd speed scenes (zero real data).
// Produces a realistic benchmark shape (~1,500 tickets, ~900 Documents, ~7,800 files,
// 56 Chats with the largest having ~17,150 steps and >50% from sub-agents) and supports --scale 3 and --scale 7.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { pathToFileURL } from "node:url";
import zlib from "node:zlib";

import { buildIsolatedEnv } from "./app.mjs";

const ADJECTIVES = [
  "amber",
  "brisk",
  "calm",
  "cedar",
  "clear",
  "cobalt",
  "crisp",
  "delta",
  "ember",
  "flint",
  "harbor",
  "ivory",
  "linden",
  "marble",
  "meadow",
  "north",
  "ochre",
  "pebble",
  "quartz",
  "river",
  "saffron",
  "silver",
  "slate",
  "spruce",
  "steady",
  "summit",
  "timber",
  "velvet",
  "willow",
  "zenith",
];

const NOUNS = [
  "adapter",
  "archive",
  "batch",
  "bridge",
  "buffer",
  "cache",
  "channel",
  "checkpoint",
  "cursor",
  "dispatch",
  "engine",
  "filter",
  "gateway",
  "index",
  "journal",
  "ledger",
  "manifest",
  "parser",
  "pipeline",
  "planner",
  "queue",
  "reader",
  "receipt",
  "router",
  "scanner",
  "scheduler",
  "session",
  "snapshot",
  "telemetry",
  "writer",
];

const VERBS = [
  "align",
  "audit",
  "batch",
  "cache",
  "compact",
  "debounce",
  "derive",
  "drain",
  "guard",
  "hydrate",
  "index",
  "isolate",
  "measure",
  "migrate",
  "normalize",
  "partition",
  "prefetch",
  "prune",
  "queue",
  "reconcile",
  "refresh",
  "replay",
  "resolve",
  "resume",
  "sample",
  "schedule",
  "stream",
  "summarize",
  "verify",
  "window",
];

const STATUSES = ["Todo", "In progress", "In review", "Done", "Canceled"];
const TAG_NAMES = [
  "backend",
  "desktop",
  "storage",
  "performance",
  "reliability",
  "search",
  "sync",
  "testing",
  "workflow",
  "docs",
  "telemetry",
  "packaging",
];

const FILE_KINDS = [
  { ext: ".png", weight: 45, minBytes: 1800, maxBytes: 24000 },
  { ext: ".md", weight: 20, minBytes: 600, maxBytes: 8000 },
  { ext: ".json", weight: 15, minBytes: 400, maxBytes: 6000 },
  { ext: ".txt", weight: 10, minBytes: 400, maxBytes: 5000 },
  { ext: ".html", weight: 10, minBytes: 1200, maxBytes: 12000 },
];

function createRng(seed) {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function randInt(rng, min, max) {
  return min + Math.floor(rng() * (max - min + 1));
}

function pick(rng, list) {
  return list[Math.floor(rng() * list.length)];
}

function genUuid(rng) {
  const bytes = new Uint8Array(16);
  for (let i = 0; i < 16; i += 1) {
    bytes[i] = Math.floor(rng() * 256);
  }
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

function isoTimestamp(baseMs, offsetSeconds) {
  return new Date(baseMs + offsetSeconds * 1000).toISOString();
}

function syntheticTitle(rng, index) {
  const verb = pick(rng, VERBS);
  const adj = pick(rng, ADJECTIVES);
  const noun = pick(rng, NOUNS);
  const noun2 = pick(rng, NOUNS);
  return `${verb[0].toUpperCase()}${verb.slice(1)} ${adj} ${noun} ${noun2} #${index + 1}`;
}

function syntheticParagraph(rng, sentences = 3) {
  const out = [];
  for (let i = 0; i < sentences; i += 1) {
    out.push(
      `The ${pick(rng, ADJECTIVES)} ${pick(rng, NOUNS)} should ${pick(rng, VERBS)} each ${pick(rng, NOUNS)} without blocking the ${pick(rng, ADJECTIVES)} ${pick(rng, NOUNS)}.`,
    );
  }
  return out.join(" ");
}

function makePng(width, height) {
  const crc = (buf) => zlib.crc32(buf) >>> 0;
  const chunk = (type, data) => {
    const out = Buffer.alloc(12 + data.length);
    out.writeUInt32BE(data.length, 0);
    out.write(type, 4, "latin1");
    data.copy(out, 8);
    out.writeUInt32BE(crc(out.subarray(4, 8 + data.length)), 8 + data.length);
    return out;
  };
  const raw = Buffer.alloc((width * 3 + 1) * height, 245);
  for (let y = 0; y < height; y += 1) {
    raw[y * (width * 3 + 1)] = 0;
    const band = y % 20;
    if (band > 4 && band < 14) {
      const start = y * (width * 3 + 1) + 1 + 12 * 3;
      const end = Math.min(
        (y + 1) * (width * 3 + 1),
        start + Math.floor(width * 0.6) * 3,
      );
      raw.fill(72, start, end);
    }
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr.set([8, 2, 0, 0, 0], 8);
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk("IHDR", ihdr),
    chunk("IDAT", zlib.deflateSync(raw, { level: 6 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

function deriveHeading(text) {
  if (!text) return null;
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line) continue;
    const heading = line.replace(/^#{1,6}\s+/, "").trim();
    if (heading) return heading.slice(0, 120);
  }
  return null;
}

function registerTicketdFunctions(db) {
  db.function("ticketd_heading", { deterministic: true }, (text) =>
    deriveHeading(text),
  );
  db.function("ticketd_brief_heading", { deterministic: true }, (text) =>
    deriveHeading(text),
  );
  db.function("attachment_browse_type", { deterministic: true }, (filename) => {
    const ext = path
      .extname(String(filename ?? ""))
      .toLowerCase()
      .slice(1);
    if (ext === "html" || ext === "htm") return "reports";
    if (["png", "jpg", "jpeg", "gif", "webp", "svg"].includes(ext)) {
      return "pictures";
    }
    if (ext === "pdf") return "pdfs";
    if (["md", "txt", "json", "rs", "ts", "js", "csv"].includes(ext)) {
      return "text";
    }
    if (["zip", "tar", "gz"].includes(ext)) return "archives";
    return null;
  });
  db.function("ticketd_receipt_timestamp", { deterministic: true }, (ts) =>
    ts ? String(ts) : null,
  );
}

function initializeEmptySchema(workspacePath, cliPath, outDir) {
  const home = path.join(outDir, "init-home");
  const webview = path.join(outDir, "init-webview");
  fs.mkdirSync(home, { recursive: true });
  const env = buildIsolatedEnv({
    root: outDir,
    workspace: workspacePath,
    home,
    webview,
  });
  execFileSync(cliPath, ["list"], {
    env,
    stdio: ["ignore", "pipe", "pipe"],
  });
  fs.rmSync(home, { recursive: true, force: true });
}

function ensureScratchRepo(repoDir) {
  fs.mkdirSync(repoDir, { recursive: true });
  if (!fs.existsSync(path.join(repoDir, ".git"))) {
    execFileSync("git", ["init", "-q", repoDir], {
      stdio: ["ignore", "pipe", "pipe"],
    });
  }
  return repoDir;
}

function seedBoardWorkflows(db, rng) {
  const workflow = db.prepare(
    "INSERT INTO workflows (id, name, position) VALUES (?, ?, ?)",
  );
  const step = db.prepare(
    "INSERT INTO project_statuses (id, project_id, name, kind, color, position, is_default) VALUES (?, ?, ?, ?, ?, ?, ?)",
  );
  const start = db.prepare(
    "INSERT INTO workflow_steps (status_id, start) VALUES (?, ?)",
  );
  const type = db.prepare(
    "INSERT INTO ticket_types (id, key, name, workflow_id, position) VALUES (?, ?, ?, ?, ?)",
  );
  const kinds = [
    "Todo",
    "Todo",
    "In progress",
    "In progress",
    "In progress",
    "In review",
    "In review",
    "Done",
    "Canceled",
  ];
  const labels = [
    "Triage",
    "Queued",
    "Reproduce",
    "Fixing",
    "Verify the reproduction in the previous release",
    "Check",
    "Review",
    "Fixed",
    "Canceled",
  ];
  const workflows = Array.from({ length: 10 }, (_, index) => {
    const id = genUuid(rng);
    workflow.run(
      id,
      index === 0 ? "Bug Fixing" : `Workflow ${index + 1}`,
      index,
    );
    const steps = kinds.map((kind, position) => {
      const stepId = genUuid(rng);
      step.run(
        stepId,
        id,
        index === 0 ? labels[position] : `${labels[position]} ${index + 1}`,
        kind,
        position % 2 === 0 ? "teal" : "orange",
        position,
        Number(kinds.indexOf(kind) === position),
      );
      start.run(stepId, Number(position === 0));
      return { id: stepId, kind };
    });
    return { id, steps };
  });
  const names = [
    "Bug",
    "Feature",
    "Maintenance",
    "Research",
    "Design",
    "Documentation",
    "Support",
    "Release",
  ];
  const types = names.map((name, index) => {
    const id = genUuid(rng);
    const followed = workflows[index];
    type.run(id, name.toLowerCase(), name, followed.id, index);
    return { id, name, steps: followed.steps };
  });
  return { types, workflow: workflows[0], firstStep: labels[0] };
}

/**
 * Generates a complete, deterministic, zero-real-data ticketd Workspace.
 */
export async function generateWorkspace({
  outDir,
  cliPath,
  scale = 1,
  seed = 20261225,
  writeFiles = true,
}) {
  const resolvedOut = path.resolve(outDir);
  fs.mkdirSync(resolvedOut, { recursive: true });
  const workspacePath = path.join(resolvedOut, "workspace.sqlite3");
  for (const suffix of ["", "-wal", "-shm", "-journal"]) {
    fs.rmSync(workspacePath + suffix, { force: true });
  }
  fs.rmSync(`${workspacePath}.attachments`, { recursive: true, force: true });
  fs.rmSync(`${workspacePath}.restore-points`, {
    recursive: true,
    force: true,
  });

  const repoDir = ensureScratchRepo(path.join(resolvedOut, "repo"));
  initializeEmptySchema(workspacePath, cliPath, resolvedOut);

  const rng = createRng(seed);
  const baseMs = Date.parse("2026-10-01T08:00:00.000Z");

  const counts = {
    projects: scale >= 7 ? 20 : 4,
    plans: Math.max(2, Math.round(25 * scale)),
    tickets: Math.max(20, Math.round(1500 * scale)),
    documents: Math.max(15, Math.round(900 * scale)),
    attachments: Math.max(40, Math.round(7800 * scale)),
    quarantinedAttachments: Math.max(2, Math.round(120 * scale)),
    activities: Math.max(40, Math.round(4500 * scale)),
    evidence: Math.max(15, Math.round(1200 * scale)),
    chats: Math.max(4, Math.round(56 * scale)),
    busiestChatSteps: Math.max(40, Math.round(17150 * scale)),
    busiestChatSubAgentSteps: 0,
    busiestChatLinks: 0,
  };
  counts.busiestChatSubAgentSteps = Math.round(counts.busiestChatSteps * 0.561);

  const db = new DatabaseSync(workspacePath);
  registerTicketdFunctions(db);
  db.exec(
    "PRAGMA journal_mode = MEMORY; PRAGMA synchronous = OFF; PRAGMA foreign_keys = OFF; PRAGMA cache_size = -400000; PRAGMA temp_store = MEMORY;",
  );

  // Set aside non-FTS/entity/heading triggers while bulk loading, then restore word for word.
  const keepTrigger =
    /_fts_insert$|^ticket_entity_insert$|^plan_entity_insert$|^activity_graph_(targets|numbers)_insert$|^document_heading_insert$/;
  const pausedTriggers = db
    .prepare(
      "SELECT name, sql FROM sqlite_master WHERE type = 'trigger' ORDER BY rowid",
    )
    .all()
    .filter((t) => !keepTrigger.test(t.name));
  for (const trigger of pausedTriggers) {
    db.exec(`DROP TRIGGER "${trigger.name}"`);
  }

  const deviceCode = "SY";
  const attachmentsToWrite = [];
  let featuredPlanName = "Alpha Launch Plan";
  let featuredTicketRef = `T-${deviceCode}1`;
  let featuredDocId = "";
  let busiestChatId = "";
  let busiestChatTitle = "Alpha Launch Implementation Stream";
  let historyNumber = 0;

  let boardFixture;
  db.exec("BEGIN");
  try {
    // Fix workspace device code and counter so references match T-SY1..T-SYN cleanly.
    db.prepare("UPDATE device SET code = ?, issued = ? WHERE id = 1").run(
      deviceCode,
      counts.tickets,
    );
    const workspaceAttachmentId = db
      .prepare("SELECT id FROM attachment_workspace WHERE singleton = 1")
      .get().id;

    // 1. Tags
    const insertTag = db.prepare(
      "INSERT OR IGNORE INTO tags (name) VALUES (?)",
    );
    for (const tag of TAG_NAMES) insertTag.run(tag);

    // 2. Projects
    const projectIds = [];
    const projectNames = [
      "Atlas Core",
      "Beacon Sync",
      "Cobalt Web",
      "Delta Tools",
    ];
    const insertProject = db.prepare(
      "INSERT INTO projects (id, name, path, remote, archived, workflow_guide_mode) VALUES (?, ?, ?, NULL, 0, 'inherit')",
    );
    const insertCheckout = db.prepare(
      "INSERT INTO project_checkouts (project_id, path) VALUES (?, ?)",
    );
    for (let i = 0; i < counts.projects; i += 1) {
      const id = genUuid(rng);
      const projPath =
        i === 0 ? repoDir : path.join(resolvedOut, `project-${i + 1}`);
      if (i > 0) fs.mkdirSync(projPath, { recursive: true });
      insertProject.run(id, projectNames[i] ?? `Project ${i + 1}`, projPath);
      insertCheckout.run(id, projPath);
      projectIds.push(id);
    }

    // 3. Documents (including Plan spec documents)
    const docIds = [];
    const insertEntity = db.prepare(
      "INSERT OR IGNORE INTO entities (id, kind) VALUES (?, ?)",
    );
    const insertDoc = db.prepare(
      "INSERT INTO documents (id, title, body, created_at, updated_at, trashed, originating_activity_id, originating_plan_update_id, kept, summary, role, project_id, instruction_mode) VALUES (?, ?, ?, ?, ?, ?, NULL, NULL, 1, ?, NULL, ?, NULL)",
    );
    const insertDocTag = db.prepare(
      "INSERT OR IGNORE INTO document_tags (document_id, tag_name) VALUES (?, ?)",
    );
    const insertDocOpen = db.prepare(
      "INSERT INTO document_opens (sequence, document_id) VALUES (?, ?)",
    );

    for (let i = 0; i < counts.documents; i += 1) {
      const id = genUuid(rng);
      const title =
        i === 0
          ? "Alpha Launch Specification"
          : `Design Note ${i + 1}: ${syntheticTitle(rng, i)}`;
      const createdAt = isoTimestamp(baseMs, i * 3600);
      const updatedAt = isoTimestamp(baseMs, i * 3600 + 1800);
      const trashed = i > 10 && i % 40 === 0 ? 1 : 0;
      const body = [
        `# ${title}`,
        "",
        syntheticParagraph(rng, 4),
        "",
        "## Acceptance notes",
        "",
        syntheticParagraph(rng, 3),
        "",
        `Synthetic telemetry benchmark reference note ${i + 1}.`,
      ].join("\n");
      const summary = `${title} — synthetic reference document.`;
      insertEntity.run(id, "document");
      insertDoc.run(
        id,
        title,
        body,
        createdAt,
        updatedAt,
        trashed,
        summary,
        projectIds[i % projectIds.length],
      );
      insertDocTag.run(id, TAG_NAMES[i % TAG_NAMES.length]);
      if (i < 40) insertDocOpen.run(i + 1, id);
      docIds.push(id);
    }
    featuredDocId = docIds[0];

    // 4. Plans
    const planIds = [];
    const insertPlan = db.prepare(
      "INSERT INTO plans (id, name, archived, purpose, spec_document_id) VALUES (?, ?, ?, ?, ?)",
    );
    const insertPlanDoc = db.prepare(
      "INSERT OR IGNORE INTO plan_documents (plan_id, document_id) VALUES (?, ?)",
    );
    for (let i = 0; i < counts.plans; i += 1) {
      const id = genUuid(rng);
      const name =
        i === 0
          ? featuredPlanName
          : `${pick(rng, ADJECTIVES)[0].toUpperCase()}${pick(rng, ADJECTIVES).slice(1)} ${pick(rng, NOUNS)} Plan ${i + 1}`;
      const archived =
        i >= Math.max(2, Math.floor(counts.plans * 0.72)) ? 1 : 0;
      const specDocId = docIds[i % docIds.length];
      insertPlan.run(
        id,
        name,
        archived,
        `Synthetic plan objective ${i + 1}: ${syntheticParagraph(rng, 2)}`,
        specDocId,
      );
      insertPlanDoc.run(id, specDocId);
      if (i + counts.plans < docIds.length) {
        insertPlanDoc.run(id, docIds[i + counts.plans]);
      }
      planIds.push(id);
    }

    // Scale 7 exercises title/step rendering and owner pairs across 10,500 tickets.
    const hasWorkflowStorage = db
      .prepare(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'workflow_steps') AS found",
      )
      .get().found;
    if (scale >= 7 && hasWorkflowStorage)
      boardFixture = seedBoardWorkflows(db, rng);

    // 5. Tickets
    const tickets = [];
    const insertTicket = db.prepare(
      "INSERT INTO tickets (number, id, reference, title, status, body, project_id, plan_id, trashed, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    );
    const insertTypedTicket =
      boardFixture &&
      db.prepare(
        "INSERT INTO tickets (number, id, reference, title, status, body, project_id, plan_id, trashed, updated_at, chosen_type, type_id, project_status_id) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
      );
    const insertTicketTag = db.prepare(
      "INSERT OR IGNORE INTO ticket_tags (ticket_id, tag_name) VALUES (?, ?)",
    );
    const insertTicketDoc = db.prepare(
      "INSERT OR IGNORE INTO ticket_documents (ticket_id, document_id) VALUES (?, ?)",
    );
    const insertDep = db.prepare(
      "INSERT OR IGNORE INTO dependencies (blocker_id, dependent_id, created_at) VALUES (?, ?, ?)",
    );
    const insertHistory = db.prepare(
      "INSERT INTO ticket_history (number, ticket_id, kind, from_value, to_value, timestamp, editing_agent, origin_id, sync_snapshot) VALUES (?, ?, ?, ?, ?, ?, ?, NULL, 0)",
    );
    const insertVersion = db.prepare(
      "INSERT INTO record_versions (kind, record_id, replaced_at, changed, title, body, status, trashed) VALUES ('ticket', ?, ?, 'status', ?, ?, ?, 0)",
    );

    for (let i = 0; i < counts.tickets; i += 1) {
      const number = i + 1;
      const id = genUuid(rng);
      const reference = `T-${deviceCode}${number}`;
      const title = syntheticTitle(rng, i);
      // Put a realistic mix of statuses, with active Plan 0 having members across all statuses.
      const status =
        i < 60
          ? STATUSES[i % 4]
          : STATUSES[Math.floor(rng() * STATUSES.length)];
      const planId =
        i < Math.min(counts.tickets, Math.round(60 * scale))
          ? planIds[0]
          : i % 3 === 0
            ? planIds[1 + (i % Math.max(1, planIds.length - 1))]
            : null;
      const projectId = projectIds[i % projectIds.length];
      const trashed = i > 50 && i % 55 === 0 ? 1 : 0;
      const updatedAt = isoTimestamp(baseMs, 10000 + i * 900);
      const body = [
        `## Context (${reference})`,
        "",
        syntheticParagraph(rng, 3),
        "",
        "## Acceptance criteria",
        `- Verify ${pick(rng, NOUNS)} throughput under synthetic load.`,
        `- Confirm ${pick(rng, ADJECTIVES)} ${pick(rng, NOUNS)} stays isolated.`,
      ].join("\n");

      const fields = [
        number,
        id,
        reference,
        title,
        status,
        body,
        projectId,
        planId,
        trashed,
        updatedAt,
      ];
      if (boardFixture && insertTypedTicket) {
        const slot =
          ((i % projectIds.length) + Math.floor(i / projectIds.length)) %
          (boardFixture.types.length + 1);
        const chosen = boardFixture.types[slot];
        const destinations =
          chosen?.steps.filter((step) => step.kind === status) ?? [];
        const exact =
          i % 4 !== 0 ? destinations[i % destinations.length] : null;
        insertTypedTicket.run(
          ...fields,
          chosen?.id ?? null,
          chosen?.id ?? null,
          exact?.id ?? null,
        );
      } else {
        insertTicket.run(...fields);
      }
      insertTicketTag.run(id, TAG_NAMES[i % TAG_NAMES.length]);
      if (i % 2 === 0) {
        insertTicketTag.run(id, TAG_NAMES[(i + 3) % TAG_NAMES.length]);
      }
      if (i < docIds.length) {
        insertTicketDoc.run(id, docIds[i]);
      }
      if (i > 0 && i % 7 === 0) {
        insertDep.run(tickets[i - 1].id, id, updatedAt);
      }

      // Create history entries (status transitions) so history & chat_record_writes are realistic.
      const transitions = i < 100 ? 6 : 4;
      let prev = "Todo";
      for (let h = 0; h < transitions; h += 1) {
        const nextStatus =
          h === transitions - 1 ? status : STATUSES[(h + 1) % 4];
        const ts = isoTimestamp(baseMs, 10000 + i * 900 + h * 120);
        historyNumber += 1;
        insertHistory.run(
          historyNumber,
          id,
          "status",
          prev,
          nextStatus,
          ts,
          h % 2 === 0 ? "codex" : "claude-code",
        );
        if (h === transitions - 1) {
          insertVersion.run(id, ts, title, body, prev);
        }
        prev = nextStatus;
      }

      tickets.push({
        number,
        id,
        reference,
        title,
        status,
        planId,
        updatedAt,
        lastHistoryNumber: historyNumber,
      });
    }
    featuredTicketRef = tickets[0].reference;

    // 6. Activities
    const activities = [];
    const insertActivity = db.prepare(
      "INSERT INTO activities (number, id, ticket_id, brief, reported_at, updated_at, editing_agent, supporting_document_id) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    );
    for (let i = 0; i < counts.activities; i += 1) {
      const number = i + 1;
      const id = genUuid(rng);
      const ticket = tickets[i % tickets.length];
      const reportedAt = isoTimestamp(baseMs, 50000 + i * 300);
      const brief = `Checkpoint ${number} on ${ticket.reference}: ${syntheticParagraph(rng, 2)}`;
      const supportingDocId = i % 9 === 0 ? docIds[i % docIds.length] : null;
      insertActivity.run(
        number,
        id,
        ticket.id,
        brief,
        reportedAt,
        reportedAt,
        i % 2 === 0 ? "codex" : "claude-code",
        supportingDocId,
      );
      activities.push({ number, id, ticketId: ticket.id, reportedAt });
    }

    // 7. Evidence (ticket evidence + plan updates/events/evidence with PR links)
    const insertEvidence = db.prepare(
      "INSERT INTO evidence (number, id, ticket_id, kind, name, value, created_at, updated_at, editing_agent, versions) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, '[]')",
    );
    for (let i = 0; i < counts.evidence; i += 1) {
      const number = i + 1;
      const ticket = tickets[i % tickets.length];
      const ts = isoTimestamp(baseMs, 80000 + i * 240);
      const isPr = i % 4 === 0;
      insertEvidence.run(
        number,
        genUuid(rng),
        ticket.id,
        isPr ? "pull_request" : i % 2 === 0 ? "commit" : "verification",
        isPr ? `Synthetic PR #${100 + i}` : `Check run ${i + 1}`,
        isPr
          ? `https://example.invalid/synthetic/ticketd/pull/${100 + i}`
          : `synthetic-sha-${String(i + 1).padStart(8, "0")}`,
        ts,
        ts,
        "codex",
      );
    }

    const insertPlanUpdate = db.prepare(
      "INSERT INTO plan_updates (number, id, plan_id, brief, reported_at, updated_at, editing_agent, supporting_document_id) VALUES (?, ?, ?, ?, ?, ?, ?, NULL)",
    );
    const insertPlanEvent = db.prepare(
      "INSERT INTO plan_events (number, id, plan_id, kind, from_value, to_value, evidence_kind, occurred_at, editing_agent) VALUES (?, ?, ?, 'plan_purpose_changed', NULL, ?, NULL, ?, 'codex')",
    );
    const insertPlanEvidence = db.prepare(
      "INSERT INTO plan_evidence (number, id, plan_id, kind, name, value, created_at, updated_at, editing_agent, versions) VALUES (?, ?, ?, 'pull_request', ?, ?, ?, ?, 'codex', '[]')",
    );
    let planUpdateNum = 0;
    let planEventNum = 0;
    let planEvNum = 0;
    for (let i = 0; i < planIds.length; i += 1) {
      const pid = planIds[i];
      for (let u = 0; u < 3; u += 1) {
        planUpdateNum += 1;
        const ts = isoTimestamp(baseMs, 120000 + planUpdateNum * 600);
        insertPlanUpdate.run(
          planUpdateNum,
          genUuid(rng),
          pid,
          `Plan update ${u + 1}: ${syntheticParagraph(rng, 2)}`,
          ts,
          ts,
          "codex",
        );
      }
      planEventNum += 1;
      insertPlanEvent.run(
        planEventNum,
        genUuid(rng),
        pid,
        tickets[i % tickets.length].id,
        isoTimestamp(baseMs, 130000 + planEventNum * 600),
      );
      planEvNum += 1;
      const evTs = isoTimestamp(baseMs, 140000 + planEvNum * 600);
      insertPlanEvidence.run(
        planEvNum,
        genUuid(rng),
        pid,
        `Plan PR #${500 + i}`,
        `https://example.invalid/synthetic/ticketd/pull/${500 + i}`,
        evTs,
        evTs,
      );
    }

    // 8. Attachments (7,800 at 1x, 23,400 at 3x) with quarantined files and real homes
    const insertAttachment = db.prepare(
      "INSERT INTO attachments (id, display_name, original_filename, size_bytes, kind, locator, quarantined, added_at, purge_state) VALUES (?, ?, ?, ?, 'local_snapshot', ?, ?, ?, 'retained')",
    );
    const insertTicketAttachment = db.prepare(
      "INSERT OR IGNORE INTO ticket_attachments (ticket_id, attachment_id) VALUES (?, ?)",
    );
    const insertPlanAttachment = db.prepare(
      "INSERT OR IGNORE INTO plan_attachments (plan_id, attachment_id) VALUES (?, ?)",
    );
    const insertEmbeddedAttachment = db.prepare(
      "INSERT OR IGNORE INTO embedded_attachments (source_id, uri, attachment_id) VALUES (?, ?, ?)",
    );
    const insertAttachmentTag = db.prepare(
      "INSERT OR IGNORE INTO attachment_tags (attachment_id, tag_name) VALUES (?, ?)",
    );

    const pickFileKind = () => {
      let roll = rng() * 100;
      for (const kind of FILE_KINDS) {
        roll -= kind.weight;
        if (roll <= 0) return kind;
      }
      return FILE_KINDS[0];
    };

    for (let i = 0; i < counts.attachments; i += 1) {
      const id = genUuid(rng);
      const fk = pickFileKind();
      const baseName = `${pick(rng, ADJECTIVES)}-${pick(rng, NOUNS)}-${i + 1}`;
      const originalFilename = `${baseName}${fk.ext}`;
      const sizeBytes = randInt(rng, fk.minBytes, fk.maxBytes);
      const locator = `${id}/bytes/${originalFilename}`;
      const quarantined = i < counts.quarantinedAttachments ? 1 : 0;
      const addedAt = isoTimestamp(baseMs, 200000 + i * 60);

      insertAttachment.run(
        id,
        `Synthetic ${baseName}`,
        originalFilename,
        sizeBytes,
        locator,
        quarantined,
        addedAt,
      );

      if (!quarantined) {
        const uri = `ticketd://attachment/${workspaceAttachmentId}/${id}`;
        const bucket = i % 10;
        if (bucket < 4) {
          insertTicketAttachment.run(tickets[i % tickets.length].id, id);
        } else if (bucket < 6) {
          insertEmbeddedAttachment.run(tickets[i % tickets.length].id, uri, id);
        } else if (bucket < 8) {
          insertEmbeddedAttachment.run(
            activities[i % activities.length].id,
            uri,
            id,
          );
        } else if (bucket === 8) {
          insertEmbeddedAttachment.run(docIds[i % docIds.length], uri, id);
        } else {
          insertPlanAttachment.run(planIds[i % planIds.length], id);
        }
      }
      if (i % 5 === 0) {
        insertAttachmentTag.run(id, TAG_NAMES[i % TAG_NAMES.length]);
      }

      attachmentsToWrite.push({ locator, originalFilename, sizeBytes });
    }

    // 9. Chats (56 at 1x, 168 at 3x; busiest Chat has ~17,150 steps at 1x and >50% sub-agents)
    const insertChat = db.prepare(
      "INSERT INTO chats (id, title, harness, execution_folder, folder_managed, archived, trashed, queue_paused, muted, effective_settings, changes_trimmed_through, seen_through, read_through_position, silent_link_change_seq, created_at, workflow_guide, title_is_custom) VALUES (?, ?, ?, ?, 0, ?, 0, 0, 0, NULL, ?, ?, ?, 0, ?, NULL, 1)",
    );
    const insertSession = db.prepare(
      "INSERT INTO chat_sessions (id, chat_id, position, native_session_id, origin, started_at) VALUES (?, ?, ?, ?, 'new', ?)",
    );
    const insertTurn = db.prepare(
      "INSERT INTO chat_turns (id, chat_id, position, native_turn_id, state, detail, problem, problem_resets_at, ending, started_at, ended_at, origin_by, origin_sub_agent) VALUES (?, ?, ?, ?, 'completed', NULL, NULL, NULL, 'completed', ?, ?, NULL, NULL)",
    );
    const insertMessage = db.prepare(
      "INSERT INTO chat_messages (id, chat_id, position, role, text, complete, turn_id, sub_agent_id, created_at, editing, requires_link_context, note, queue_position, native_sub_agent_run_id) VALUES (?, ?, ?, ?, ?, 1, ?, NULL, ?, 0, 0, NULL, NULL, NULL)",
    );
    const insertSubmissionAttempt = db.prepare(
      "INSERT INTO chat_submission_attempts (id, chat_id, message_id, intent, delivery, turn_id, detail, decision, recorded_at) VALUES (?, ?, ?, 'new_turn', 'acknowledged', ?, NULL, NULL, ?)",
    );
    const insertSubAgent = db.prepare(
      "INSERT INTO chat_sub_agents (id, chat_id, native_id, parent_native_id, tool_id, background, payload, created_at) VALUES (?, ?, ?, NULL, ?, 0, ?, ?)",
    );
    const insertSubAgentRun = db.prepare(
      "INSERT INTO chat_sub_agent_runs (id, chat_id, sub_agent_id, position, run, native_run_id, turn_id, state, stopped_by, stop_reason, detail, started_at, ended_at, tool_id, terminal_only) VALUES (?, ?, ?, ?, ?, ?, ?, 'completed', NULL, NULL, NULL, ?, ?, ?, 0)",
    );
    const insertTool = db.prepare(
      "INSERT INTO chat_tools (id, chat_id, position, turn_id, sub_agent_id, name, input, state, output, output_truncated, started_at) VALUES (?, ?, ?, ?, ?, ?, ?, 'completed', ?, 0, ?)",
    );
    const insertStepWindow = db.prepare(
      "INSERT INTO chat_step_windows (tool_id, chat_id, history_start, activities_start, history_end, activities_end, link_obs_start, link_obs_end, writes) VALUES (?, ?, ?, ?, ?, ?, 0, 0, ?)",
    );
    const insertChatLink = db.prepare(
      "INSERT OR IGNORE INTO chat_links (chat_id, kind, target_id) VALUES (?, ?, ?)",
    );
    const insertSubAgentLink = db.prepare(
      "INSERT OR IGNORE INTO chat_sub_agent_links (chat_id, sub_agent_id, ticket_id) VALUES (?, ?, ?)",
    );
    const insertRecordWrite = db.prepare(
      "INSERT INTO chat_record_writes (chat_id, activity_id, history_number, call_id) VALUES (?, ?, ?, ?)",
    );
    const insertLinkObs = db.prepare(
      "INSERT INTO chat_link_observations (chat_id, call_id, action, kind, target_id, target_reference, in_plan_batch, plan_id, source, resolved) VALUES (?, ?, ?, 'ticket', ?, ?, 0, NULL, 'cli', 1)",
    );
    const insertChange = db.prepare(
      "INSERT INTO chat_changes (sequence, chat_id, kind, subject_id) VALUES (?, ?, 'tool', ?)",
    );

    let globalPos = 1;
    const nextPos = () => globalPos++;

    for (let c = 0; c < counts.chats; c += 1) {
      const isBusiest = c === 0;
      const chatId = genUuid(rng);
      const title = isBusiest
        ? busiestChatTitle
        : `Stream ${c + 1}: ${syntheticTitle(rng, c)}`;
      const harness = isBusiest || c % 2 === 0 ? "codex" : "claude-code";
      const archived =
        !isBusiest && c >= Math.floor(counts.chats * 0.72) ? 1 : 0;
      const chatCreatedAt = isoTimestamp(baseMs, 300000 + c * 7200);

      const totalSteps = isBusiest
        ? counts.busiestChatSteps
        : randInt(rng, 70, 260);
      const subAgentStepCount = isBusiest
        ? counts.busiestChatSubAgentSteps
        : Math.floor(totalSteps * 0.35);
      const subAgentCount = isBusiest ? Math.max(4, Math.round(28 * scale)) : 3;
      const turnCount = isBusiest
        ? Math.max(8, Math.round(60 * scale))
        : randInt(rng, 3, 8);
      const linkedTicketCount = isBusiest
        ? Math.min(tickets.length, Math.max(10, Math.round(35 * scale)))
        : Math.min(tickets.length, randInt(rng, 2, 5));

      if (isBusiest) {
        busiestChatId = chatId;
        counts.busiestChatLinks = linkedTicketCount;
      }

      // Insert chat first with placeholder positions, update after populating children.
      insertChat.run(
        chatId,
        title,
        harness,
        repoDir,
        archived,
        0,
        0,
        0,
        chatCreatedAt,
      );

      insertSession.run(
        genUuid(rng),
        chatId,
        nextPos(),
        `session-${c + 1}`,
        chatCreatedAt,
      );

      const turnIds = [];
      let lastMessagePos = 0;
      for (let t = 0; t < turnCount; t += 1) {
        const turnId = genUuid(rng);
        const turnPos = nextPos();
        const startedAt = isoTimestamp(baseMs, 300000 + c * 7200 + t * 180);
        const endedAt = isoTimestamp(baseMs, 300000 + c * 7200 + t * 180 + 150);
        insertTurn.run(
          turnId,
          chatId,
          turnPos,
          `turn-${c + 1}-${t + 1}`,
          startedAt,
          endedAt,
        );
        turnIds.push(turnId);

        const userPos = nextPos();
        const userMessageId = genUuid(rng);
        insertMessage.run(
          userMessageId,
          chatId,
          userPos,
          "user",
          `Run synthetic ticket batch ${t + 1} for ${title}.`,
          turnId,
          startedAt,
        );
        insertSubmissionAttempt.run(
          genUuid(rng),
          chatId,
          userMessageId,
          turnId,
          startedAt,
        );
        const assistantPos = nextPos();
        insertMessage.run(
          genUuid(rng),
          chatId,
          assistantPos,
          "assistant",
          `Completed synthetic batch ${t + 1}. ${syntheticParagraph(rng, 2)}`,
          turnId,
          endedAt,
        );
        lastMessagePos = assistantPos;
      }

      // Sub-agents for this Chat
      const subAgents = [];
      for (let sa = 0; sa < subAgentCount; sa += 1) {
        const subId = genUuid(rng);
        const nativeId = `sub-${c + 1}-${sa + 1}`;
        const createdAt = isoTimestamp(baseMs, 300100 + c * 7200 + sa * 60);
        const payload = JSON.stringify({
          description: `Synthetic sub-agent ${sa + 1}`,
          subagent_type: sa % 2 === 0 ? "implement" : "research",
          model: "synthetic-model",
        });
        insertSubAgent.run(subId, chatId, nativeId, null, payload, createdAt);
        const runPos = nextPos();
        insertSubAgentRun.run(
          genUuid(rng),
          chatId,
          subId,
          runPos,
          1,
          `run-${c + 1}-${sa + 1}-1`,
          turnIds[sa % turnIds.length],
          createdAt,
          isoTimestamp(baseMs, 300160 + c * 7200 + sa * 60),
          null,
        );
        subAgents.push({ id: subId, nativeId });
      }

      // Link tickets and plans
      const linkedTickets = [];
      for (let l = 0; l < linkedTicketCount; l += 1) {
        const ticket = tickets[(c * 13 + l) % tickets.length];
        insertChatLink.run(chatId, "ticket", ticket.id);
        linkedTickets.push(ticket);
        const sa = subAgents[l % subAgents.length];
        insertSubAgentLink.run(chatId, sa.nativeId, ticket.id);
      }
      insertChatLink.run(chatId, "plan", planIds[c % planIds.length]);

      // Populate chat_tools steps (main agent + >50% sub-agents on busiest Chat)
      const recentTools = [];
      for (let s = 0; s < totalSteps; s += 1) {
        const toolPos = nextPos();
        const isSub = s < subAgentStepCount;
        const subNative = isSub
          ? subAgents[s % subAgents.length].nativeId
          : null;
        const callId = `call-${c + 1}-${s + 1}`;
        const toolId = `${chatId}:${callId}`;
        const turnId = turnIds[s % turnIds.length];
        const startedAt = isoTimestamp(baseMs, 300200 + c * 7200 + s * 2);
        const isShell = s % 3 === 0;
        const toolName = isShell
          ? "commandExecution"
          : s % 3 === 1
            ? "read_file"
            : "edit_file";
        const input = isShell
          ? JSON.stringify({
              type: "commandExecution",
              id: callId,
              command: `ticketd list --limit 20 && echo step-${s + 1}`,
              cwd: ".",
            })
          : JSON.stringify({
              type: toolName,
              path: `src/module_${s % 40}.rs`,
              summary: `Synthetic step ${s + 1}`,
            });
        const output =
          s % 10 === 0
            ? `Synthetic output for step ${s + 1}: verified ${pick(rng, NOUNS)} state.\n`.repeat(
                4,
              )
            : `ok step ${s + 1}`;

        insertTool.run(
          toolId,
          chatId,
          toolPos,
          turnId,
          subNative,
          toolName,
          input,
          output,
          startedAt,
        );

        if (isShell) {
          const histBase = Math.min(
            historyNumber,
            Math.max(1, (s % historyNumber) + 1),
          );
          const actBase = Math.min(
            activities.length,
            Math.max(1, (s % activities.length) + 1),
          );
          const hasWrite = s < linkedTickets.length * 3;
          const targetTicket = linkedTickets[s % linkedTickets.length];
          const planned = hasWrite
            ? JSON.stringify([
                { kind: "activity", references: [targetTicket.reference] },
              ])
            : "[]";
          insertStepWindow.run(
            toolId,
            chatId,
            histBase,
            actBase,
            Math.min(historyNumber, histBase + 2),
            Math.min(activities.length, actBase + 2),
            planned,
          );
          if (hasWrite) {
            const act = activities[(c * 17 + s) % activities.length];
            const writeCall = harness === "codex" ? callId : null;
            insertRecordWrite.run(chatId, act.id, null, writeCall);
            insertRecordWrite.run(
              chatId,
              null,
              targetTicket.lastHistoryNumber,
              writeCall,
            );
            insertLinkObs.run(
              chatId,
              writeCall,
              "activity",
              targetTicket.id,
              targetTicket.reference,
            );
          }
        }

        if (s >= totalSteps - 2000) {
          recentTools.push({ pos: toolPos, id: toolId });
        }
      }

      for (const item of recentTools) {
        insertChange.run(item.pos, chatId, item.id);
      }
      const trimmedThrough =
        recentTools.length > 0 ? Math.max(0, recentTools[0].pos - 1) : 0;
      db.prepare(
        "UPDATE chats SET changes_trimmed_through = ?, seen_through = ?, read_through_position = ? WHERE id = ?",
      ).run(trimmedThrough, lastMessagePos, lastMessagePos, chatId);
    }

    // Keep sqlite_sequence aligned with the highest inserted positions/numbers.
    db.prepare(
      "INSERT OR REPLACE INTO sqlite_sequence (name, seq) VALUES ('chat_changes', ?)",
    ).run(globalPos);
    db.prepare(
      "INSERT OR REPLACE INTO sqlite_sequence (name, seq) VALUES ('tickets', ?)",
    ).run(counts.tickets);
    db.prepare(
      "INSERT OR REPLACE INTO sqlite_sequence (name, seq) VALUES ('activities', ?)",
    ).run(counts.activities);
    db.prepare(
      "INSERT OR REPLACE INTO sqlite_sequence (name, seq) VALUES ('ticket_history', ?)",
    ).run(historyNumber);
    db.prepare(
      "INSERT OR REPLACE INTO sqlite_sequence (name, seq) VALUES ('evidence', ?)",
    ).run(counts.evidence);

    for (const trigger of pausedTriggers) {
      db.exec(trigger.sql);
    }
    db.exec("COMMIT");
  } catch (error) {
    try {
      db.exec("ROLLBACK");
    } catch {
      // Ignore rollback error if transaction already closed.
    }
    db.close();
    throw error;
  }

  // Verify foreign key integrity before switching to WAL.
  const fkErrors = db.prepare("PRAGMA foreign_key_check").all();
  if (fkErrors.length > 0) {
    db.close();
    throw new Error(
      `Generated workspace failed PRAGMA foreign_key_check (${fkErrors.length} violations): ${JSON.stringify(fkErrors.slice(0, 5))}`,
    );
  }
  db.exec("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;");
  db.close();

  // Write synthetic attachment files to disk in parallel so restore points and Files browse see real files.
  let writtenBytes = 0;
  if (writeFiles) {
    const attRoot = `${workspacePath}.attachments`;
    const pngSamples = [
      makePng(320, 200),
      makePng(160, 100),
      makePng(64, 40),
      makePng(16, 10),
    ].sort((a, b) => b.length - a.length);
    const textFiller = Buffer.from(
      "Synthetic attachment body for ticketd speed scenes. ".repeat(600),
    );
    const htmlFiller = Buffer.from(
      "<!doctype html><html><body><h1>Synthetic Report</h1><p>Deterministic speed-scene fixture.</p></body></html>\n".repeat(
        180,
      ),
    );

    const queue = [...attachmentsToWrite];
    const writeOne = async (item) => {
      const target = path.join(attRoot, item.locator);
      await fs.promises.mkdir(path.dirname(target), { recursive: true });
      let data;
      if (item.originalFilename.endsWith(".png")) {
        const sample =
          pngSamples.find((p) => p.length <= item.sizeBytes) ??
          pngSamples[pngSamples.length - 1];
        data = Buffer.alloc(Math.max(sample.length, item.sizeBytes));
        sample.copy(data);
      } else if (item.originalFilename.endsWith(".html")) {
        data = htmlFiller.subarray(
          0,
          Math.min(htmlFiller.length, item.sizeBytes),
        );
      } else {
        data = textFiller.subarray(
          0,
          Math.min(textFiller.length, item.sizeBytes),
        );
      }
      await fs.promises.writeFile(target, data);
      writtenBytes += data.length;
    };

    const writers = Array.from({ length: 12 }, async () => {
      while (queue.length > 0) {
        const next = queue.pop();
        if (next) await writeOne(next);
      }
    });
    await Promise.all(writers);
  }

  const manifest = {
    scale,
    seed,
    deviceCode,
    workspacePath,
    repoDir,
    busiestChatId,
    busiestChatTitle,
    featuredPlanName,
    featuredTicketRef,
    featuredDocId,
    ...(boardFixture && {
      workflowBoard: {
        type: boardFixture.types[0].name,
        firstStep: boardFixture.firstStep,
      },
    }),
    counts: {
      ...counts,
      historyRows: historyNumber,
      attachmentBytes: writtenBytes,
      databaseBytes: fs.statSync(workspacePath).size,
    },
  };
  fs.writeFileSync(
    path.join(resolvedOut, "manifest.json"),
    JSON.stringify(manifest, null, 2),
  );
  return manifest;
}

if (
  process.argv[1] &&
  import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href
) {
  const argv = process.argv.slice(2);
  const opts = {
    outDir: null,
    cliPath: null,
    scale: 1,
    seed: 20261225,
    writeFiles: true,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--out") opts.outDir = argv[++i];
    else if (arg === "--cli") opts.cliPath = argv[++i];
    else if (arg === "--scale") opts.scale = Number(argv[++i]);
    else if (arg === "--seed") opts.seed = Number(argv[++i]);
    else if (arg === "--no-files") opts.writeFiles = false;
    else throw new Error(`Unknown option: ${arg}`);
  }
  if (!opts.outDir || !opts.cliPath) {
    console.error(
      "Usage: node benchmarks/scenes/generate-workspace.mjs --out <dir> --cli <path-to-ticketd> [--scale 1|3|7] [--seed N] [--no-files]",
    );
    process.exit(2);
  }
  const started = Date.now();
  const manifest = await generateWorkspace(opts);
  const elapsed = ((Date.now() - started) / 1000).toFixed(1);
  console.log(
    JSON.stringify({ elapsedSeconds: Number(elapsed), ...manifest }, null, 2),
  );
}
