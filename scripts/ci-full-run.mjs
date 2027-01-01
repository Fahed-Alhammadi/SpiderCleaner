#!/usr/bin/env node
// Says whether one run of the CI workflow was a full run that passed:
//   node scripts/ci-full-run.mjs JOBS_FILE
// JOBS_FILE has one line per job of the run, "conclusion<TAB>name", as this command writes them:
//   gh api --paginate "repos/OWNER/NAME/actions/runs/ID/jobs?per_page=100" \
//     --jq '.jobs[] | "\(.conclusion)\t\(.name)"'
// Exits 0 when every job of FULL_RUN_JOBS ran and passed, as often as its matrix makes it, and no job of
// the run failed or was cancelled. Exits 1 and names every problem otherwise.
//
// A skipped job is not a pass. A push that changes only texts or pictures skips the builds
// and the tests on real systems (scripts/ci-changes.mjs), and its run still ends green. Such a run is not
// a full run. Two places ask this question:
// - the release workflow, before it builds a tag (.github/workflows/release.yml, job "check"). When the run of
//   the tagged commit is not a full one, it asks scripts/ci-changes.mjs for an earlier full run of the same code;
// - the CI workflow itself, when it looks for the last commit that was fully tested (job "changes").
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

/**
 * Every job of .github/workflows/ci.yml: how often it must have passed, and the start of the name GitHub
 * gives it. "Real Linux (" also counts the job that drives the app: three images and that one.
 * The real macOS tests have no line of their own: they are the last steps of "Test (macos-26)", so that
 * job passes only when they passed. The second line asks for that job by name: three test jobs of some
 * other systems would not do.
 * A test (desktop/tests/release-scripts.test.ts) holds this list to the workflow file.
 */
export const FULL_RUN_JOBS = [
  [1, 'What changed ('],
  [3, 'Test ('],
  [1, 'Test (macos-'],
  [4, 'Real Linux ('],
  [1, 'Real Linux (apt flow'],
  [1, 'Real Windows ('],
  [1, 'Window layout ('],
  [1, 'Texts and pages ('],
  [1, 'Lint workflows'],
  [1, 'audit'],
];

/**
 * The jobs of a run, from the lines "conclusion<TAB>name".
 * @param {string} text
 * @returns {{ conclusion: string, name: string }[]}
 */
export function parseJobs(text) {
  return text
    .split('\n')
    .filter((line) => line.trim() !== '')
    .map((line) => {
      const tab = line.indexOf('\t');
      return tab < 0 ? { conclusion: '', name: line } : { conclusion: line.slice(0, tab), name: line.slice(tab + 1) };
    });
}

/**
 * Why a run is not a full run that passed. Empty when it is one.
 * @param {string} text the lines "conclusion<TAB>name"
 * @returns {string[]}
 */
export function fullRunProblems(text) {
  const jobs = parseJobs(text);
  const problems = [];
  for (const [count, name] of FULL_RUN_JOBS) {
    const passed = jobs.filter((job) => job.conclusion === 'success' && job.name.startsWith(name)).length;
    if (passed < count) problems.push(`"${name}" passed ${passed} times, expected ${count}`);
  }
  for (const job of jobs) {
    if (job.conclusion !== 'success' && job.conclusion !== 'skipped') {
      problems.push(`"${job.name}" did not pass (${job.conclusion || 'no result'})`);
    }
  }
  return problems;
}

function main() {
  const file = process.argv[2];
  if (file === undefined || process.argv.length !== 3) {
    console.error('usage: ci-full-run.mjs JOBS_FILE');
    process.exit(2);
  }
  const problems = fullRunProblems(readFileSync(file, 'utf8'));
  for (const problem of problems) console.error(`  ${problem}`);
  process.exit(problems.length === 0 ? 0 : 1);
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main();
