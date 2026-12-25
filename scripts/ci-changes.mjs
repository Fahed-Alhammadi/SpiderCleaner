#!/usr/bin/env node
// Says whether a CI run must build and test, or whether only texts, the website or pictures changed:
//   node scripts/ci-changes.mjs            in the job "changes" of .github/workflows/ci.yml
//   node scripts/ci-changes.mjs --paths    reads paths from standard input, one per line, and prints the
//                                          answer for that list (to try the rule by hand)
// It writes two lines to the file GITHUB_OUTPUT names:
//   code=true|false      true: every job runs. false: the builds and the tests on real systems are skipped.
//   website=true|false   true: something below Website/ changed, so the website is measured.
//
// The rule. It compares the commit of this run with the nearest earlier commit for which CI ran in full
// and passed (scripts/ci-full-run.mjs: every job, none skipped). Only when every path that differs is a
// text does it answer code=false. So a push of texts on top of code that was never tested, or whose run
// failed or was cancelled, still tests that code. Whenever the answer is not certain, it is code=true:
// no such earlier commit among the last runs, a question to GitHub or git that failed, an empty list.
// A run by hand (workflow_dispatch) always answers code=true.
//
// What counts as a text (isText below): docs/, Website/, screenshots/, the issue forms, pictures below
// assets/, and Markdown files outside the folders that hold code. Everything else is code, also the
// workflows, .gitignore, and every file below crates/, desktop/ and scripts/, a Markdown file included.
// CHANGELOG.md and LICENSE are code: the app is built with both inside (desktop/src-tauri/src/about.rs),
// and a Rust test reads the changelog.
import { execFileSync } from 'node:child_process';
import { appendFileSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { fullRunProblems } from './ci-full-run.mjs';

/** Files a build contains although they read like texts. Paths from the top of the repository. */
export const BUILT_IN = ['CHANGELOG.md', 'LICENSE'];

/** Folders in which every file is code, whatever its name: a build or a test may read it. */
const CODE_FOLDERS = ['crates/', 'desktop/', 'scripts/', '.github/workflows/'];

/** Folders that hold only texts, pages and pictures. */
const TEXT_FOLDERS = ['docs/', 'Website/', 'screenshots/', '.github/ISSUE_TEMPLATE/'];

/** Picture files below assets/. A script or a tool there is code. */
const PICTURE = /\.(png|jpe?g|gif|webp|svg)$/;

/**
 * Whether a change of this path can change neither the app nor the result of a build or a Rust test.
 * @param {string} path from the top of the repository, with forward slashes, as git prints it
 */
export function isText(path) {
  if (path === '' || path.startsWith('/') || path.split('/').includes('..')) return false;
  if (BUILT_IN.includes(path)) return false;
  if (CODE_FOLDERS.some((folder) => path.startsWith(folder))) return false;
  if (TEXT_FOLDERS.some((folder) => path.startsWith(folder))) return true;
  if (path.endsWith('.md')) return true;
  if (path.startsWith('assets/') && PICTURE.test(path)) return true;
  return false;
}

/**
 * The answer for a list of changed paths. A renamed file must be in the list under both names, and a
 * deleted file under its old one (git diff --no-renames prints them so).
 * @param {string[]} paths
 * @returns {{ code: boolean, website: boolean, reason: string }}
 */
export function classify(paths) {
  const website = paths.some((path) => path.startsWith('Website/'));
  if (paths.length === 0) return { code: true, website, reason: 'No changed path was found, so nothing is taken for granted' };
  const code = paths.filter((path) => !isText(path));
  if (code.length > 0) {
    const more = code.length > 5 ? ` and ${code.length - 5} more` : '';
    return { code: true, website, reason: `Code changed: ${code.slice(0, 5).join(', ')}${more}` };
  }
  return { code: false, website, reason: `Only texts, pages or pictures changed (${paths.length} files)` };
}

/**
 * The answer for one run of the workflow.
 * @param {object} input
 * @param {string} input.event the event that started the run
 * @param {() => { databaseId: number, headSha: string, event: string }[]} input.runs the last runs of CI
 *   that ended as a success, newest first
 * @param {(sha: string) => number | undefined} input.distance how many commits lie between that commit and
 *   the one of this run, or undefined when it is not an ancestor of it (or not known here)
 * @param {(run: number) => string} input.jobsOf the jobs of a run, as lines "conclusion<TAB>name"
 * @param {(base: string) => string[]} input.changed the paths that differ between that commit and this one
 * @param {number} [input.maxChecks] how many runs are asked for their jobs at most
 * @returns {{ code: boolean, website: boolean, reason: string, base?: string }}
 */
export function decide({ event, runs, distance, jobsOf, changed, maxChecks = 30 }) {
  if (event === 'workflow_dispatch') return { code: true, website: true, reason: 'A run started by hand tests everything' };
  if (event !== 'push' && event !== 'pull_request') return { code: true, website: true, reason: `Event "${event}": everything is tested` };
  try {
    const seen = new Set();
    const candidates = [];
    for (const run of runs()) {
      // A run for a pull request tested a merge commit, and the weekly run only audits.
      if (run.event !== 'push' && run.event !== 'workflow_dispatch') continue;
      if (seen.has(run.headSha)) continue;
      seen.add(run.headSha);
      const far = distance(run.headSha);
      if (far !== undefined) candidates.push({ ...run, far });
    }
    candidates.sort((a, b) => a.far - b.far);
    const base = candidates.slice(0, maxChecks).find((run) => fullRunProblems(jobsOf(run.databaseId)).length === 0);
    if (base === undefined) {
      return { code: true, website: true, reason: 'No earlier commit with a full CI run that passed was found' };
    }
    const answer = classify(changed(base.headSha));
    return { ...answer, reason: `${answer.reason}, compared with ${base.headSha.slice(0, 12)} (CI run ${base.databaseId})`, base: base.headSha };
  } catch (error) {
    return { code: true, website: true, reason: `Could not find out what changed (${String(error?.message ?? error).split('\n')[0]})` };
  }
}

/**
 * A text for the log and the summary of a run: one line, with no control character, no tag and no
 * backtick.
 * @param {string} text
 */
export function printable(text) {
  return text.replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}`<>]/gu, '?');
}

function main() {
  const out = ({ code, website, reason: raw }) => {
    // The reason may name changed files, and a file name may hold any character, a line break included.
    // Printed as it is, a line of it that starts with "::" would be read by the runner as a command, and
    // the summary would show it as HTML. The two answers below never contain a file name.
    const reason = printable(raw);
    const lines = `code=${code}\nwebsite=${website}\n`;
    console.log(reason);
    process.stdout.write(lines);
    if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, lines);
    if (process.env.GITHUB_STEP_SUMMARY) {
      const what = code ? 'Every job runs.' : 'The builds and the tests on real systems are skipped.';
      appendFileSync(process.env.GITHUB_STEP_SUMMARY, `${what} ${reason}.\n`);
    }
  };
  const args = process.argv.slice(2);
  if (args.length === 1 && args[0] === '--paths') {
    out(classify(readFileSync(0, 'utf8').split('\n').filter((line) => line !== '')));
    return;
  }
  if (args.length !== 0) {
    console.error('usage: ci-changes.mjs [--paths]');
    process.exit(2);
  }
  const run = (program, list) => execFileSync(program, list, { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, stdio: ['ignore', 'pipe', 'pipe'] });
  const repository = process.env.GITHUB_REPOSITORY;
  out(
    decide({
      event: process.env.GITHUB_EVENT_NAME ?? '',
      runs: () => JSON.parse(run('gh', ['run', 'list', '--repo', repository, '--workflow', 'ci.yml', '--status', 'success', '--limit', '100', '--json', 'databaseId,headSha,event'])),
      distance: (sha) => {
        if (!/^[0-9a-f]{40}$/.test(sha)) return undefined;
        try {
          run('git', ['merge-base', '--is-ancestor', sha, 'HEAD']);
        } catch {
          return undefined;
        }
        return Number(run('git', ['rev-list', '--count', `${sha}..HEAD`]).trim());
      },
      jobsOf: (id) => run('gh', ['api', '--paginate', `repos/${repository}/actions/runs/${id}/jobs?per_page=100`, '--jq', '.jobs[] | "\\(.conclusion)\\t\\(.name)"']),
      changed: (base) => run('git', ['diff', '--name-only', '-z', '--no-renames', base, 'HEAD']).split('\0').filter((path) => path !== ''),
    }),
  );
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main();
