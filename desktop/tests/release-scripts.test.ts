// @vitest-environment node
// The scripts of the release workflow: scripts/latest-json.mjs (the update list), scripts/verify-update.mjs
// (the check the app's updater will do, done before a release is shown) and scripts/release-version.mjs
// (tag, Cargo.toml and package.json must agree). Signatures are made here with a throwaway key.
import { createHash, generateKeyPairSync, randomBytes, sign, type KeyObject } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { existsSync, readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { describe, expect, it } from 'vitest'

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..')
const script = (name: string) => pathToFileURL(join(ROOT, 'scripts', name)).href

type Manifest = { version: string; notes: string; pub_date: string; platforms: Record<string, { signature: string; url: string }> }
type LatestJson = {
  BASE_URL: string
  platformKeys(): string[]
  changelogNotes(changelog: string, version: string): string | undefined
  buildLatestJson(input: { files: string[]; readSig: (name: string) => string; version: string; notes?: string; pubDate: Date }): Manifest
}
type VerifyUpdate = {
  verifyUpdateSignature(data: Buffer, signature: string, publicKey: string): { trustedComment: string; version?: string }
  checkLatestJson(input: { manifest: unknown; version: string; publicKey: string; files: string[]; read: (name: string) => Buffer }): string[]
}
type ReleaseVersion = {
  workspaceVersion(cargoToml: string): string | undefined
  lockedVersion(cargoLock: string, name: string): string | undefined
  checkRelease(input: { [key: string]: string | undefined | { path: string; text: string }[] }): { version?: string; problems: string[] }
  repositoryProblems(tauriConf: string, repository: string, scripts?: string): string[]
  linksPublished(aboutRs: string): boolean
  NOT_RELEASED_WORDS: string[]
  notReleased(text: string, how?: { markdown?: boolean }): { line: number; words: string }[]
  publicPages(root: string): { path: string; text: string }[]
}
type Notices = {
  NOTICES: string
  WIDTH: number
  LINES_NOTE: string
  CHECK_HELP: string
  ABOUT_LICENSE_ROW: string
  wrap(line: string, indent?: string): string[]
  clean(text: string): string
  linkedCrates(metadata: unknown): { name: string; version: string; license: string; repository: string; dir: string }[]
  runtimePackages(lock: unknown): { name: string; version: string; license: string; path: string }[]
  render(input: { crates: unknown[]; npm: unknown[] }): string
}
const notices = async () => (await import(script('third-party-notices.mjs'))) as Notices
const latestJson = async () => (await import(script('latest-json.mjs'))) as LatestJson
const verifyUpdate = async () => (await import(script('verify-update.mjs'))) as VerifyUpdate
const releaseVersion = async () => (await import(script('release-version.mjs'))) as ReleaseVersion

const b64 = (text: string) => Buffer.from(text).toString('base64')

/** A throwaway minisign key in Tauri's form, and a signer that writes what `tauri signer sign` writes. */
function throwawayKey() {
  const { privateKey, publicKey } = generateKeyPairSync('ed25519')
  const pk = Buffer.from(publicKey.export({ format: 'jwk' }).x!, 'base64url')
  const keyId = randomBytes(8)
  const tauriPublicKey = b64(`untrusted comment: minisign public key: TEST\n${Buffer.concat([Buffer.from('Ed'), keyId, pk]).toString('base64')}\n`)
  return { privateKey, keyId, tauriPublicKey }
}

function signFile(
  key: { privateKey: KeyObject; keyId: Buffer },
  data: Buffer,
  trustedComment: string,
  { legacy = false, tamperComment }: { legacy?: boolean; tamperComment?: string } = {},
) {
  const sig = sign(null, legacy ? data : createHash('blake2b512').update(data).digest(), key.privateKey)
  const global = sign(null, Buffer.concat([sig, Buffer.from(trustedComment)]), key.privateKey)
  const line = Buffer.concat([Buffer.from(legacy ? 'Ed' : 'ED'), key.keyId, sig]).toString('base64')
  return b64(
    `untrusted comment: signature from tauri secret key\n${line}\ntrusted comment: ${tamperComment ?? trustedComment}\n${global.toString('base64')}\n`,
  )
}

const V = '0.1.0'
const NAMES = [
  `SpiderCleaner_${V}_x64-setup.exe`,
  `SpiderCleaner_${V}_amd64.AppImage`,
  `SpiderCleaner_${V}_amd64.deb`,
  `SpiderCleaner_${V}_universal.app.tar.gz`,
]
const KEYS = [
  'windows-x86_64',
  'windows-x86_64-nsis',
  'linux-x86_64',
  'linux-x86_64-appimage',
  'linux-x86_64-deb',
  'darwin-aarch64',
  'darwin-x86_64',
  'darwin-aarch64-app',
  'darwin-x86_64-app',
]

/** A release folder in memory: four packages, signed for `signedVersion` by `key`. */
function release(key: ReturnType<typeof throwawayKey>, signedVersion: string | null = V) {
  const content = new Map<string, Buffer>()
  for (const name of NAMES) {
    const data = randomBytes(300)
    content.set(name, data)
    const comment = `timestamp:1798100000\tfile:${name}${signedVersion === null ? '' : `\tversion:${signedVersion}`}`
    content.set(`${name}.sig`, Buffer.from(signFile(key, data, comment)))
  }
  return content
}

async function manifestOf(content: Map<string, Buffer>, version = V) {
  const { buildLatestJson } = await latestJson()
  return buildLatestJson({
    files: [...content.keys()],
    readSig: (name) => content.get(name)!.toString('utf8'),
    version,
    notes: 'Notes.',
    pubDate: new Date('2026-12-25T10:00:00.123Z'),
  })
}

describe('latest-json', () => {
  it('writes every key the updater can ask for, each with its own package', async () => {
    const { platformKeys, BASE_URL } = await latestJson()
    const content = release(throwawayKey())
    const manifest = await manifestOf(content)
    expect(platformKeys().sort()).toEqual([...KEYS].sort())
    expect(Object.keys(manifest.platforms).sort()).toEqual([...KEYS].sort())
    expect(manifest.version).toBe(V)
    expect(manifest.pub_date).toBe('2026-12-25T10:00:00Z')
    const file = (key: string) => manifest.platforms[key]!.url.replace(`${BASE_URL}/v${V}/`, '')
    expect(file('windows-x86_64')).toBe(NAMES[0])
    expect(file('windows-x86_64-nsis')).toBe(NAMES[0])
    // The plain Linux key is the AppImage. A .deb install asks for its own key first and gets the .deb.
    expect(file('linux-x86_64')).toBe(NAMES[1])
    expect(file('linux-x86_64-appimage')).toBe(NAMES[1])
    expect(file('linux-x86_64-deb')).toBe(NAMES[2])
    for (const key of KEYS.filter((k) => k.startsWith('darwin'))) expect(file(key)).toBe(NAMES[3])
    expect(BASE_URL).toBe('https://github.com/Fahed-Alhammadi/SpiderCleaner/releases/download')
    for (const { url } of Object.values(manifest.platforms)) expect(url).not.toContain('api.github.com')
  })

  it('writes nothing when a package or a signature is missing, doubled or empty', async () => {
    const key = throwawayKey()
    for (const name of NAMES) {
      const noPackage = release(key)
      noPackage.delete(name)
      await expect(manifestOf(noPackage)).rejects.toThrow(/latest\.json not written/)
      const noSig = release(key)
      noSig.delete(`${name}.sig`)
      await expect(manifestOf(noSig)).rejects.toThrow(/no updater signature/)
      const emptySig = release(key)
      emptySig.set(`${name}.sig`, Buffer.from(' \n'))
      await expect(manifestOf(emptySig)).rejects.toThrow(/is empty/)
    }
    // Packages of another version do not count.
    await expect(manifestOf(release(key), '0.1.1')).rejects.toThrow(/latest\.json not written/)
    await expect(manifestOf(release(key), 'v0.1.0')).rejects.toThrow(/Not a release version/)
  })

  it('takes the notes of one version out of the changelog', async () => {
    const { changelogNotes } = await latestJson()
    const changelog = '# Changelog\n\n## Unreleased\n\n## 0.1.1 (2027-01-10)\n\n**Second.**\n\n## 0.1.0 (2026-12-30)\n\n**First.**\n\n- One\n'
    expect(changelogNotes(changelog, '0.1.0')).toBe('**First.**\n\n- One')
    expect(changelogNotes(changelog, '0.1.1')).toBe('**Second.**')
    expect(changelogNotes(changelog, '0.1')).toBeUndefined()
    expect(changelogNotes(changelog, '0.2.0')).toBeUndefined()
  })
})

describe('verify-update', () => {
  it('accepts a file signed by the key, in both forms of minisign, and says which version was signed', async () => {
    const { verifyUpdateSignature } = await verifyUpdate()
    const key = throwawayKey()
    const data = randomBytes(5000)
    const comment = 'timestamp:1798100000\tfile:a.deb\tversion:0.1.0'
    expect(verifyUpdateSignature(data, signFile(key, data, comment), key.tauriPublicKey)).toEqual({ trustedComment: comment, version: '0.1.0' })
    expect(verifyUpdateSignature(data, signFile(key, data, comment, { legacy: true }), key.tauriPublicKey).version).toBe('0.1.0')
    expect(verifyUpdateSignature(data, signFile(key, data, 'timestamp:1\tfile:a.deb'), key.tauriPublicKey).version).toBeUndefined()
  })

  it('refuses a changed file, another key, a changed comment and a broken signature', async () => {
    const { verifyUpdateSignature } = await verifyUpdate()
    const key = throwawayKey()
    const data = randomBytes(5000)
    const comment = 'timestamp:1798100000\tfile:a.deb\tversion:0.1.0'
    const good = signFile(key, data, comment)

    const changed = Buffer.from(data)
    changed[100]! ^= 1
    expect(() => verifyUpdateSignature(changed, good, key.tauriPublicKey)).toThrow(/does not fit the file/)

    // Another key with another id, and another key that claims the same id.
    expect(() => verifyUpdateSignature(data, good, throwawayKey().tauriPublicKey)).toThrow(/another key/)
    const sameId = { ...throwawayKey(), keyId: key.keyId }
    expect(() => verifyUpdateSignature(data, signFile(sameId, data, comment), key.tauriPublicKey)).toThrow(/does not fit the file/)

    // The version in the comment is covered by the second signature.
    const forged = signFile(key, data, comment, { tamperComment: comment.replace('0.1.0', '9.9.9') })
    expect(() => verifyUpdateSignature(data, forged, key.tauriPublicKey)).toThrow(/trusted comment was changed/)

    expect(() => verifyUpdateSignature(data, 'not base64 !', key.tauriPublicKey)).toThrow(/not base64/)
    expect(() => verifyUpdateSignature(data, b64('untrusted comment: x\nAAAA\n'), key.tauriPublicKey)).toThrow()
    expect(() => verifyUpdateSignature(data, good, 'AAAA')).toThrow()
  })

  it('passes a complete release and names what is wrong with a bad one', async () => {
    const { checkLatestJson } = await verifyUpdate()
    const key = throwawayKey()
    const content = release(key)
    const manifest = await manifestOf(content)
    const check = (m: unknown, c = content, publicKey = key.tauriPublicKey, version = V) =>
      checkLatestJson({ manifest: m, version, publicKey, files: [...c.keys()], read: (name) => c.get(name)! })
    expect(check(manifest)).toEqual([])

    // The key that is in the app is not the one that signed: every key fails.
    expect(check(manifest, content, throwawayKey().tauriPublicKey)).toHaveLength(KEYS.length)

    // A package that was changed after signing.
    const swapped = new Map(content)
    swapped.set(NAMES[2]!, randomBytes(300))
    expect(check(manifest, swapped)).toEqual([`linux-x86_64-deb: ${NAMES[2]}: the signature does not fit the file`])

    // Signed for another version, or for none: the app has requireSignedVersion on.
    const other = release(key, '0.0.9')
    expect(check(await manifestOf(other), other).every((p) => p.includes('the signature is for version 0.0.9'))).toBe(true)
    expect(check(await manifestOf(other), other)).toHaveLength(KEYS.length)
    const none = release(key, null)
    expect(check(await manifestOf(none), none).every((p) => p.includes('names no version'))).toBe(true)

    const clone = () => structuredClone(manifest)
    const missing = clone()
    delete missing.platforms['darwin-x86_64']
    expect(check(missing)).toEqual(['darwin-x86_64: missing'])
    const extra = clone()
    extra.platforms['windows-aarch64'] = extra.platforms['windows-x86_64']!
    expect(check(extra)).toEqual(['windows-aarch64: a key this project does not build'])
    const elsewhere = clone()
    elsewhere.platforms['linux-x86_64']!.url = `https://example.com/${NAMES[1]}`
    expect(check(elsewhere)[0]).toMatch(/^linux-x86_64: the address is not below /)
    // The .deb key must never hand out the AppImage: dpkg could not install it.
    const crossed = clone()
    crossed.platforms['linux-x86_64-deb'] = crossed.platforms['linux-x86_64']!
    expect(check(crossed)[0]).toMatch(/^linux-x86_64-deb: .* is not the package for this key$/)
    const version = clone()
    version.version = '0.1.1'
    expect(check(version)).toContain('latest.json says version 0.1.1, expected 0.1.0')
    const gone = new Map(content)
    gone.delete(NAMES[0]!)
    expect(check(manifest, gone)).toEqual([
      `windows-x86_64: ${NAMES[0]} is not in the folder`,
      `windows-x86_64-nsis: ${NAMES[0]} is not in the folder`,
    ])
  })
})

describe('release-version', () => {
  const cargoToml = '[workspace]\nmembers = []\n\n[workspace.package]\nversion = "0.1.0"\nedition = "2024"\n\n[workspace.dependencies]\nx = { version = "9.9.9" }\n'
  const cargoLock = '[[package]]\nname = "spidercleaner"\nversion = "0.1.0"\n\n[[package]]\nname = "spidercleaner-core"\nversion = "0.1.0"\n'
  const pkg = (v: string) => JSON.stringify({ name: 'spidercleaner', version: v })
  const lock = (v: string) => JSON.stringify({ name: 'spidercleaner', version: v, packages: { '': { version: v } } })
  const changelog = '# Changelog\n\n## Unreleased\n\n## 0.1.0 (2026-12-30)\n\n**First release.**\n'
  const base = { cargoToml, cargoLock, packageJson: pkg('0.1.0'), packageLock: lock('0.1.0'), tauriConf: '{}', changelog }
  // What only a tag asks for: the About links switched on and the third-party notices in the tree.
  const ready = { aboutRs: '/// doc\npub const REPOSITORY_PUBLISHED: bool = true;\n', notices: 'Third-party notices for SpiderCleaner\n\nx\n' }
  const feed = (repository: string) =>
    JSON.stringify({ plugins: { updater: { endpoints: [`https://github.com/${repository}/releases/latest/download/latest.json`] } } })

  it('reads the version the app is built with', async () => {
    const { workspaceVersion, lockedVersion } = await releaseVersion()
    expect(workspaceVersion(cargoToml)).toBe('0.1.0')
    expect(workspaceVersion('[package]\nversion = "1.0.0"\n')).toBeUndefined()
    expect(lockedVersion(cargoLock, 'spidercleaner')).toBe('0.1.0')
    expect(lockedVersion(cargoLock, 'spider')).toBeUndefined()
  })

  it('passes when everything agrees, with and without a tag', async () => {
    const { checkRelease } = await releaseVersion()
    expect(checkRelease(base)).toEqual({ version: '0.1.0', problems: [] })
    expect(checkRelease({ ...base, ...ready, tag: 'v0.1.0' })).toEqual({ version: '0.1.0', problems: [] })
    expect(checkRelease({ ...base, tauriConf: '{"version":"0.1.0"}' }).problems).toEqual([])
  })

  it('stops a release whose numbers differ', async () => {
    const { checkRelease } = await releaseVersion()
    expect(checkRelease({ ...base, ...ready, tag: 'v0.1.1' }).problems).toEqual(['the tag is v0.1.1, the sources are version 0.1.0 (expected tag v0.1.0)'])
    expect(checkRelease({ ...base, ...ready, tag: '0.1.0' }).problems).toHaveLength(1)
    expect(checkRelease({ ...base, packageJson: pkg('0.1.1') }).problems).toEqual(['desktop/package.json says 0.1.1, Cargo.toml says 0.1.0'])
    expect(checkRelease({ ...base, packageLock: lock('0.0.9') }).problems).toHaveLength(2)
    expect(checkRelease({ ...base, cargoLock: cargoLock.replace('"0.1.0"', '"0.0.9"') }).problems).toHaveLength(1)
    expect(checkRelease({ ...base, tauriConf: '{"version":"2.0.0"}' }).problems).toHaveLength(1)
    // A heading without text is not a changelog entry.
    expect(checkRelease({ ...base, ...ready, tag: 'v0.1.0', changelog: '## 0.1.0 (2026-12-30)\n\n## 0.0.1\n\nx\n' }).problems).toHaveLength(1)
  })

  it('stops a tag while About has no links or the third-party notices are missing', async () => {
    const { checkRelease, linksPublished } = await releaseVersion()
    const off = 'pub const REPOSITORY_PUBLISHED: bool = false;\n'
    expect(linksPublished(off)).toBe(false)
    expect(linksPublished(ready.aboutRs)).toBe(true)
    // Only the declaration counts, not a line that mentions it.
    expect(linksPublished('// pub const REPOSITORY_PUBLISHED: bool = true;\n' + off)).toBe(false)
    expect(checkRelease({ ...base, ...ready, aboutRs: off, tag: 'v0.1.0' }).problems).toEqual([
      'desktop/src-tauri/src/about.rs still has REPOSITORY_PUBLISHED = false: About would show no links',
    ])
    expect(checkRelease({ ...base, ...ready, notices: undefined, tag: 'v0.1.0' }).problems).toEqual([
      'desktop/src-tauri/THIRD-PARTY-NOTICES.txt is missing: run scripts/third-party-notices.mjs',
    ])
    expect(checkRelease({ ...base, ...ready, notices: '', tag: 'v0.1.0' }).problems).toHaveLength(1)
    expect(checkRelease({ ...base, tag: 'v0.1.0' }).problems).toHaveLength(2)
    // Without a tag (a dry run, a test) neither is asked for.
    expect(checkRelease({ ...base, aboutRs: off }).problems).toEqual([])
  })

  it('finds a page that still says there is no release, and stops a tag for it', async () => {
    const { notReleased, checkRelease, NOT_RELEASED_WORDS } = await releaseVersion()
    expect(NOT_RELEASED_WORDS).toEqual(['nothing is released', 'not released', 'no release exists', 'no download'])
    expect(notReleased('# App\n\nIn development, not released yet.\n')).toEqual([{ line: 3, words: 'not released' }])
    // Across a line break, in a quoted block, in the address of a badge, and in any letter case.
    expect(notReleased('> **Status:** nothing is\n> released, and there is no\n> download.\n')).toEqual([
      { line: 1, words: 'nothing is released' },
      { line: 2, words: 'no download' },
    ])
    expect(notReleased('<img src="https://example.com/badge/x-not%20released-111">')).toEqual([{ line: 1, words: 'not%20released' }])
    expect(notReleased('<p>No release exists yet.</p>\n<span>No download</span>')).toHaveLength(2)
    // A released page, and words that only look alike.
    expect(notReleased('Download the installer from the release page. It was released on Monday.\nNo downloads are counted.')).toEqual([])
    expect(notReleased('Released. Every download is signed.')).toEqual([])
    // In Markdown a code span and a code block are a mention: the checklist names the words that way.
    const mention = 'The check looks for `not released` and\n\n```bash\ngrep "nothing is released"\n```\n\nIt is not released.\n'
    expect(notReleased(mention, { markdown: true })).toEqual([{ line: 7, words: 'not released' }])
    expect(notReleased(mention)).toHaveLength(3)

    const pages = [
      { path: 'README.md', text: 'Nothing is released.\n' },
      { path: 'Website/index.html', text: '<p>ok</p>\n<p>There is no download yet.</p>\n' },
      { path: 'docs/fine.md', text: 'Install it.\n' },
    ]
    expect(checkRelease({ ...base, ...ready, pages, tag: 'v0.1.0' }).problems).toEqual([
      'README.md:1 still says "Nothing is released": with this tag a release exists',
      'Website/index.html:2 still says "no download": with this tag a release exists',
    ])
    expect(checkRelease({ ...base, ...ready, pages: [pages[2]!], tag: 'v0.1.0' }).problems).toEqual([])
    // Without a tag (a dry run, a test) the pages are not asked.
    expect(checkRelease({ ...base, pages }).problems).toEqual([])
  })

  it('names in the checklist every file that says there is no release today', async () => {
    const { notReleased, publicPages } = await releaseVersion()
    const pages = publicPages(ROOT)
    // Private notes, build output and other people's packages are no pages of the repository.
    for (const { path } of pages) expect(path).not.toMatch(/(^|\/)(CLAUDE\.md|node_modules|target|Keys|_vm)(\/|$)/)
    expect(pages.map((p) => p.path)).toEqual(expect.arrayContaining(['README.md', 'docs/releasing.md', 'Website/index.html']))
    const saying = pages.filter(({ path, text }) => notReleased(text, { markdown: path.endsWith('.md') }).length > 0).map((p) => p.path)
    // The item of docs/releasing.md that lists them, up to the next item. After the first release no file
    // says it any more and this holds for an empty list.
    const checklist = readFileSync(join(ROOT, 'docs', 'releasing.md'), 'utf8')
    const item = /- \[.\] \*\*The pages that say there is no release yet\.\*\*[^]*?(?=\n- \[)/.exec(checklist)?.[0] ?? ''
    expect(item).toContain('node scripts/release-version.mjs --tag')
    for (const path of saying) {
      if (path === 'docs/releasing.md') expect(item).toContain('this page')
      else expect(item, path).toContain(`\`${path}\``)
    }
  })

  it('finds no such page in the sources, and the About links switched on, now that a release exists', async () => {
    const { notReleased, publicPages, linksPublished } = await releaseVersion()
    const saying = publicPages(ROOT).flatMap(({ path, text }) => notReleased(text, { markdown: path.endsWith('.md') }).map(({ line, words }) => `${path}:${line} ${words}`))
    expect(saying).toEqual([])
    expect(linksPublished(readFileSync(join(ROOT, 'desktop', 'src-tauri', 'src', 'about.rs'), 'utf8'))).toBe(true)
    // The changelog has the entry of the first release, below a part for what comes next.
    const changelog = readFileSync(join(ROOT, 'CHANGELOG.md'), 'utf8')
    const parts = [...changelog.matchAll(/^## (.+)$/gm)].map((m) => m[1])
    expect(parts[0]).toBe('Unreleased')
    expect(parts).toContain('0.1.0 (2026-12-25)')
    const { changelogNotes } = await latestJson()
    expect(changelogNotes(changelog, '0.1.0')).toMatch(/^\*\*The first version: /)
    expect(changelog).not.toMatch(/This text is prepared/)
  })

  it('stops a release from a repository the app would not ask for updates', async () => {
    const { checkRelease, repositoryProblems } = await releaseVersion()
    const here = 'https://github.com/Fahed-Alhammadi/SpiderCleaner'
    expect(repositoryProblems(feed('Fahed-Alhammadi/SpiderCleaner'), 'Fahed-Alhammadi/SpiderCleaner', here)).toEqual([])
    // GitHub ignores letter case in an owner and a name.
    expect(repositoryProblems(feed('Fahed-Alhammadi/SpiderCleaner'), 'fahed-alhammadi/spidercleaner', here)).toEqual([])
    for (const other of ['Fahed-Alhammadi/spider-cleaner', 'someone-else/SpiderCleaner', 'Fahed-Alhammadi/SpiderCleaner2']) {
      const problems = repositoryProblems(feed('Fahed-Alhammadi/SpiderCleaner'), other, here)
      expect(problems, other).toHaveLength(2)
      expect(problems[0]).toContain('the app asks')
      expect(problems[1]).toContain('scripts/latest-json.mjs')
    }
    // An address that is not the file the app reads, more than one address, and none at all.
    expect(repositoryProblems(JSON.stringify({ plugins: { updater: { endpoints: [`${here}/releases/download/v1/latest.json`] } } }), 'Fahed-Alhammadi/SpiderCleaner', here)).toHaveLength(1)
    expect(repositoryProblems(JSON.stringify({ plugins: { updater: { endpoints: [`${here}/releases/latest/download/latest.json`, 'https://example.com/latest.json'] } } }), 'Fahed-Alhammadi/SpiderCleaner', here)).toHaveLength(1)
    expect(repositoryProblems('{}', 'Fahed-Alhammadi/SpiderCleaner', here)).toHaveLength(1)
    expect(repositoryProblems(feed('a/b'), 'not a repository', here)).toEqual(['"not a repository" is not OWNER/NAME'])
    expect(checkRelease({ ...base, tauriConf: feed('Fahed-Alhammadi/SpiderCleaner'), repository: 'Fahed-Alhammadi/SpiderCleaner' }).problems).toEqual([])
    expect(checkRelease({ ...base, tauriConf: feed('Fahed-Alhammadi/SpiderCleaner'), repository: 'fork/SpiderCleaner' }).problems).toHaveLength(2)
  })

  it('agrees for the sources as they are', async () => {
    const { checkRelease } = await releaseVersion()
    const read = (...p: string[]) => readFileSync(join(ROOT, ...p), 'utf8')
    const { version, problems } = checkRelease({
      cargoToml: read('Cargo.toml'),
      cargoLock: read('Cargo.lock'),
      packageJson: read('desktop', 'package.json'),
      packageLock: read('desktop', 'package-lock.json'),
      tauriConf: read('desktop', 'src-tauri', 'tauri.conf.json'),
      changelog: read('CHANGELOG.md'),
      // The repository the app asks is the one the release scripts write.
      repository: 'Fahed-Alhammadi/SpiderCleaner',
    })
    expect(problems).toEqual([])
    expect(version).toMatch(/^\d+\.\d+\.\d+/)
  })
})

describe('third-party-notices', () => {
  it('lists the crates the app links and leaves out what only builds or tests', async () => {
    const { linkedCrates } = await notices()
    const pkg = (name: string, source: string | null = 'registry+https://github.com/rust-lang/crates.io-index') => ({
      id: name,
      name,
      version: '1.0.0',
      source,
      license: 'MIT',
      repository: `https://example.com/${name}`,
      manifest_path: `/registry/${name}-1.0.0/Cargo.toml`,
    })
    const dep = (pkg: string, ...kinds: (string | null)[]) => ({ pkg, dep_kinds: kinds.map((kind) => ({ kind, target: null })) })
    const metadata = {
      packages: [pkg('spidercleaner', null), pkg('spidercleaner-core', null), pkg('linked'), pkg('deep'), pkg('only-build'), pkg('only-dev'), pkg('both'), pkg('unused')],
      resolve: {
        nodes: [
          { id: 'spidercleaner', deps: [dep('spidercleaner-core', null), dep('only-build', 'build'), dep('only-dev', 'dev'), dep('both', 'build', null)] },
          { id: 'spidercleaner-core', deps: [dep('linked', null)] },
          { id: 'linked', deps: [dep('deep', null)] },
          { id: 'only-build', deps: [dep('unused', null)] },
          { id: 'deep', deps: [] },
          { id: 'both', deps: [] },
        ],
      },
    }
    const found = linkedCrates(metadata)
    // Our own crates are not third-party, and the list is sorted.
    expect(found.map((c) => c.name)).toEqual(['both', 'deep', 'linked'])
    expect(found[0]).toMatchObject({ version: '1.0.0', license: 'MIT', dir: '/registry/both-1.0.0' })
    expect(() => linkedCrates({ packages: [], resolve: { nodes: [] } })).toThrow()
  })

  it('lists the npm packages of the interface and leaves out the build tools', async () => {
    const { runtimePackages } = await notices()
    const lock = {
      packages: {
        '': { dependencies: { react: '^19', 'react-dom': '^19' }, devDependencies: { vite: '^8' } },
        'node_modules/react': { version: '19.0.0', license: 'MIT' },
        'node_modules/react-dom': { version: '19.0.0', license: 'MIT', dependencies: { scheduler: '^0.27' }, peerDependencies: { react: '^19' } },
        'node_modules/scheduler': { version: '0.27.0', license: 'MIT' },
        // A second copy of a package below the one that needs it wins over the one at the top.
        'node_modules/react-dom/node_modules/scheduler': { version: '0.26.0' },
        'node_modules/vite': { version: '8.0.0', license: 'MIT', dependencies: { rollup: '^5' } },
        'node_modules/rollup': { version: '5.0.0', license: 'MIT' },
      },
    }
    expect(runtimePackages(lock).map((p) => `${p.name} ${p.version} ${p.license}`)).toEqual(['react 19.0.0 MIT', 'react-dom 19.0.0 MIT', 'scheduler 0.26.0 not named'])
    expect(runtimePackages({})).toEqual([])
  })

  it('writes each license text once and always in the same order', async () => {
    const { render, clean } = await notices()
    expect(clean('\uFEFFMIT  \r\n\r\ntext\t\r\n\r\n')).toBe('MIT\n\ntext')
    const crates = [
      { name: 'a', version: '1.0.0', license: 'MIT', repository: 'https://example.com/a', texts: ['MIT text'] },
      { name: 'b', version: '2.0.0', license: 'MIT OR Apache-2.0', repository: '', texts: ['MIT text', 'Apache text'] },
      { name: 'c', version: '3.0.0', license: 'ISC', repository: '', texts: [] },
    ]
    const npm = [{ name: 'react', version: '19.0.0', license: 'MIT', texts: ['MIT text'] }]
    const text = render({ crates, npm })
    expect(text.startsWith('Third-party notices for SpiderCleaner\n')).toBe(true)
    expect(text).toContain('Rust crates (3)')
    // The address has a line of its own: with it the line would be longer than the block the app shows.
    expect(text).toContain('a 1.0.0  [MIT]\n    https://example.com/a\n')
    expect(text).toContain('npm packages in the interface (1)')
    expect(text).toContain('Carried by: a 1.0.0, b 2.0.0, react 19.0.0')
    expect(text.split('MIT text')).toHaveLength(2)
    // A package without a license file is said to have none.
    expect(text).toMatch(/carry no license file of their own[^]*\nc 3\.0\.0\n/)
    expect(text.indexOf('MIT text')).toBeLessThan(text.indexOf('Apache text'))
    expect(render({ crates: [...crates].reverse(), npm })).not.toBe('')
    expect(render({ crates, npm })).toBe(text)
  })

  it('writes no line the app would have to break a second time, and changes no word of a license', async () => {
    const { render, wrap, WIDTH, LINES_NOTE } = await notices()
    expect(WIDTH).toBe(100)
    const long = `   Redistribution ${'and use in source and binary forms '.repeat(8)}is permitted.`
    const address = `https://example.com/${'x'.repeat(120)}`
    const license = ['Short line', long, '', address].join('\n')
    const many = Array.from({ length: 30 }, (_, i) => ({
      name: `some-crate-${i}`,
      version: '1.0.0',
      license: 'Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT',
      repository: 'https://example.com/a-repository-with-a-long-name/some-crate',
      texts: [license],
    }))
    const text = render({ crates: many, npm: [] })
    for (const line of text.split('\n')) {
      // Only a single word that is longer than a line (an address) stays long.
      if (line.length > WIDTH) expect(line.trim()).not.toContain(' ')
    }
    expect(text).toContain(address)
    expect(text.split('\n').some((line) => line.length > WIDTH)).toBe(true)
    // So the file must not say that no line is longer. It says what is true: broken at spaces, a single
    // long word stays whole.
    const head = text.slice(0, text.indexOf('Rust crates (')).split(/\s+/).join(' ')
    expect(head).not.toMatch(/no line is longer/i)
    expect(head).toContain(LINES_NOTE)
    expect(LINES_NOTE).toContain(`longer than ${WIDTH} characters was broken at a space`)
    expect(LINES_NOTE).toMatch(/single word that is longer than that, such as an address, stays on one line/)
    // The long line was broken at spaces: its words, in order, are all there, and it keeps its indent.
    const start = text.indexOf('   Redistribution')
    const end = text.indexOf('is permitted.', start) + 'is permitted.'.length
    expect(text.slice(start, end).trim().split(/\s+/).join(' ')).toBe(long.trim().split(/\s+/).join(' '))
    expect(text.slice(start, end).split('\n').every((line) => line.startsWith('   ') && line.length <= WIDTH)).toBe(true)
    // The list of the packages that carry a text is broken too, between two packages, with an indent.
    expect(text).toMatch(/\nCarried by: some-crate-0 1\.0\.0, [^\n]{1,90} 1\.0\.0,\n {4}some-crate-\d+ 1\.0\.0,/)
    expect(wrap('short')).toEqual(['short'])
    expect(wrap(`${'a'.repeat(60)} ${'b'.repeat(60)}`, '  ')).toEqual(['a'.repeat(60), `  ${'b'.repeat(60)}`])
  })

  it('names the row of About by the name the window gives it', async () => {
    const { render, ABOUT_LICENSE_ROW } = await notices()
    const { t } = await import('../src/text')
    expect(ABOUT_LICENSE_ROW).toBe(t.about.document.license)
    expect(render({ crates: [], npm: [] })).toContain(`(see "${t.about.document.license}" in About)`)
  })

  it('is in the tree where the app includes it', async () => {
    const { NOTICES } = await notices()
    const text = readFileSync(join(ROOT, NOTICES), 'utf8')
    expect(text.startsWith('Third-party notices for SpiderCleaner\n')).toBe(true)
    // As the script writes it now: the row of About by its name, and no line the app must break again.
    const { t } = await import('../src/text')
    expect(text).toContain(`(see "${t.about.document.license}" in About)`)
    for (const line of text.split('\n')) if (line.length > 100) expect(line.trim()).not.toContain(' ')
    // What the file says about its own lines is true of it: it has a line of more than 100 characters (an
    // address in a license text), so it must not claim that it has none.
    const { LINES_NOTE } = await notices()
    const head = text.slice(0, text.indexOf('Rust crates (')).split(/\s+/).join(' ')
    expect(head).toContain(LINES_NOTE)
    expect(head).not.toMatch(/no line is longer/i)
    // Every crate and npm package the app names as a direct dependency is listed.
    for (const name of ['tauri', 'tauri-plugin-updater', 'cap-std', 'rusqlite', 'react', 'react-dom', 'lucide-react']) {
      expect(text, name).toMatch(new RegExp(`^${name} \\d`, 'm'))
    }
  })
})

describe('the bundle and updater settings the release relies on', () => {
  const dir = join(ROOT, 'desktop', 'src-tauri')
  const config = JSON.parse(readFileSync(join(dir, 'tauri.conf.json'), 'utf8'))

  it('reads the update list from the latest release, never from the GitHub API', () => {
    expect(config.plugins.updater.endpoints).toEqual([
      'https://github.com/Fahed-Alhammadi/SpiderCleaner/releases/latest/download/latest.json',
    ])
    expect(config.plugins.updater.requireSignedVersion).toBe(true)
    // The sign job makes the signatures. With this option on, the build job would ask for the key.
    expect(config.bundle.createUpdaterArtifacts).toBeUndefined()
  })

  it('installs for the current user on Windows, with no MSI', () => {
    expect(config.bundle.targets).toEqual(['nsis', 'appimage', 'deb', 'app', 'dmg'])
    expect(config.bundle.windows.nsis.installMode).toBe('currentUser')
    expect(config.bundle.windows.webviewInstallMode.type).toBe('downloadBootstrapper')
  })

  it('puts the polkit action of the Linux adapter into the .deb, and nothing else', () => {
    const files = config.bundle.linux.deb.files as Record<string, string>
    expect(Object.keys(files)).toEqual(['/usr/share/polkit-1/actions/io.spidercleaner.desktop.policy'])
    const source = join(dir, Object.values(files)[0]!)
    expect(existsSync(source)).toBe(true)
    expect(source).toBe(join(ROOT, 'crates', 'adapter-linux', 'polkit', 'io.spidercleaner.desktop.policy'))
    // A recommendation, not a dependency: without pkexec the app still lists and says why it cannot uninstall.
    expect(config.bundle.linux.deb.recommends).toEqual(['pkexec'])
    expect(config.bundle.linux.deb.depends).toBeUndefined()
  })
})

describe('the gate "CI passed for this commit" in the release workflow', () => {
  const release = readFileSync(join(ROOT, '.github', 'workflows', 'release.yml'), 'utf8')
  const ci = readFileSync(join(ROOT, '.github', 'workflows', 'ci.yml'), 'utf8')

  it('counts only a push run, never the weekly run that only audits', () => {
    const list = /gh run list --workflow ci\.yml[^\n]*\\?\n?[^\n]*/.exec(release)?.[0] ?? ''
    expect(list).toContain('--event push')
    expect(list).toContain('--status success')
  })

  it('names every testing job of ci.yml, as often as its matrix makes it', () => {
    const block = /<<'JOBS'\n([^]*?)\n\s*JOBS\n/.exec(release)?.[1] ?? ''
    const wanted = block.split('\n').map((line) => line.trim().split('|') as [string, string])
    // The names GitHub gives the jobs: `name:` of a job, or its key when it has none. A matrix value in
    // the name is cut off: the prefix up to it is what the gate looks for.
    const jobs = [...ci.slice(ci.indexOf('\njobs:\n')).matchAll(/^ {2}([a-z-]+):\n(?: {4}name: ([^\n]+)\n)?/gm)].map((m) => (m[2] ?? m[1]!).split('${{')[0]!)
    expect(jobs).toEqual(['Test (', 'Real macOS (dummy application to the Trash)', 'Real Linux (', 'Real Linux (apt flow through the app, container)', 'Real Windows (dummy applications)', 'Window layout (small window and 200 percent)', 'Lint workflows', 'audit'])
    for (const [count, name] of wanted) {
      expect(Number(count), name).toBeGreaterThan(0)
      expect(jobs.some((job) => job.startsWith(name)), name).toBe(true)
    }
    // Every job of ci.yml is asked for, and the matrix sizes are the ones written in ci.yml.
    for (const job of jobs) expect(wanted.some(([, name]) => job.startsWith(name)), job).toBe(true)
    const size = (key: string) => (new RegExp(`${key}: \\[([^\\]]+)\\]`).exec(ci)?.[1] ?? '').split(',').length
    const asked = Object.fromEntries(wanted.map(([count, name]) => [name, Number(count)]))
    expect(asked['Test (']).toBe(size('os'))
    // The three images and the one job that drives the app.
    expect(asked['Real Linux (']).toBe(size('image') + 1)
  })

  it('keeps the signing secrets of the Mac away from every job that runs npm or cargo', () => {
    const job = (name: string) => new RegExp(`\\n  ${name}:\\n([^]*?)(?=\\n  [a-z-]+:\\n|$)`).exec(release)?.[1] ?? ''
    const build = job('macos')
    const pack = job('macos-package')
    expect(build).not.toBe('')
    expect(pack).not.toBe('')
    expect(build).not.toContain('secrets.')
    expect(build).not.toContain('environment:')
    expect(build).toContain('--no-sign')
    // The job that holds the certificate checks nothing out and runs no package manager and no build.
    for (const never of ['actions/checkout', 'npm ', 'cargo ', 'rustup ', 'node ', 'tauri']) {
      expect(pack.split('\n').filter((line) => !line.trim().startsWith('#')).join('\n'), never).not.toContain(never)
    }
    expect(pack).toContain("environment: ${{ github.event_name == 'push' && 'desktop-release' || '' }}")
    // The same for the Windows and Linux build.
    expect(job('build')).not.toContain('secrets.')
  })
})

describe('the workflows, as far as they can be read without a run', () => {
  const workflow = (name: string) => readFileSync(join(ROOT, '.github', 'workflows', name), 'utf8')
  const ci = workflow('ci.yml')
  const release = workflow('release.yml')
  const releasing = readFileSync(join(ROOT, 'docs', 'releasing.md'), 'utf8')
  const dependabot = readFileSync(join(ROOT, '.github', 'dependabot.yml'), 'utf8')
  /** The text of one job: from its key to the next key at the same depth. */
  const job = (text: string, name: string) => new RegExp(`\\n  ${name}:\\n([^]*?)(?=\\n  [a-z-]+:\\n|$)`).exec(text)?.[1] ?? ''
  const jobNames = (text: string) => [...text.slice(text.indexOf('\njobs:\n')).matchAll(/^ {2}([a-z-]+):\n/gm)].map((m) => m[1]!)

  it('gives every job a time limit, and the cold test job enough of it', () => {
    for (const [file, text] of [['ci.yml', ci], ['release.yml', release], ['pages.yml', workflow('pages.yml')]] as const) {
      expect(jobNames(text).length, file).toBeGreaterThan(0)
      for (const name of jobNames(text)) expect(job(text, name), `${file} ${name}`).toMatch(/\n {4}timeout-minutes: \d+\n/)
    }
    const minutes = (name: string) => Number(/\n {4}timeout-minutes: (\d+)\n/.exec(job(ci, name))?.[1])
    // From an empty cache the test job compiles the workspace twice, the second time as a release build
    // with link-time optimisation. Nobody has timed that on a hosted Windows runner.
    expect(minutes('test')).toBeGreaterThanOrEqual(90)
    for (const name of ['real-macos', 'real-linux', 'real-linux-app', 'real-windows']) expect(minutes(name), name).toBeGreaterThanOrEqual(45)
  })

  it('measures the window in the Playwright image, with the library of the same version', () => {
    const layout = job(ci, 'window-layout')
    // Tag and digest: a tag alone can be moved.
    const image = /\n {6}image: mcr\.microsoft\.com\/playwright:v(\d+\.\d+\.\d+)-noble@sha256:[0-9a-f]{64}\n/.exec(layout)
    expect(image).not.toBeNull()
    // The library must be the one the browser of the image was made for.
    expect(/\n {6}PLAYWRIGHT_VERSION: (\d+\.\d+\.\d+)\n/.exec(layout)?.[1]).toBe(image![1])
    expect(layout).toContain('"playwright-core@$PLAYWRIGHT_VERSION"')
    expect(layout).toContain('--ignore-scripts')
    expect(layout).toContain('npx vite build --mode mock --outDir "$RUNNER_TEMP/mock"')
    expect(layout).toMatch(/node tests\/window-measure\.mjs "\$RUNNER_TEMP\/mock" /)
    // Inside a container an expression names the path outside it.
    expect(layout).not.toMatch(/\$\{\{\s*runner\.temp/)
    expect(existsSync(join(ROOT, 'desktop', 'tests', 'window-measure.mjs'))).toBe(true)
    // The checklist says who raises the pin, and asks for the measurement before a release.
    expect(releasing).toContain('the Playwright image of the job `window-layout`')
    expect(releasing).toContain('desktop/tests/window-measure.mjs')
  })

  it('measures the website in the same job, so the release gate asks for it too', () => {
    const layout = job(ci, 'window-layout')
    // A step of the job the gate names, with the library the step before it installed.
    expect(layout).toMatch(/\n {8}run: PLAYWRIGHT_CORE="\$RUNNER_TEMP\/playwright\/" node scripts\/website-measure\.mjs Website "\$RUNNER_TEMP\/website-measure"\n/)
    // A finding in the window does not hide a finding in the website, and no finding is waved through.
    expect(layout).toContain("if: ${{ !cancelled() && steps.playwright.outcome == 'success' }}")
    expect(layout).toMatch(/\n {8}id: playwright\n/)
    expect(layout).not.toContain('continue-on-error')
    const gate = /<<'JOBS'\n([^]*?)\n\s*JOBS\n/.exec(release)?.[1] ?? ''
    expect(gate).toContain('|Window layout (')
    // The script measures the widths the checklist names and ends with an error on a finding.
    const script = readFileSync(join(ROOT, 'scripts', 'website-measure.mjs'), 'utf8')
    expect(script).toMatch(/\nconst MIN = 320\n/)
    expect(script).toMatch(/\nconst MAX = 1440\n/)
    expect(script).toContain('process.exit(failed === 0 ? 0 : 1)')
    // It measures every page of the folder: a new page needs no change here.
    expect(script).toContain("readdirSync(site).filter((name) => name.endsWith('.html'))")
    expect(releasing).toContain('scripts/website-measure.mjs')
    expect(releasing).toContain('Nothing found from 320 to 1440 px')
  })

  it('proves that every test that waits for a prepared volume really ran on Linux', () => {
    const test = job(ci, 'test')
    // Each variable is set, and a later step fails when its tests say that they did not run.
    const source = (path: string) => readFileSync(join(ROOT, 'crates', path), 'utf8')
    /** The tests of a file that return early without the variable: the names of the functions that ask for it. */
    const waiting = (path: string, variable: string) =>
      [...source(path).matchAll(/\nfn (\w+)\(\) \{\n(?:(?!\n\}\n)[^])*?\n\}\n/g)].filter((m) => m[0].includes(`"${variable}"`)).map((m) => m[1]!)
    const fullDisk = waiting('engine/tests/e2e/review.rs', 'SPIDERCLEANER_TEST_SMALL_ROOT')
    const remount = waiting('recovery/src/tests/volume.rs', 'SPIDERCLEANER_TEST_REMOUNT')
    // The step counts the tests by a part of their name: every test that waits must carry it.
    expect(fullDisk.length).toBeGreaterThanOrEqual(2)
    for (const name of fullDisk) expect(name).toContain('full_disk')
    expect(remount).toHaveLength(1)
    expect(remount[0]).toContain('a_volume_mounted_again')
    for (const [variable, filter, count] of [
      ['SPIDERCLEANER_TEST_SPLIT_ROOT', 'another_volume', 2],
      ['SPIDERCLEANER_TEST_SMALL_ROOT', 'full_disk', fullDisk.length],
      ['SPIDERCLEANER_TEST_REMOUNT', 'a_volume_mounted_again', 1],
    ] as const) {
      expect(test, variable).toContain(`${variable}=`)
      const step = new RegExp(`cargo test [^\\n]*-- --nocapture ${filter} 2>&1[^]*?grep -q 'did not run' [^]*?grep -c '${filter}\\.\\* ok\\$' [^\\n]*\\)" -ge ${count} \\]`)
      expect(test, filter).toMatch(step)
    }
    // The remount test gets its two devices and gives them back, and only mount and umount go to sudo.
    expect(test.match(/sudo losetup --find --show /g)).toHaveLength(2)
    expect(test).toContain('sudo losetup -d "$first" "$second"')
    expect(releasing).toContain('SPIDERCLEANER_TEST_REMOUNT')
  })

  it('runs CI for a push to a branch and for a pull request, and not once more for a tag', () => {
    expect(ci).toMatch(/\non:\n {2}push:\n {4}branches: \['\*\*'\]\n {2}pull_request:\n {2}schedule:\n/)
    expect(ci.slice(ci.indexOf('\non:\n'), ci.indexOf('\npermissions:\n'))).not.toMatch(/tags|paths/)
    // The release workflow is the one a tag starts, and its gate asks for the push run of the commit.
    expect(release).toMatch(/\non:\n {2}push:\n {4}tags: \['v\*'\]\n {2}workflow_dispatch:\n/)
  })

  it('keeps the build cache of a run that failed', () => {
    const uses = [...ci.matchAll(/- uses: Swatinem\/rust-cache@[0-9a-f]{40} # v[\d.]+\n((?: {8,}[^\n]*\n)*)/g)]
    expect(uses).toHaveLength(3)
    for (const [, withBlock] of uses) expect(withBlock).toContain('cache-on-failure: true')
  })

  it('pins every action to a commit', () => {
    for (const text of [ci, release, workflow('pages.yml')]) {
      const uses = [...text.matchAll(/^\s*(?:- )?uses: (\S+)(.*)$/gm)]
      expect(uses.length).toBeGreaterThan(0)
      for (const [, action, rest] of uses) {
        expect(action, action).toMatch(/^[\w.-]+\/[\w./-]+@[0-9a-f]{40}$/)
        expect(rest, action).toMatch(/^ # v\d+\.\d+\.\d+$/)
      }
    }
  })

  it('takes only packages as artifacts named desktop-*, never the result of the sign job', () => {
    const names = [...release.matchAll(/uses: actions\/upload-artifact@[^\n]*\n\s+with:\n\s+name: ([^\n]+)/g)].map((m) => m[1]!)
    expect(names).toEqual(['desktop-${{ matrix.name }}', 'unsigned-macos-app', 'desktop-macos', 'release-signed'])
    const sign = job(release, 'sign')
    expect(sign).toMatch(/pattern: desktop-\*\n\s+path: [^\n]+\n\s+merge-multiple: true/)
    // What the sign job uploads must not match what it downloads: a second attempt of the run would take
    // the first attempt's latest.json and SHA256SUMS.txt as packages.
    const signed = names.at(-1)!
    expect(sign).toContain(`name: ${signed}\n`)
    expect(signed.startsWith('desktop-')).toBe(false)
    expect(job(release, 'draft')).toContain(`name: ${signed}\n`)
    expect(releasing).toContain(`the artifact \`${signed}\``)
    expect(releasing).not.toContain('desktop-signed')
    expect(release).not.toContain('desktop-signed')
  })

  it('tries hdiutil again, and removes a half-written image first', () => {
    const dmg = /- name: Make the dmg\n\s+run: \|\n([^]*?)\n {6}# /.exec(job(release, 'macos-package'))?.[1] ?? ''
    expect(dmg).toMatch(/for i in 1 2 3 4 5; do\n\s+rm -f "\$dmg"\n\s+hdiutil create [^\n]* "\$dmg" && break\n\s+\[ "\$i" = 5 \] && exit 1\n\s+sleep 10\n\s+done\n\s+test -s "\$dmg"/)
    expect(dmg.match(/hdiutil create/g)).toHaveLength(1)
  })

  it('builds the AppImage the way it was tried, without FUSE', () => {
    expect(job(release, 'build')).toMatch(/APPIMAGE_EXTRACT_AND_RUN: 1\n\s+run: npm run tauri -- build --ci --bundles "\$BUNDLES"/)
  })

  it('says in the checklist how each secret of the release workflow is set, the certificate as base64', () => {
    const secrets = [...new Set([...release.matchAll(/secrets\.([A-Z0-9_]+)/g)].map((m) => m[1]!))].sort()
    expect(secrets).toEqual([
      'APP_STORE_CONNECT_API_ISSUER_ID',
      'APP_STORE_CONNECT_API_KEY_ID',
      'APP_STORE_CONNECT_API_KEY_P8',
      'MACOS_CERTIFICATE_P12',
      'MACOS_CERTIFICATE_PASSWORD',
      'UPDATE_SIGNING_KEY',
    ])
    const commands = releasing.split('\n').filter((line) => /gh secret set [A-Z]/.test(line)).map((line) => line.trim())
    expect(commands).toHaveLength(secrets.length)
    for (const name of secrets) {
      const command = commands.find((line) => line.includes(`gh secret set ${name} --env desktop-release`))
      expect(command, name).toBeDefined()
      // The workflow decodes the certificate with base64, so the secret is the base64 text, not the file.
      if (name === 'MACOS_CERTIFICATE_P12') expect(command).toBe(`base64 -i Keys/MACOS_CERTIFICATE_P12.p12 | gh secret set ${name} --env desktop-release`)
      else expect(command, name).toMatch(new RegExp(`^gh secret set ${name} --env desktop-release < Keys/${name}(\\.txt|\\.pem)?$`))
    }
    expect(release).toContain('echo "$MACOS_CERTIFICATE_P12" | base64 --decode')
    // No value in the page: a command reads a file of Keys/, nothing else.
    expect(releasing).not.toMatch(/gh secret set [A-Z0-9_]+ [^\n]*(--body|-b )/)
  })

  it('tells the owner to switch Pages on before the first push, and lists the settings in order', () => {
    const at = (text: string) => {
      const index = releasing.indexOf(text)
      expect(index, text).toBeGreaterThan(-1)
      return index
    }
    const order = [
      at('gh repo create Fahed-Alhammadi/SpiderCleaner --public'),
      at('**Source "GitHub Actions"**'),
      at('private-vulnerability-reporting'),
      at('environments/desktop-release'),
      at('gh secret set UPDATE_SIGNING_KEY'),
      at('git push -u origin main'),
      at('"name": "Protect main"'),
      at('"name": "Release tags are final"'),
      at('## The first runs on GitHub'),
    ]
    expect([...order].sort((a, b) => a - b)).toEqual(order)
    expect(releasing).toContain("-f name='v*' -f type=tag")
    expect(releasing).toContain('gh workflow run pages.yml')
    expect(releasing).toMatch(/Auto-merge stays off/)
    // pages.yml cannot switch Pages on by itself: it only asks for the site.
    expect(workflow('pages.yml')).toMatch(/uses: actions\/configure-pages@[0-9a-f]{40} # v[\d.]+\n {6}- uses/)
  })

  it('lets Dependabot watch the Rust version, and says what to do when its pull request fails the notices check', async () => {
    const ecosystems = [...dependabot.matchAll(/- package-ecosystem: (\S+)/g)].map((m) => m[1])
    expect(ecosystems).toEqual(['cargo', 'npm', 'rust-toolchain', 'github-actions'])
    expect(readFileSync(join(ROOT, 'rust-toolchain.toml'), 'utf8')).toMatch(/^channel = "\d+\.\d+\.\d+"$/m)
    expect(readFileSync(join(ROOT, 'rust-toolchain.toml'), 'utf8')).not.toMatch(/does not watch/)
    expect(releasing).not.toMatch(/Dependabot does not watch that file/)
    // Nothing merges by itself, and no workflow gets a write token for it.
    expect(dependabot).not.toMatch(/auto-?merge: true/i)
    for (const text of [ci, release, workflow('pages.yml')]) expect(text).toMatch(/\npermissions:\n {2}contents: read\n/)
    expect(ci).not.toMatch(/contents: write/)
    // The check stays as strict as it is, for every branch.
    expect(ci).toMatch(/- name: Third-party notices are up to date\n\s+if: runner\.os == 'Linux'\n\s+run: \|\n\s+cargo fetch --locked\n\s+node scripts\/third-party-notices\.mjs --check\n/)
    // The steps are written down, and the failing check and the Dependabot file point to them.
    const heading = 'A pull request of Dependabot'
    const part = new RegExp(`\\n## ${heading}\\n([^]*?)(?=\\n## |$)`).exec(releasing)?.[1] ?? ''
    for (const step of ['gh pr checkout', 'cargo fetch --locked', 'npm ci --ignore-scripts', 'node scripts/third-party-notices.mjs', 'git push']) {
      expect(part, step).toContain(step)
    }
    const { CHECK_HELP } = await notices()
    expect(CHECK_HELP).toContain(`docs/releasing.md, "${heading}"`)
    expect(dependabot).toContain(`docs/releasing.md, "${heading}"`)
    expect(ci).toContain(`docs/releasing.md, "${heading}"`)
  })

  it('says that the README warns about SmartScreen, and the README does, with the way on', () => {
    const read = (...p: string[]) => readFileSync(join(ROOT, ...p), 'utf8')
    const says = /That is expected\. \[What SpiderCleaner does\]\(features\.md\), `SECURITY\.md` and the changelog say so\. The README\s+says so too, under "Quick start"/.test(releasing)
    expect(says).toBe(true)
    // The README names a download since the first release, so it must carry the warning too.
    for (const file of [['README.md'], ['docs', 'features.md'], ['SECURITY.md'], ['CHANGELOG.md'], ['SUPPORT.md'], ['Website', 'index.html']]) {
      const text = read(...file).replace(/\s+/g, ' ')
      expect(text, file.join('/')).toContain('SmartScreen')
      expect(text, file.join('/')).toMatch(/"More info", then "Run anyway"/)
    }
  })
})

describe('release-check-deb', () => {
  // The real tests answer polkit's question with a rule that exists only in their container. A rule in the
  // package would answer on a user's machine. The check of the package runs its own rule here, on made-up lists.
  // Windows has no awk. The script itself only ever runs on Linux.
  it.skipIf(process.platform === 'win32')('refuses a package that holds more for polkit than the one action', () => {
    const text = readFileSync(join(ROOT, 'scripts', 'release-check-deb.sh'), 'utf8')
    const rule = text.match(/polkit_extra=\$\(awk -v policy="\$policy" '([\s\S]*?)' "\$work\/list"\)/)
    expect(rule, 'the rule is in the script').not.toBeNull()
    expect(text).toMatch(/\[ -z "\$polkit_extra" \] \|\| fail /)
    const policy = text.match(/^policy=(\S+)$/m)![1]!
    const line = (mode: string, name: string) => `${mode} 0/0 10 2026-12-25 10:00 ./${name}`
    const shipped = [
      line('drwxr-xr-x', 'usr/share/polkit-1/'),
      line('drwxr-xr-x', 'usr/share/polkit-1/actions/'),
      line('-rw-r--r--', policy),
      line('-rwxr-xr-x', 'usr/bin/spidercleaner'),
    ]
    const found = (list: string[]) =>
      execFileSync('awk', ['-v', `policy=${policy}`, rule![1]!], { input: `${list.join('\n')}\n`, encoding: 'utf8' }).trim()
    expect(found(shipped)).toBe('')
    expect(found([...shipped, line('-rw-r--r--', 'usr/share/polkit-1/rules.d/00-spidercleaner-test.rules')])).toBe(
      'usr/share/polkit-1/rules.d/00-spidercleaner-test.rules',
    )
    expect(found([...shipped, line('-rw-r--r--', 'usr/share/polkit-1/actions/other.policy')])).toBe('usr/share/polkit-1/actions/other.policy')
    // The rule of the tests is written by the container script and by nothing else in the tree.
    expect(readFileSync(join(ROOT, 'crates', 'adapter-linux', 'tests', 'real', 'in-container.sh'), 'utf8')).toMatch(
      /\[ -f \/\.dockerenv \] \|\| \{ echo "not a container: refusing"/,
    )
  })
})

describe('readme-pictures', () => {
  it('draws the header with the words of the app', async () => {
    const { t } = await import('../src/text')
    const source = readFileSync(join(ROOT, 'scripts', 'readme-pictures.mjs'), 'utf8')
    // The app has no "empty": an item leaves the recovery folder for good only by "Delete for good".
    expect(source).toContain(`"${t.action.kind.purge}"`)
    expect(source).not.toMatch(/empty it/i)
  })
})
