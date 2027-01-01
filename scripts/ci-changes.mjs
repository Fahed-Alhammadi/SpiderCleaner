#!/usr/bin/env node
// Says whether a CI run must build and test, or whether only texts, the website or pictures changed:
//   node scripts/ci-changes.mjs            in the job "changes" of .github/workflows/ci.yml
//   node scripts/ci-changes.mjs --paths    reads paths from standard input, one per line, and prints the
//                                          answer for that list (to try the rule by hand)
//   node scripts/ci-changes.mjs --tested N in the gate of .github/workflows/release.yml, for the tagged commit,
//                                          whose first run of CI on main has the number N. Ends with 0 when an
//                                          earlier full run tested exactly this code, and with 1 when not, or
//                                          when that is not certain.
// Without an option it writes one line to the file GITHUB_OUTPUT names:
//   code=true|false      true: every job runs. false: the builds and the tests on real systems are skipped,
//                        because only texts changed or because a pull request already passed with this code.
// The website is not CI's business: a push that changes nothing but Website/ starts no CI run at all, and the
// workflow Website (pages.yml) tests, measures and publishes it. In a mixed push its files count as texts.
//
// The rule. It compares the commit of this run with the nearest earlier commit for which CI ran in full
// and passed (scripts/ci-full-run.mjs: every job, none skipped). Only when every path that differs is a
// text does it answer code=false. So a push of texts on top of code that was never tested, or whose run
// failed or was cancelled, still tests that code. Whenever the answer is not certain, it is code=true:
// no such earlier commit among the last runs, a question to GitHub or git that failed, an empty list.
// A run by hand (workflow_dispatch) always answers code=true.
//
// After a merge. When code did change, a second question is asked (provenByPullRequest below): did a pull
// request already pass with exactly this code? Then it is not tested a second time on main. "This code" is
// every path that is not a text, so a text or a page that reached main in between changes nothing.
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
 * @returns {{ code: boolean, reason: string }}
 */
export function classify(paths) {
  if (paths.length === 0) return { code: true, reason: 'No changed path was found, so nothing is taken for granted' };
  const code = paths.filter((path) => !isText(path));
  if (code.length > 0) {
    const more = code.length > 5 ? ` and ${code.length - 5} more` : '';
    return { code: true, reason: `Code changed: ${code.slice(0, 5).join(', ')}${more}` };
  }
  return { code: false, reason: `Only texts, pages or pictures changed (${paths.length} files)` };
}

/**
 * The run of a pull request that already tested the code of HEAD, or undefined. All of this must hold:
 * 1. The commit of the pull request and HEAD differ in nothing but texts.
 * 2. No commit that main gained beside the pull request, before it was merged, touched code. GitHub tests a
 *    pull request merged into the main of that moment, so such code may have been in the test and be gone
 *    now. Every commit is looked at: a change that was taken back counts.
 * 3. Every job of that run ran and passed, none skipped.
 * 4. That run is older than this one. A later one was tested merged into a later main, which may hold code
 *    that HEAD lacks. It matters when an old run is started again: a run keeps its number then.
 * A commit that cannot be had (its branch was deleted and GitHub does not hand it out) proves nothing.
 *
 * "Before it was merged" is read from the history: the newest commit on the line of main that changed code
 * is the merge (or the squashed commit), and what lies before it is what main was. A pull request merged by
 * "Rebase" with several commits of code is therefore not recognised, and its code is tested again.
 * @param {object} input
 * @param {(...args: string[]) => string} input.git runs git in the repository and returns what it printed
 * @param {() => { databaseId: number, headSha: string, number: number }[]} input.runs the last runs of CI
 *   for a pull request that ended as a success, newest first
 * @param {(run: number) => string} input.jobsOf the jobs of a run, as lines "conclusion<TAB>name"
 * @param {number} input.runNumber the number of this run. GitHub counts the runs of a workflow upwards
 * @returns {{ databaseId: number, headSha: string } | undefined}
 */
