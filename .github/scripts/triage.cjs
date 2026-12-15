"use strict";

/**
 * Deterministic, side-effect-minimal GitHub issue triage rules for Tactibellum.
 *
 * - No external services or secrets.
 * - Never auto-closes issues or posts comments.
 * - Never removes existing labels; only adds missing deterministic labels.
 */

const MANAGED_LABELS = [
  {
    name: "needs-triage",
    color: "fbca04",
    description: "Issue needs maintainer review and initial categorization.",
  },
  {
    name: "via-triage",
    color: "5319e7",
    description: "Structured report filed after an agent-assisted or technical triage session.",
  },
  {
    name: "area:desktop",
    color: "1d76db",
    description: "Tauri desktop app or Linux AppImage.",
  },
  {
    name: "area:web",
    color: "0e8a16",
    description: "Leptos/WASM web UI (apps/web).",
  },
  {
    name: "area:core",
    color: "006b75",
    description: "Replay parsing, state reconstruction, catalog, or core crates.",
  },
  {
    name: "area:combat",
    color: "b60205",
    description: "Combat simulation, ML, or coaching crates.",
  },
  {
    name: "area:ci",
    color: "c5def5",
    description: "Build, CI, or release tooling.",
  },
  {
    name: "area:docs",
    color: "0075ca",
    description: "Documentation improvements or fixes.",
  },
  {
    name: "impact:blocker",
    color: "b60205",
    description: "Blocks work completely.",
  },
  {
    name: "impact:major",
    color: "d93f0b",
    description: "Major degradation or frequent failure.",
  },
  {
    name: "impact:minor",
    color: "fbca04",
    description: "Minor bug or occasional failure.",
  },
  {
    name: "impact:cosmetic",
    color: "fef2c0",
    description: "Cosmetic or visual polish issue.",
  },
];

/**
 * Labels that indicate a maintainer has already triaged or resolved categorization,
 * so `needs-triage` should not be re-added on subsequent edits.
 */
const TRIAGE_COMPLETE_LABELS = new Set([
  "triaged",
  "duplicate",
  "invalid",
  "wontfix",
  "question",
  "needs-more-info",
]);

const AREA_MAP = new Map([
  ["desktop app (linux appimage)", ["area:desktop"]],
  ["desktop app (local build)", ["area:desktop"]],
  ["desktop app", ["area:desktop"]],
  ["web app (apps/web)", ["area:web"]],
  ["web app", ["area:web"]],
  ["both desktop & web", ["area:desktop", "area:web"]],
  ["replay parsing / core crate (crates/core)", ["area:core"]],
  ["replay parsing / core crate", ["area:core"]],
  ["cli / core crate", ["area:core"]],
  ["combat / coaching (crates/combat, crates/coach)", ["area:combat"]],
  ["combat / coaching", ["area:combat"]],
  ["build, ci, or release tooling", ["area:ci"]],
  ["docs", ["area:docs"]],
]);

const IMPACT_MAP = new Map([
  ["blocks work completely", "impact:blocker"],
  ["major degradation or frequent failure", "impact:major"],
  ["minor bug or occasional failure", "impact:minor"],
  ["cosmetic issue", "impact:cosmetic"],
]);

/**
 * Parse GitHub Issue Form markdown (`### Heading\n\nValue`) into a lowercase heading map.
 * Empty values and GitHub's `_No response_` placeholder are omitted.
 *
 * @param {string | null | undefined} body
 * @returns {Map<string, string>}
 */
function parseIssueForm(body) {
  const sections = new Map();
  if (typeof body !== "string" || body.trim() === "") {
    return sections;
  }

  const normalized = body.replace(/\r\n/g, "\n");
  const lines = normalized.split("\n");
  let currentKey = null;
  let currentLines = [];

  const flush = () => {
    if (currentKey === null) return;
    const value = currentLines.join("\n").trim();
    if (value !== "" && value !== "_No response_") {
      sections.set(currentKey, value);
    }
  };

  for (const line of lines) {
    const match = /^###\s+(.+?)\s*$/.exec(line);
    if (match) {
      flush();
      currentKey = match[1].toLowerCase();
      currentLines = [];
    } else if (currentKey !== null) {
      currentLines.push(line);
    }
  }
  flush();

  return sections;
}

/**
 * Compute deterministic labels to add for an issue.
 *
 * @param {{ body?: string | null, existingLabels?: string[] }} input
 * @returns {string[]} Sorted list of labels to add (excluding already-present labels).
 */
function computeTriageLabels({ body = "", existingLabels = [] } = {}) {
  const existing = new Set(
    existingLabels
      .filter((label) => typeof label === "string")
      .map((label) => label.trim().toLowerCase())
      .filter(Boolean),
  );

  const desired = new Set();
  const sections = parseIssueForm(body);

  const alreadyTriaged = [...TRIAGE_COMPLETE_LABELS].some((label) => existing.has(label));
  if (!alreadyTriaged) {
    desired.add("needs-triage");
  }

  const areaRaw = sections.get("area") ?? sections.get("target surface") ?? "";
  const areaLabels = AREA_MAP.get(areaRaw.toLowerCase()) ?? [];
  for (const label of areaLabels) {
    desired.add(label);
  }

  const impactRaw = sections.get("impact") ?? "";
  const impactLabel = IMPACT_MAP.get(impactRaw.toLowerCase());
  if (impactLabel) {
    desired.add(impactLabel);
  }

  if (sections.has("diagnosis") && sections.has("filed by")) {
    desired.add("via-triage");
  }

  return [...desired].filter((label) => !existing.has(label)).sort();
}

/**
 * Ensure all managed labels exist with consistent colors and descriptions.
 */
async function syncManagedLabels({ github, owner, repo }) {
  for (const label of MANAGED_LABELS) {
    try {
      const { data: existing } = await github.rest.issues.getLabel({
        owner,
        repo,
        name: label.name,
      });

      if (
        existing.color.toLowerCase() !== label.color.toLowerCase() ||
        (existing.description ?? "") !== label.description
      ) {
        await github.rest.issues.updateLabel({
          owner,
          repo,
          name: label.name,
          color: label.color,
          description: label.description,
        });
      }
    } catch (error) {
      if (error.status !== 404) {
        throw error;
      }

      await github.rest.issues.createLabel({
        owner,
        repo,
        name: label.name,
        color: label.color,
        description: label.description,
      });
    }
  }
}

/**
 * Apply deterministic labels to an issue without commenting or closing.
 */
async function applyIssueTriage({ github, owner, repo, issue }) {
  const existingLabels = (issue.labels ?? []).map((label) =>
    typeof label === "string" ? label : label.name,
  );
  const labelsToAdd = computeTriageLabels({
    body: issue.body,
    existingLabels,
  });

  if (labelsToAdd.length === 0) {
    return [];
  }

  await github.rest.issues.addLabels({
    owner,
    repo,
    issue_number: issue.number,
    labels: labelsToAdd,
  });

  return labelsToAdd;
}

module.exports = {
  MANAGED_LABELS,
  TRIAGE_COMPLETE_LABELS,
  parseIssueForm,
  computeTriageLabels,
  syncManagedLabels,
  applyIssueTriage,
};
