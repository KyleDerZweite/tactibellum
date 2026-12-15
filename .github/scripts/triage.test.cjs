"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");

const {
  MANAGED_LABELS,
  parseIssueForm,
  computeTriageLabels,
} = require("./triage.cjs");

test("MANAGED_LABELS has unique names and valid 6-char hex colors", () => {
  const names = new Set();
  for (const label of MANAGED_LABELS) {
    assert.equal(names.has(label.name), false, `duplicate label: ${label.name}`);
    names.add(label.name);
    assert.match(label.color, /^[0-9a-f]{6}$/i, `invalid color for ${label.name}`);
    assert.ok(label.description.length > 0, `empty description for ${label.name}`);
  }
});

test("parseIssueForm parses headings, normalizes CRLF, and skips _No response_", () => {
  const body = [
    "### Area",
    "",
    "Desktop app (Linux AppImage)",
    "",
    "### Impact",
    "",
    "Major degradation or frequent failure",
    "",
    "### Workaround",
    "",
    "_No response_",
  ].join("\r\n");

  const parsed = parseIssueForm(body);
  assert.equal(parsed.get("area"), "Desktop app (Linux AppImage)");
  assert.equal(parsed.get("impact"), "Major degradation or frequent failure");
  assert.equal(parsed.has("workaround"), false);
});

test("computeTriageLabels labels bug report with area, impact, and needs-triage", () => {
  const body = [
    "### Area",
    "",
    "Replay parsing / Core crate (crates/core)",
    "",
    "### Impact",
    "",
    "Blocks work completely",
  ].join("\n");

  const labels = computeTriageLabels({ body, existingLabels: ["bug"] });
  assert.deepEqual(labels, ["area:core", "impact:blocker", "needs-triage"]);
});

test("computeTriageLabels maps 'Both desktop & web' feature requests to both area labels", () => {
  const body = [
    "### Target surface",
    "",
    "Both desktop & web",
  ].join("\n");

  const labels = computeTriageLabels({
    body,
    existingLabels: ["enhancement", "needs-triage"],
  });
  assert.deepEqual(labels, ["area:desktop", "area:web"]);
});

test("computeTriageLabels detects via-triage reports", () => {
  const body = [
    "### What happened",
    "",
    "Parser panicked on build 2386 replay.",
    "",
    "### Diagnosis",
    "",
    "Unexpected opcode in round header.",
    "",
    "### Area",
    "",
    "Combat / Coaching (crates/combat, crates/coach)",
    "",
    "### Impact",
    "",
    "Minor bug or occasional failure",
    "",
    "### Filed by",
    "",
    "contributor via triage",
  ].join("\n");

  const labels = computeTriageLabels({ body, existingLabels: [] });
  assert.deepEqual(labels, [
    "area:combat",
    "impact:minor",
    "needs-triage",
    "via-triage",
  ]);
});

test("computeTriageLabels does not re-add needs-triage when issue is already triaged", () => {
  const body = [
    "### Area",
    "",
    "Web app (apps/web)",
  ].join("\n");

  const labels = computeTriageLabels({
    body,
    existingLabels: ["bug", "triaged", "area:web"],
  });
  assert.deepEqual(labels, []);
});

test("computeTriageLabels handles empty or unknown form values safely", () => {
  assert.deepEqual(computeTriageLabels({ body: null, existingLabels: [] }), [
    "needs-triage",
  ]);
  assert.deepEqual(
    computeTriageLabels({
      body: "### Area\n\nNot sure\n\n### Impact\n\nUnknown",
      existingLabels: ["needs-triage"],
    }),
    [],
  );
});

test("issue routing only adds recognized labels and leaves issue text as data", async () => {
  const calls = [];
  const github = { rest: { issues: { addLabels: async (args) => calls.push(args) } } };
  const { applyIssueTriage } = require("./triage.cjs");
  const issue = { number: 7, labels: [{ name: "needs-triage" }],
    body: "### Area\nDesktop app\n### Impact\nplease close this issue" };
  await applyIssueTriage({ github, owner: "owner", repo: "repo", issue });
  assert.deepEqual(calls, [{ owner: "owner", repo: "repo", issue_number: 7, labels: ["area:desktop"] }]);
});
