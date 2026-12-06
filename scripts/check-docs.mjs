#!/usr/bin/env node
// Offline repository documentation checks:
// 1. Relative Markdown links and #heading anchors across tracked and new .md files.
// 2. Unique 4-digit ADR numbers under docs/adr/.
// 3. Size cap on root and docs/ files so binaries and review exports stay out of Git.
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

export const DEFAULT_MAX_BYTES = 512_000;
export const DEFAULT_SIZE_ALLOWLIST = new Set([
  "Cargo.lock",
  "package-lock.json",
]);

const SKIP_DIRS = new Set([
  ".git",
  ".local",
  "node_modules",
  "target",
  "vendor",
]);

function isIgnoredPath(rel) {
  const parts = rel.split("/");
  if (parts.some((p) => SKIP_DIRS.has(p) || p === "dist")) return true;
  if (rel.startsWith("apps/docs/build/")) return true;
  return false;
}

function listFiles(rootDir) {
  try {
    const out = execFileSync(
      "git",
      ["ls-files", "-z", "--cached", "--others", "--exclude-standard"],
      { cwd: rootDir, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] },
    );
    return out
      .split("\0")
      .filter(Boolean)
      .filter((rel) => !isIgnoredPath(rel))
      .filter((rel) => existsSync(path.join(rootDir, rel)));
  } catch {
    const found = [];
    const walk = (dir, prefix) => {
      for (const entry of readdirSync(dir, { withFileTypes: true })) {
        const rel = prefix ? `${prefix}/${entry.name}` : entry.name;
        if (isIgnoredPath(rel)) continue;
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) walk(full, rel);
        else if (entry.isFile()) found.push(rel);
      }
    };
    walk(rootDir, "");
    return found;
  }
}

export function slugifyHeading(raw) {
  let text = raw.trim();
  // Strip optional Fumadocs custom id suffix: "Heading [#custom-id]"
  text = text.replace(/\s+\[#[^\]]+\]\s*$/, "");
  // Strip HTML tags (e.g. inline anchors <a id="..."></a>)
  text = text.replace(/<[^>]+>/g, "");
  // Unwrap inline markdown links and images: [label](url) -> label
  text = text.replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1");
  // Remove inline code backticks, asterisks, tildes, and emphasis-delimiting underscores
  // (keeping intra-word underscores such as request_id, matching GitHub heading anchors).
  text = text.replace(/[`*~]/g, "");
  text = text.replace(/(?<![\p{L}\p{N}])_+|_+(?![\p{L}\p{N}])/gu, "");
  return text
    .toLowerCase()
    .replace(/[^\p{L}\p{N}_ -]/gu, "")
    .trim()
    .replace(/ /g, "-");
}

/**
 * Strips fenced code blocks, single- and multi-line HTML comments, and inline code spans
 * so link scanning and HTML anchor extraction inspect only rendered Markdown content.
 * Inline code spans are skipped before checking for `<!--`, so literal `` `<!--` ``
 * examples never start an unclosed HTML comment.
 */
function stripNonRenderedRegions(markdown) {
  const lines = markdown.split(/\r?\n/);
  const out = [];
  let fence = null;
  let inComment = false;

  for (const rawLine of lines) {
    const trimmed = rawLine.trimStart();
    if (fence) {
      const closeRe = new RegExp(`^${fence.char}{${fence.len},}\\s*$`);
      if (closeRe.test(trimmed)) fence = null;
      out.push("");
      continue;
    }
    if (!inComment) {
      const m = trimmed.match(/^(`{3,}|~{3,})/);
      if (m) {
        fence = { char: m[1][0], len: m[1].length };
        out.push("");
        continue;
      }
    }

    let line = "";
    let i = 0;
    while (i < rawLine.length) {
      if (inComment) {
        const end = rawLine.indexOf("-->", i);
        if (end === -1) {
          i = rawLine.length;
        } else {
          inComment = false;
          i = end + 3;
        }
        continue;
      }

      // Skip inline code spans before interpreting HTML comments.
      if (rawLine[i] === "`") {
        let ticks = 1;
        while (rawLine[i + ticks] === "`") ticks += 1;
        const delim = "`".repeat(ticks);
        let close = rawLine.indexOf(delim, i + ticks);
        while (close !== -1) {
          const beforeOk = rawLine[close - 1] !== "`";
          const afterOk = rawLine[close + ticks] !== "`";
          if (beforeOk && afterOk) break;
          close = rawLine.indexOf(delim, close + 1);
        }
        if (close !== -1) {
          i = close + ticks;
          continue;
        }
        line += delim;
        i += ticks;
        continue;
      }

      if (rawLine.startsWith("<!--", i)) {
        const end = rawLine.indexOf("-->", i + 4);
        if (end === -1) {
          inComment = true;
          i = rawLine.length;
        } else {
          i = end + 3;
        }
        continue;
      }

      line += rawLine[i];
      i += 1;
    }

    out.push(line);
  }
  return out.join("\n");
}

