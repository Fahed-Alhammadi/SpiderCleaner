#!/usr/bin/env node
// Sums up the checks of a pull request in one status on its commit, "CI passed". main asks for that one
// status before a merge: it cannot ask for the workflows by name, because a change starts only those it needs.
//   node scripts/ci-passed.mjs             in .github/workflows/ci-passed.yml
// - failure: the newest run of a workflow ended, and not well (failed, cancelled, timed out, not allowed).
// - pending: a run has not ended, or no run is there.
// - success: every workflow the pull request started has ended well. A skipped one counts as well.
// It reads from the environment: GITHUB_REPOSITORY, GITHUB_SERVER_URL, GITHUB_RUN_ID, GH_TOKEN (for gh), and
// EVENT_RUN, the run that started this one (github.event.workflow_run) as JSON. When GitHub gives no answer
// it writes no status and ends with an error, so nothing is ever green by mistake.
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

/** The name main asks for. The ruleset of main holds the same words. */
export const CONTEXT = 'CI passed';

const WELL = ['success', 'skipped', 'neutral'];

/**
 * The list GitHub gives, with what the event said about its own run. The list can be a moment behind the
 * event, and no later event would put that right. What the event says counts only when it is newer.
 * @param {object[]} runs
 * @param {object} event
 */
export function withEvent(runs, event) {
  const listed = runs.find((run) => run.id === event.id);
  if (listed === undefined) return [...runs, event];
  const newer = event.run_attempt > listed.run_attempt || (event.run_attempt === listed.run_attempt && event.status === 'completed' && listed.status !== 'completed');
  return newer ? runs.map((run) => (run === listed ? event : run)) : runs;
}

/**
 * The status for the runs of one commit.
 * @param {{ workflow_id: number, run_number: number, name: string, status: string, conclusion: string | null }[]} runs
 * @returns {{ state: 'success' | 'pending' | 'failure', description: string }}
 */
export function summary(runs) {
  const newest = new Map();
  for (const run of runs) {
    const other = newest.get(run.workflow_id);
    if (other === undefined || run.run_number > other.run_number) newest.set(run.workflow_id, run);
  }
  const all = [...newest.values()].sort((a, b) => a.name.localeCompare(b.name));
  const names = (list) => list.map((run) => run.name).join(', ');
  const bad = all.filter((run) => run.status === 'completed' && !WELL.includes(run.conclusion));
  if (bad.length > 0) return { state: 'failure', description: `Did not pass: ${names(bad)}` };
  const open = all.filter((run) => run.status !== 'completed');
  if (open.length > 0) return { state: 'pending', description: `Still running: ${names(open)}` };
  if (all.length === 0) return { state: 'pending', description: 'No check has started yet' };
  return { state: 'success', description: `Passed: ${names(all)}` };
}

function main() {
  const { GITHUB_REPOSITORY: repository, GITHUB_SERVER_URL: server, GITHUB_RUN_ID: id } = process.env;
  const event = JSON.parse(process.env.EVENT_RUN ?? '{}');
  const sha = String(event.head_sha);
  if (!/^[0-9a-f]{40}$/.test(sha) || event.event !== 'pull_request') {
    console.error('::error::EVENT_RUN is not the run of a pull request');
    process.exit(2);
  }
  const gh = (...args) => execFileSync('gh', ['api', ...args], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, stdio: ['ignore', 'pipe', 'inherit'] });
  const { workflow_runs: runs } = JSON.parse(gh(`repos/${repository}/actions/runs?head_sha=${sha}&event=pull_request&per_page=100`));
  const { state, description } = summary(withEvent(runs, event));
  gh('--silent', '-X', 'POST', `repos/${repository}/statuses/${sha}`, '-f', `state=${state}`, '-f', `context=${CONTEXT}`, '-f', `description=${description}`, '-f', `target_url=${server}/${repository}/actions/runs/${id}`);
  console.log(`${CONTEXT}: ${state}. ${description}`);
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main();