export function provenByPullRequest({ git, runs, jobsOf, runNumber }) {
  const lines = (...args) => git(...args).split('\n').filter((line) => line !== '');
  const onlyTexts = (from, to) => git('diff', '--name-only', '-z', '--no-renames', from, to).split('\0').every((path) => path === '' || isText(path));
  const touchesCode = (commit) => !onlyTexts(`${commit}^1`, commit);

  const landed = lines('rev-list', '--first-parent', '--max-count=200', 'HEAD').find(touchesCode);
  if (landed === undefined) return undefined;
  return runs().find(({ databaseId, headSha, number }) => {
    if (!(number < runNumber)) return false;
    if (!/^[0-9a-f]{40}$/.test(headSha)) return false;
    try {
      try {
        git('cat-file', '-e', `${headSha}^{commit}`);
      } catch {
        git('fetch', '--quiet', '--no-tags', 'origin', headSha);
      }
      return (
        onlyTexts(headSha, 'HEAD') &&
        !lines('rev-list', `${landed}^1`, `^${headSha}`).some(touchesCode) &&
        fullRunProblems(jobsOf(databaseId)).length === 0
      );
    } catch {
      return false;
    }
  });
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
 * @param {() => { databaseId: number, headSha: string } | undefined} [input.proven] the run of a pull
 *   request that already tested this code; asked only when code changed
 * @param {number} [input.maxChecks] how many runs are asked for their jobs at most
 * @returns {{ code: boolean, reason: string, base?: string }}
 */
export function decide({ event, runs, distance, jobsOf, changed, proven = () => undefined, maxChecks = 30 }) {
  if (event === 'workflow_dispatch') return { code: true, reason: 'A run started by hand tests everything' };
  if (event !== 'push' && event !== 'pull_request') return { code: true, reason: `Event "${event}": everything is tested` };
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
    let answer = { code: true, reason: 'No earlier commit with a full CI run that passed was found' };
    if (base !== undefined) {
      const { code, reason } = classify(changed(base.headSha));
      answer = { code, reason: `${reason}, compared with ${base.headSha.slice(0, 12)} (CI run ${base.databaseId})`, base: base.headSha };
    }
    if (!answer.code) return answer;
    const proof = proven();
    if (proof === undefined) return answer;
    return { code: false, reason: `A pull request already passed with exactly this code: ${proof.headSha.slice(0, 12)} (CI run ${proof.databaseId})` };
  } catch (error) {
    return { code: true, reason: `Could not find out what changed (${String(error?.message ?? error).split('\n')[0]})` };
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
  const args = process.argv.slice(2);
  const tested = args[0] === '--tested';
  const out = ({ code, reason: raw }) => {
    // The reason may name changed files, and a file name may hold any character, a line break included.
    // Printed as it is, a line of it that starts with "::" would be read by the runner as a command, and
    // the summary would show it as HTML. The answer below never contains a file name.
    const reason = printable(raw);
    const lines = `code=${code}\n`;
    console.log(reason);
    if (tested) {
      process.exitCode = code ? 1 : 0;
      return;
    }
    process.stdout.write(lines);
    if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, lines);
    if (process.env.GITHUB_STEP_SUMMARY) {
      const what = code ? 'Every job runs.' : 'The builds and the tests on real systems are skipped.';
      appendFileSync(process.env.GITHUB_STEP_SUMMARY, `${what} ${reason}.\n`);
    }
  };
  if (args.length === 1 && args[0] === '--paths') {
    out(classify(readFileSync(0, 'utf8').split('\n').filter((line) => line !== '')));
    return;
  }
  if (tested ? args.length !== 2 || !/^[1-9][0-9]*$/.test(args[1]) : args.length !== 0) {
    console.error('usage: ci-changes.mjs [--paths | --tested RUN_NUMBER]');
    process.exit(2);
  }
  const run = (program, list) => execFileSync(program, list, { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, stdio: ['ignore', 'pipe', 'pipe'] });
  const repository = process.env.GITHUB_REPOSITORY;
  const jobsOf = (id) => run('gh', ['api', '--paginate', `repos/${repository}/actions/runs/${id}/jobs?per_page=100`, '--jq', '.jobs[] | "\\(.conclusion)\\t\\(.name)"']);
  out(
    decide({
      // The gate asks what the run of the tagged commit asked after its push. The event there is the tag.
      event: tested ? 'push' : (process.env.GITHUB_EVENT_NAME ?? ''),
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
      jobsOf,
      changed: (base) => run('git', ['diff', '--name-only', '-z', '--no-renames', base, 'HEAD']).split('\0').filter((path) => path !== ''),
      proven: () =>
        provenByPullRequest({
          git: (...list) => run('git', list),
          runs: () => JSON.parse(run('gh', ['run', 'list', '--repo', repository, '--workflow', 'ci.yml', '--event', 'pull_request', '--status', 'success', '--limit', '30', '--json', 'databaseId,headSha,number'])),
          jobsOf,
          runNumber: Number(tested ? args[1] : process.env.GITHUB_RUN_NUMBER),
        }),
    }),
  );
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main();