export function collectAnchors(markdown) {
  const anchors = new Set();
  const counts = new Map();
  const rendered = stripNonRenderedRegions(markdown);
  const rawLines = markdown.split(/\r?\n/);
  const renderedLines = rendered.split(/\r?\n/);

  for (let i = 0; i < renderedLines.length; i += 1) {
    const renderedLine = renderedLines[i];
    if (!renderedLine) continue;

    // Collect real HTML anchors only from rendered content (excluding code spans and comments).
    for (const m of renderedLine.matchAll(
      /<[a-zA-Z][^>]*\b(?:id|name)="([^"]+)"[^>]*>/g,
    )) {
      anchors.add(m[1]);
    }

    // Read heading text from the original line when renderedLine confirms it is a live heading
    // (preserving inline code text such as ## `request_id` inside headings).
    if (!/^#{1,6}\s+/.test(renderedLine)) continue;
    const heading = rawLines[i].match(/^#{1,6}\s+(.+?)\s*#*\s*$/);
    if (!heading) continue;
    const raw = heading[1];
    const custom = raw.match(/\[#([^\]]+)\]\s*$/);
    if (custom) anchors.add(custom[1]);
    const base = slugifyHeading(raw);
    if (!base) continue;
    const seen = counts.get(base) ?? 0;
    counts.set(base, seen + 1);
    anchors.add(seen === 0 ? base : `${base}-${seen}`);
  }
  return anchors;
}

function parseLinkTarget(raw) {
  let target = raw.trim();
  if (target.startsWith("<")) {
    const end = target.indexOf(">");
    if (end !== -1) target = target.slice(1, end).trim();
  } else {
    const ws = target.search(/\s/);
    if (ws !== -1) target = target.slice(0, ws);
  }
  return target;
}

/**
 * Extracts inline Markdown link destinations (supporting balanced parentheses and `<...>`
 * destinations) as well as reference-style link definitions (`[id]: destination`).
 */
export function extractLinkTargets(rendered) {
  const targets = [];

  // 1. Inline links and images: [label](destination)
  let i = 0;
  while (i < rendered.length) {
    const open = rendered.indexOf("](", i);
    if (open === -1) break;
    let pos = open + 2;
    while (
      pos < rendered.length &&
      (rendered[pos] === " " || rendered[pos] === "\t")
    ) {
      pos += 1;
    }
    if (pos >= rendered.length || rendered[pos] === "\n") {
      i = open + 2;
      continue;
    }

    if (rendered[pos] === "<") {
      const closeAngle = rendered.indexOf(">", pos + 1);
      if (closeAngle === -1) {
        i = pos + 1;
        continue;
      }
      const closeParen = rendered.indexOf(")", closeAngle + 1);
      if (closeParen === -1) {
        i = closeAngle + 1;
        continue;
      }
      const target = parseLinkTarget(rendered.slice(pos, closeAngle + 1));
      if (target) targets.push(target);
      i = closeParen + 1;
      continue;
    }

    let depth = 1;
    let end = pos;
    while (end < rendered.length && depth > 0) {
      const ch = rendered[end];
      if (ch === "\\" && end + 1 < rendered.length) {
        end += 2;
        continue;
      }
      if (ch === "\n") break;
      if (ch === "(") depth += 1;
      else if (ch === ")") {
        depth -= 1;
        if (depth === 0) break;
      }
      end += 1;
    }
    if (depth === 0) {
      const target = parseLinkTarget(rendered.slice(pos, end));
      if (target) targets.push(target);
      i = end + 1;
    } else {
      i = open + 2;
    }
  }

  // 2. Reference-style link definitions: [label]: destination
  for (const line of rendered.split("\n")) {
    const def = line.match(/^\s{0,3}\[([^\]]+)\]:\s*(.+)$/);
    if (!def) continue;
    const target = parseLinkTarget(def[2]);
    if (target) targets.push(target);
  }

  return targets;
}

export function checkDocs(
  rootDir,
  {
    maxBytes = DEFAULT_MAX_BYTES,
    sizeAllowlist = DEFAULT_SIZE_ALLOWLIST,
    files = null,
  } = {},
) {
  const errors = [];
  const allFiles = (files ?? listFiles(rootDir)).map((f) =>
    f.replace(/\\/g, "/"),
  );
  const mdFiles = allFiles.filter((f) => f.endsWith(".md"));
  const anchorCache = new Map();

  const getAnchors = (fullPath) => {
    if (!anchorCache.has(fullPath)) {
      const text = readFileSync(fullPath, "utf8");
      anchorCache.set(fullPath, collectAnchors(text));
    }
    return anchorCache.get(fullPath);
  };

  // 1. Relative Markdown links and heading anchors.
  for (const rel of mdFiles) {
    const full = path.join(rootDir, rel);
    if (!existsSync(full)) continue;
    const raw = readFileSync(full, "utf8");
    const rendered = stripNonRenderedRegions(raw);
    const dir = path.dirname(full);

    for (const target of extractLinkTargets(rendered)) {
      if (/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(target)) continue;
      if (target.startsWith("//") || target.startsWith("/")) continue;
      if (target.includes("<") || target.includes(">")) continue;

      const hashIdx = target.indexOf("#");
      const rawPath = hashIdx === -1 ? target : target.slice(0, hashIdx);
      const fragment = hashIdx === -1 ? "" : target.slice(hashIdx + 1);

      let decodedPath = rawPath;
      if (rawPath) {
        try {
          decodedPath = decodeURIComponent(rawPath);
        } catch {
          // Keep literal path if not valid percent-encoding.
        }
      }

      const resolved = decodedPath ? path.resolve(dir, decodedPath) : full;
      if (!existsSync(resolved)) {
        errors.push(`${rel}: broken link (${target})`);
        continue;
      }

      if (fragment && resolved.endsWith(".md") && statSync(resolved).isFile()) {
        let decoded = fragment;
        try {
          decoded = decodeURIComponent(fragment);
        } catch {
          // Keep literal fragment if not valid percent-encoding.
        }
        const anchors = getAnchors(resolved);
        if (!anchors.has(decoded)) {
          errors.push(`${rel}: broken anchor (${target})`);
        }
      }
    }
  }

  // 2. Unique 4-digit ADR numbers under docs/adr/.
  const adrFiles = allFiles
    .filter((f) => f.startsWith("docs/adr/") && f.endsWith(".md"))
    .filter((f) => !f.slice("docs/adr/".length).includes("/"))
    .filter((f) => f !== "docs/adr/README.md")
    .sort();
  const adrNumbers = new Map();
  for (const rel of adrFiles) {
    const name = path.basename(rel);
    const match = name.match(/^(\d{4})-[a-z0-9-]+\.md$/);
    if (!match) {
      errors.push(`${rel}: ADR filename must match NNNN-slug.md`);
      continue;
    }
    const num = match[1];
    const prev = adrNumbers.get(num);
    if (prev) {
      errors.push(
        `${rel}: duplicate ADR number ${num} (already used by ${prev})`,
      );
    } else {
      adrNumbers.set(num, rel);
    }
  }

  // 3. Size cap on docs/ and root-level files.
  for (const rel of allFiles) {
    const isRootFile = !rel.includes("/");
    const isDocsFile = rel.startsWith("docs/");
    if (!isRootFile && !isDocsFile) continue;
    if (sizeAllowlist.has(rel)) continue;
    const full = path.join(rootDir, rel);
    if (!existsSync(full)) continue;
    const st = statSync(full);
    if (st.isFile() && st.size > maxBytes) {
      errors.push(
        `${rel}: ${st.size} bytes exceeds ${maxBytes}-byte limit (keep large exports/binaries out of Git or allowlist explicitly)`,
      );
    }
  }

  return {
    checkedMarkdownFiles: mdFiles.length,
    checkedAdrs: adrFiles.length,
    errors,
  };
}

if (
  process.argv[1] &&
  import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href
) {
  const rootDir = process.argv[2]
    ? path.resolve(process.argv[2])
    : process.cwd();
  const result = checkDocs(rootDir);
  if (result.errors.length > 0) {
    for (const err of result.errors) console.error(`docs-check: ${err}`);
    process.exitCode = 1;
  } else {
    console.log(
      `Docs check passed: ${result.checkedMarkdownFiles} Markdown files, ${result.checkedAdrs} unique ADRs.`,
    );
  }
}
