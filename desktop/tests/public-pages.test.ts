// @vitest-environment node
// The public pages: README, changelog, guides and the website. Each test holds a fact that was wrong on one
// of these pages once (the audit of 2026-12-25) and would be easy to get wrong again. They read files only.
import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..')
const read = (...p: string[]) => readFileSync(join(ROOT, ...p), 'utf8')
/** Running text on one line, so that a line break in a sentence does not hide it. */
const flat = (text: string) => text.replace(/\s+/g, ' ')

const GUIDES = ['architecture', 'development', 'features', 'how-it-works', 'safety', 'testing-on-macos'].map((n) => ['docs', `${n}.md`])
const PAGES = [['README.md'], ['CHANGELOG.md'], ['CONTRIBUTING.md'], ['SUPPORT.md'], ['SECURITY.md'], ['desktop', 'README.md'], ...GUIDES]

describe('what the pages say about updates', () => {
  it('no page says that updates could not be tried', () => {
    for (const page of PAGES) {
      const text = flat(read(...page))
      expect(text, page.join('/')).not.toMatch(/could not be tested before a second version/i)
      expect(text, page.join('/')).not.toMatch(/needs two releases/i)
      expect(text, page.join('/')).not.toMatch(/can be tested only with the second release/i)
    }
  })

  it('the changelog, the features and the app guide say what was tried and what was not', () => {
    for (const page of [['CHANGELOG.md'], ['docs', 'features.md'], ['desktop', 'README.md']]) {
      const text = flat(read(...page))
      expect(text, page.join('/')).toMatch(/trial builds/)
      expect(text, page.join('/')).toMatch(/throwaway key/)
      expect(text, page.join('/')).toMatch(/0\.1\.0 updated itself to 0\.1\.1/)
      // The first real update (2026-12-26), and what is still open: macOS.
      expect(text, page.join('/')).toMatch(/released 0\.1\.0 (found 0\.2\.0|updated itself to 0\.2\.0)/)
      expect(text, page.join('/')).toMatch(/Not (tried|seen)( yet)?: .{0,200}macOS/)
    }
  })

  it('the time limits in the guides are the ones of the updater', () => {
    const rust = read('desktop', 'src-tauri', 'src', 'updater.rs')
    const limits = /pub const LIMITS: Limits = Limits \{([^}]+)\}/.exec(rust)?.[1] ?? ''
    expect(limits).toMatch(/check: Duration::from_secs\(30\)/)
    expect(limits).toMatch(/stall: Duration::from_secs\(60\)/)
    expect(limits).toMatch(/download: Duration::from_secs\(2 \* 60 \* 60\)/)
    const architecture = flat(read('docs', 'architecture.md'))
    expect(architecture).toMatch(/the whole check 30 seconds, reaching the server 30 seconds, the longest silence of a server 60 seconds, the whole download 2 hours/)
    expect(flat(read('docs', 'features.md'))).toMatch(/ends after 30 seconds, a download after a minute without a byte, or after two hours/)
  })
})

describe('what the pages say about decisions and the state of the project', () => {
  it('the architecture does not call a decided thing open', () => {
    const text = flat(read('docs', 'architecture.md'))
    expect(text).not.toMatch(/has not given his final yes/)
    expect(text).not.toMatch(/not approved as the brand colours yet/)
    expect(text).not.toMatch(/needs his yes/)
    expect(text).toMatch(/approved as the brand colours on 2026-12-25/)
    expect(text).toMatch(/It is on, and it stays on\./)
    // The same decision in the release checklist, and the constant itself.
    expect(flat(read('docs', 'releasing.md'))).toMatch(/the icon and the palette are approved, the exact-identifier rule stays on/)
    expect(read('crates', 'core', 'src', 'exact_id.rs')).toMatch(/pub const EXACT_ID_CLEANUP_ON_REAL_ROOTS: bool = true;/)
  })

  it('no page of these says who may not do something by the word "Agents"', () => {
    for (const page of PAGES) expect(read(...page), page.join('/')).not.toMatch(/\bAgents (never|must|may)\b/)
    expect(read('docs', 'releasing.md')).not.toMatch(/\bAgents (never|must|may)\b/)
  })

  it('CONTRIBUTING does not put one system first', () => {
    const text = flat(read('CONTRIBUTING.md'))
    expect(text).not.toMatch(/macOS comes first/)
    expect(text).toMatch(/\*\*One app for three systems\.\*\* A Tauri 2 app with a Rust core and a React interface\./)
  })

  it('the sentence for an App Store application is the one of the window', () => {
    const sentence = /'app-store': '([^']+)'/.exec(read('desktop', 'src', 'text.ts'))?.[1]
    expect(sentence).toBeTruthy()
    expect(flat(read('docs', 'architecture.md'))).toContain(`"${sentence}"`)
    for (const page of PAGES) expect(read(...page), page.join('/')).not.toMatch(/Remove it in Launchpad/)
  })

  it('the tools of the Linux adapter are named as the code has them', () => {
    const ports = read('crates', 'adapter-linux', 'src', 'ports.rs')
    const tools = [...ports.matchAll(/PathBuf::from\("\/usr\/bin\/([a-z-]+)"\)/g)].map((m) => m[1])
    expect(tools).toEqual(['dpkg-query', 'apt-get', 'dpkg', 'flatpak', 'snap', 'pkexec'])
    const text = flat(read('docs', 'architecture.md'))
    expect(text).toContain('`ToolPaths::standard()` is `/usr/bin/dpkg-query`, `apt-get`, `dpkg`, `flatpak`, `snap`, `pkexec`.')
    // The one changing command is dpkg, never apt.
    expect(text).not.toMatch(/`\/usr\/bin\/pkexec \/usr\/bin\/apt-get -y/)
    expect(text).not.toMatch(/polkit also uses it for "not allowed"/)
  })

  it('the size of the reserve file is the one of the code', () => {
    expect(read('crates', 'recovery', 'src', 'recovery.rs')).toMatch(/pub const RESERVE_BYTES: u64 = 1024 \* 1024;/)
    for (const page of [['docs', 'safety.md'], ['docs', 'architecture.md']]) expect(read(...page), page.join('/')).toContain('1,048,576 bytes')
    for (const page of [['CHANGELOG.md'], ['docs', 'features.md'], ['docs', 'how-it-works.md'], ['SUPPORT.md']]) {
      expect(flat(read(...page)), page.join('/')).toMatch(/`reserve`/)
      expect(flat(read(...page)), page.join('/')).toMatch(/1 MiB/)
    }
  })
})

describe('what the pages say about the release', () => {
  const RELEASES = 'https://github.com/Fahed-Alhammadi/SpiderCleaner/releases/latest'
  // The files a person downloads, as the release workflow names them (docs/releasing.md, the table at the top).
  const DOWNLOADS = ['SpiderCleaner_X.Y.Z_universal.dmg', 'SpiderCleaner_X.Y.Z_x64-setup.exe', 'SpiderCleaner_X.Y.Z_amd64.deb', 'SpiderCleaner_X.Y.Z_amd64.AppImage']
  const WEBSITE = [['Website', 'index.html'], ['Website', 'privacy.html'], ['Website', '404.html']]

  it('the README and the website name the release page and the file for each system', () => {
    const releasing = read('docs', 'releasing.md')
    for (const file of DOWNLOADS) expect(releasing, file).toContain(`| \`${file}\` |`)
    for (const page of [['README.md'], ['Website', 'index.html']]) {
      const text = read(...page)
      expect(text, page.join('/')).toContain(RELEASES)
      for (const file of DOWNLOADS) expect(text, `${page.join('/')}: ${file}`).toContain(file)
      // How to go on from the file, on Linux, as the release trial installs the package.
      expect(text, page.join('/')).toContain('sudo apt install ./SpiderCleaner_X.Y.Z_amd64.deb')
    }
    const readme = flat(read('README.md'))
    expect(readme).toMatch(/## Quick start Download the file for your system/)
    expect(readme).toContain('`chmod +x SpiderCleaner_X.Y.Z_amd64.AppImage`')
    expect(readme).toMatch(/There is no build for ARM on Windows or Linux, and no MSI\./)
    expect(readme).not.toMatch(/nothing to install/i)
    // The badge asks GitHub for the version, so it cannot go stale.
    expect(readme).toContain('https://img.shields.io/github/v/release/Fahed-Alhammadi/SpiderCleaner')
  })

  it('the security policy supports the released line, and no page speaks of a time before the first release', () => {
    const security = read('SECURITY.md')
    expect(security).toMatch(/^\| 0\.2\.x, the latest release \| Yes \|$/m)
    expect(security).toMatch(/^\| 0\.1\.x \| No: update to the latest release \|$/m)
    expect(security).toContain('SHA256SUMS.txt')
    for (const page of [...PAGES, ...WEBSITE]) {
      // The architecture keeps its dated records of the time before the first push (its status block says so).
      if (page.join('/') === 'docs/architecture.md') continue
      const text = flat(read(...page))
      expect(text, page.join('/')).not.toMatch(/before the first release|until the first (one|release)|with the first upload|first release will|will be added with the first release/i)
      expect(text, page.join('/')).not.toMatch(/in development[.,]/i)
    }
    expect(flat(read('Website', 'index.html'))).not.toMatch(/will be a free|How it will work/)
  })

  it('says what the hosted Mac showed, what the test by hand on a real Mac showed, and what is still not seen', () => {
    for (const page of [...PAGES, ...WEBSITE]) {
      const text = flat(read(...page))
      // What was true before 2026-12-25 and is not any more. The architecture keeps its dated records and
      // says so in its status block.
      if (page.join('/') === 'docs/architecture.md') continue
      expect(text, page.join('/')).not.toMatch(/not run on a real Mac yet|never run on a real Mac|compiled and (has )?never run|has not run on a Mac yet/)
      expect(text, page.join('/')).not.toMatch(/macOS was tested with made-up systems only|Tested with made-up systems only\.\*\*/)
    }
    const architecture = flat(read('docs', 'architecture.md').replace(/^> /gm, ''))
    expect(architecture).toMatch(/where they say that there is no repository or that the macOS binding never ran, 13\.24 says what came after/)
    expect(architecture).toMatch(/where an older section says that something on macOS stays for a test by hand, 13\.25 says whether it was seen/)
    expect(architecture).toMatch(/### 13\.25 The released 0\.1\.0 on a Mac in daily use: the author's test by hand \(2026-12-25 and 26\)/)

    // The changelog entry of 0.1.0 is what the released app shows and what the tag holds. It stays as it
    // was on the day of the release. The later fact is in the entry of 0.2.0 (everything above the entry
    // of 0.1.0 is read here, so the name `unreleased` means "since 0.1.0").
    const changelog = read('CHANGELOG.md')
    const released = changelog.indexOf('\n## 0.1.0 (2026-12-25)\n')
    expect(released).toBeGreaterThan(0)
    const unreleased = flat(changelog.slice(changelog.indexOf('\n## Unreleased\n'), released))
    const entry = flat(changelog.slice(released))
    expect(entry).toMatch(/\*\*macOS is the least tested of the three systems\.\*\*/)
    expect(entry).toMatch(/The author tests that by hand after this release\./)
    expect(unreleased).toMatch(/The entry of 0\.1\.0 below is the text the released app shows/)

    // What was true until the author's test of 2026-12-25 and 26 and is not any more. Only the two dated
    // records keep it: the changelog entry of 0.1.0 and the architecture (13.24).
    const old = /least tested|tested less than|not yet (as the packaged app )?on a Mac in daily use|never as the packaged app|has not run (as the packaged app )?on a Mac in daily use|has never run on a Mac in daily use|test by hand follows|tests (that|the packaged app|macOS) by hand|not proven on a Mac/i
    for (const page of [...PAGES, ...WEBSITE]) {
      const name = page.join('/')
      if (name === 'docs/architecture.md') continue
      const text = name === 'CHANGELOG.md' ? unreleased : flat(read(...page))
      expect(text, name).not.toMatch(old)
    }
    // And the other way round: one test by hand is not turned into more than it was.
    for (const page of [...PAGES, ...WEBSITE]) {
      expect(flat(read(...page)), page.join('/')).not.toMatch(/fully tested|thoroughly tested|as well tested as|tested as well as|well tested on macOS|proven on (a Mac|macOS)/i)
    }

    // Next to the download, and where the systems are compared: by hand, on a Mac in daily use, one Mac.
    const texts: [string, string][] = [['CHANGELOG.md (since 0.1.0)', unreleased]]
    for (const page of [['README.md'], ['SUPPORT.md'], ['docs', 'features.md'], ['docs', 'releasing.md'], ['docs', 'testing-on-macos.md'], ['docs', 'architecture.md'], ['Website', 'index.html']]) {
      texts.push([page.join('/'), flat(read(...page))])
    }
    for (const [name, text] of texts) {
      expect(text, name).toMatch(/tested (the released (0\.1\.0|app) |macOS |it )?by hand|test by hand/)
      expect(text, name).toMatch(/Mac in daily use/)
      expect(text, name).toMatch(/one Mac/i)
    }
    // What the hosted run showed: the pages that tell the whole story.
    for (const page of [['README.md'], ['docs', 'features.md'], ['docs', 'releasing.md'], ['docs', 'testing-on-macos.md'], ['docs', 'architecture.md']]) {
      const text = flat(read(...page))
      const name = page.join('/')
      expect(text, name).toMatch(/hosted by GitHub|GitHub-hosted/)
      expect(text, name).toMatch(/moved (them |dummy applications )?to the Trash/)
      expect(text, name).toMatch(/refused and not closed/)
    }
    // What the test by hand showed, and what no run and no person has shown. "Put Back" is not open any more.
    for (const [name, text] of texts) {
      if (name === 'SUPPORT.md') continue
      for (const seen of ['Put Back', 'Restore', 'Delete for good']) expect(text, `${name}: ${seen}`).toContain(seen)
      expect(text, name).toMatch(/[Nn]ot seen.{0,400}App Management.{0,300}Full Disk Access/)
      // An update on macOS is not open any more: the author's Mac updated itself on 2026-12-27.
      expect(text, name).not.toMatch(/No update has been seen on macOS|Full Disk Access,? and an update on macOS|Full Disk Access, an update on macOS\./)
      expect(text, name).not.toMatch(/[Nn]ot (seen|shown)( yet| there)?:[^.]{0,300}Put Back/)
    }
    // Where the systems are compared, the difference is said: automatic tests there, one test by hand here.
    for (const page of [['README.md'], ['docs', 'features.md'], ['docs', 'releasing.md'], ['docs', 'architecture.md'], ['Website', 'index.html']]) {
      expect(flat(read(...page)), page.join('/')).toMatch(/automatic(ally)? tests?|tested automatically/)
    }
  })
})

describe('what the pages say about the icons of applications', () => {
  it('the limits are the ones of the code', () => {
    const icon = read('crates', 'platform', 'src', 'icon.rs')
    expect(icon).toMatch(/pub const ICON_MAX_BYTES: usize = 262_144;/)
    expect(icon).toMatch(/pub const SVG_MAX_BYTES: usize = 131_072;/)
    expect(icon).toMatch(/const MAX_SIDE: u32 = 1024;/)
    const cache = read('desktop', 'src-tauri', 'src', 'icons.rs')
    expect(cache).toMatch(/pub const MAX_KEPT_ICONS: usize = 512;/)
    expect(cache).toMatch(/pub const MAX_KEPT_BYTES: usize = 33_554_432;/)
    expect(read('desktop', 'src-tauri', 'src', 'core_state.rs')).toMatch(/const ICON_WAIT_BEFORE_UNINSTALL: std::time::Duration = std::time::Duration::from_secs\(2\);/)
    const window = read('desktop', 'src', 'AppIcon.tsx')
    expect(window).toMatch(/export const MAX_AT_ONCE = 4\n/)
    expect(window).toMatch(/export const ANSWER_WITHIN_MS = 10_000\n/)
    const changelog = read('CHANGELOG.md')
    const unreleased = changelog.slice(changelog.indexOf('\n## Unreleased\n'), changelog.indexOf('\n## 0.1.0 (2026-12-25)\n'))
    for (const [name, page] of [['CHANGELOG.md (since 0.1.0)', unreleased], ['docs/features.md', read('docs', 'features.md')], ['docs/safety.md', read('docs', 'safety.md')]] as const) {
      const text = flat(page)
      expect(text, name).toMatch(/at most 512, at most 32 MiB/)
      expect(text, name).toMatch(/A PNG has at most 1024 x 1024 pixels and 256 KiB\. An SVG has at most 128 KiB/)
      expect(text, name).toMatch(/after 2 seconds before an uninstall, after 10 seconds in the window/)
      // What an icon read must never do, and what a missing icon must never do.
      expect(text, name).toMatch(/Reading an icon changes nothing on disk and runs nothing from the application\./)
      expect(text, name).toMatch(/A missing icon never hides or blocks anything\./)
      expect(text, name).toMatch(/never stored and never sent anywhere/)
      // The dialogs are the system's own. No page promises an icon there.
      expect(text, name).toMatch(/confirmation dialogs are the system's own and stay text only/)
      // What was not seen is said. The reader of macOS ran on a hosted Mac on 2026-12-26: no page says
      // any more that it was only compiled.
      // An application with its own icon file on macOS failed on a real Mac (0.2.0, 0.2.1). The changelog
      // keeps what it said then; the guides say what was found, and what is still not seen.
      if (name.startsWith('CHANGELOG')) {
        expect(text, name).toMatch(/[Nn]ot tested yet[.:]\*{0,2} [Aa]n application with its own icon file on macOS/)
        expect(text, name).toMatch(/macOS: the applications show their own icons\./)
      } else {
        expect(text, name).toMatch(/A fault found on a real Mac \(2026-12-27\)[.:]\*{0,2} .{0,40}0\.2\.0 and 0\.2\.1 showed a letter for every application with its own icon file on macOS/)
        // The author saw the corrected icons on his own Mac: no guide says "not tested yet" for them any more.
        expect(text, name).toMatch(/Seen on a real Mac \(2026-12-27\)[.:]\*{0,2} [Tt]he author's Mac showed the icons of its applications in the released 0\.2\.2/)
        expect(text, name).not.toMatch(/[Nn]ot tested yet[.:]\*{0,2} [Tt]he corrected icons/)
        expect(text, name).not.toMatch(/[Nn]ot tested yet[.:]\*{0,2} [Aa]n application with its own icon file on macOS/)
      }
      expect(text, name).toMatch(/on a Mac hosted by GitHub \(2026-12-26\)/)
      expect(text, name).toMatch(/[Tt]he system's general icon/)
      expect(text, name).not.toMatch(/has only been compiled/)
    }
    const architecture = flat(read('docs', 'architecture.md'))
    expect(architecture).toMatch(/### 13\.27 Icons of applications, as built/)
    expect(architecture).toMatch(/At most 512 icons and at most 32 MiB together/)
    expect(architecture).toMatch(/At most four requests run at a time/)
  })

  it('the policy of the window lets pictures come from the app and from blob: only', () => {
    const conf = JSON.parse(read('desktop', 'src-tauri', 'tauri.conf.json')) as { app: { security: { csp: string; devCsp: string } } }
    for (const policy of [conf.app.security.csp, conf.app.security.devCsp]) expect(policy).toContain("img-src 'self' blob:;")
    for (const page of [['desktop', 'README.md'], ['docs', 'architecture.md']]) expect(read(...page), page.join('/')).toContain("`img-src 'self' blob:`")
  })
})

describe('what the pages say about the sizes of applications', () => {
  const changelog = read('CHANGELOG.md')
  const unreleased = changelog.slice(changelog.indexOf('\n## Unreleased\n'), changelog.indexOf('\n## 0.1.0 (2026-12-25)\n'))
  const pages = [['CHANGELOG.md (since 0.1.0)', unreleased], ['docs/features.md', read('docs', 'features.md')], ['docs/safety.md', read('docs', 'safety.md')]] as const

  it('the limits are the ones of the code', () => {
    // One walk: the default limits of fsops, which the macOS adapter and the engine both use.
    const limits = /impl Default for TreeLimits \{[\s\S]*?\n\}/.exec(read('crates', 'fsops', 'src', 'lib.rs'))?.[0] ?? ''
    expect(limits).toMatch(/max_entries: 200_000,/)
    expect(limits).toMatch(/max_depth: 64,/)
    expect(read('crates', 'adapter-macos', 'src', 'adapter.rs')).toContain('Ok(self.measure(app, TreeLimits::default()))')
    expect(read('crates', 'engine', 'src', 'engine.rs')).toMatch(/tree_limits: TreeLimits::default\(\),/)
    // How many run at once, in Rust and in the window, and how many sizes are kept.
    const gate = read('desktop', 'src-tauri', 'src', 'sizes.rs')
    expect(gate).toMatch(/pub const MAX_SIZE_MEASUREMENTS: usize = 4;/)
    expect(gate).toMatch(/pub const MAX_DATA_MEASUREMENTS: usize = 2;/)
    expect(gate).toMatch(/pub const MAX_KEPT_SIZES: usize = 4096;/)
    expect(read('desktop', 'src', 'AppSize.tsx')).toMatch(/export const MAX_AT_ONCE = 4\n/)
    for (const [name, page] of pages) {
      const text = flat(page)
      expect(text, name).toMatch(/One walk reads at most 200000 names and goes at most 64 levels deep\./)
      expect(text, name).toMatch(/Links are never followed, and a walk never leaves its volume\./)
      expect(text, name).toMatch(/At most four sizes and two measurements of "Data it keeps" run at once\./)
      expect(text, name).toMatch(/[Ss]izes arrive after the list,\*{0,2} four at a time|Sizes are kept in memory only/)
    }
    const architecture = flat(read('docs', 'architecture.md'))
    expect(architecture).toMatch(/### 13\.28 Sizes of applications, as built/)
    expect(architecture).toMatch(/`max_entries` 200000 and `max_depth` 64/)
    expect(architecture).toMatch(/at most four sizes \(`MAX_SIZE_MEASUREMENTS`\) and two measurements of data \(`MAX_DATA_MEASUREMENTS`\) run at once/)
    expect(architecture).toMatch(/keeps at most 4096 sizes \(`MAX_KEPT_SIZES`\)/)
    expect(architecture).toMatch(/four at a\*{0,2} time\*{0,2} \(`MAX_AT_ONCE` in `AppIcon\.tsx` and in `AppSize\.tsx`\)/)
  })

  it('the pages say what measuring must never do, and what was not seen', () => {
    for (const [name, page] of pages) {
      const text = flat(page)
      // Not known is never zero, and a measurement is never a way to a move.
      expect(text, name).toMatch(/never (shown as )?zero/)
      expect(text, name).toMatch(/Measuring only reads\. It changes nothing on disk/)
      expect(text, name).toMatch(/"Data it keeps" is information only: nothing can be chosen or moved there\./)
      expect(text, name).toMatch(/only after the uninstall, under Leftovers, with every check as before/)
      // Only where a folder proves by its name whose it is.
      expect(text, name).toMatch(/For application bundles on macOS and for Flatpak applications only\./)
      expect(text, name).toMatch(/Windows programs, Linux packages, snaps and Homebrew casks get no such line/)
      // The container of an installed application is named and stays closed.
      expect(text, name).toMatch(/`~\/Library\/Containers` is named(,)? (from the list of that folder, )?but not opened or measured/)
      // What no run has shown yet is said.
      // The walk ran on a hosted Mac with a dummy (2026-12-26): a large bundle is what is still open.
      expect(text, name).toMatch(/[Nn]ot tested yet[.:]\*{0,2} .{0,300}large application bundle on macOS/)
      expect(text, name).toMatch(/Mac hosted by GitHub/)
      expect(text, name).not.toMatch(/runs on the GitHub runner with the next push/)
      // No page promises a complete or exact size.
      expect(text, name).not.toMatch(/exact size|100 ?% complete|100 percent complete/i)
    }
    // The rule itself, in the engine: only the containers of macOS stay closed, and the table has a row per source.
    const measure = read('crates', 'engine', 'src', 'measure.rs')
    expect(measure).toMatch(/fn opens_only_after_uninstall\(place: PlaceId\) -> bool \{\s*matches!\(place, PlaceId::MacContainers\)\s*\}/)
    const table = read('crates', 'core', 'src', 'exact_id.rs')
    expect(table).toMatch(/const MAC: &\[InstallSource\] = &\[InstallSource::AppBundle\];/)
    expect(table).toMatch(/const FLATPAK: &\[InstallSource\] = &\[InstallSource::Flatpak\];/)
    // The words of the window that the pages quote.
    const words = read('desktop', 'src', 'text.ts')
    expect(words).toContain("heading: 'Data it keeps'")
    expect(words).toContain("moreThanLead: 'more than'")
    expect(words).toContain("notKnown: 'Not known'")
  })

  it('the architecture quotes the two list commands of Linux as the adapter runs them', () => {
    const parse = read('crates', 'adapter-linux', 'src', 'parse.rs')
    // In the Rust source the backslash of `\t` is written twice.
    const format = /pub\(crate\) const DPKG_LIST_FORMAT: &str = "([^"]+)";/.exec(parse)?.[1]?.replaceAll('\\\\', '\\')
    expect(format).toBeTruthy()
    expect(format).toMatch(/\\t\$\{Installed-Size\}\\n$/)
    const columns = /"(--columns=[a-z,]+)"/.exec(parse)?.[1]
    expect(columns).toBe('--columns=application,name,version,branch,arch,installation,size')
    const architecture = read('docs', 'architecture.md')
    expect(architecture).toContain(`\`dpkg-query -W -f '${format}'\``)
    expect(architecture).toContain(`\`flatpak list --app ${columns}\``)
    // The older form of each, without the size, is nowhere any more.
    expect(architecture).not.toContain("${Maintainer}\\n'")
    expect(architecture).not.toContain('arch,installation`')
    // And the list no longer says that there is no size.
    expect(flat(architecture)).not.toMatch(/There is no size and no icon|No size and no icon column/)
  })
})

describe('the development guide', () => {
  it('names what a development run leaves on each of the three systems', () => {
    const text = read('docs', 'development.md')
    const table = text.slice(text.indexOf('A development run leaves these behind'), text.indexOf('## Test it'))
    expect(table).toMatch(/^\| macOS \| /m)
    expect(table).toMatch(/^\| Linux \| /m)
    expect(table).toMatch(/^\| Windows \| `%APPDATA%\\io\.spidercleaner\.desktop\.dev` .*`%LOCALAPPDATA%\\io\.spidercleaner\.desktop\.dev`/m)
    // The identifier in the table is the one a development run really has.
    expect(read('desktop', 'src-tauri', 'tauri.dev.conf.json')).toContain('"identifier": "io.spidercleaner.desktop.dev"')
  })
})

describe('the icon script', () => {
  it('points to nothing that is not published', () => {
    const ignored = read('.gitignore').split('\n').map((l) => l.trim())
    expect(ignored).toContain('/assets/brand/README.md')
    expect(ignored).toContain('/assets/icon.png')
    const script = read('assets', 'brand', 'tools', 'build_icons.py')
    const head = script.slice(0, script.indexOf('import sys'))
    expect(head).not.toMatch(/README/)
    expect(flat(head)).toMatch(/It is not part of the repository/)
    expect(head).toMatch(/Pillow \d+\.\d+\.\d+/)
    expect(head).toMatch(/NumPy \d+\.\d+\.\d+/)
    expect(head).toMatch(/SciPy \d+\.\d+\.\d+/)
  })
})

describe('the website', () => {
  const html = read('Website', 'index.html')
  const css = read('Website', 'style.css')

  it('says about Windows what the README says: MSI products too', () => {
    expect(read('README.md')).toMatch(/and MSI products/)
    const windows = /<h3>Windows<\/h3>\s*<p>([^<]+)<\/p>/.exec(html)?.[1] ?? ''
    expect(windows).toMatch(/or Windows Installer for an MSI product/)
  })

  it('hides the extra links of the header before they can break into lines', () => {
    // Measured in Chromium: the brand and the five links need about 720 px in one row.
    const rule = /@media \(max-width: (\d+(?:\.\d+)?)rem\) \{\s*\.site-header nav a\.opt \{ display: none; \}/.exec(css)
    expect(rule, 'the rule that hides a.opt').toBeTruthy()
    expect(Number(rule?.[1]) * 16).toBeGreaterThanOrEqual(720)
    // And a link or the brand never breaks inside itself.
    expect(/\.site-header nav a \{[^}]*white-space: nowrap;/.test(css)).toBe(true)
    expect(/\.brand \{[^}]*white-space: nowrap;/.test(css)).toBe(true)
    for (const page of ['index.html', 'privacy.html', '404.html']) {
      const nav = /<nav aria-label="Main">([\s\S]*?)<\/nav>/.exec(read('Website', page))?.[1] ?? ''
      const links = [...nav.matchAll(/<a class="([a-z]+)"/g)].map((m) => m[1])
      // Every link but the one to the repository can be hidden.
      expect(links.filter((c) => c !== 'opt'), page).toEqual(['repo'])
    }
  })

  it('the page for a wrong address works at any depth and leads back to the start page', () => {
    // GitHub Pages serves Website/404.html for every wrong address below /SpiderCleaner/, also a deep one
    // like /SpiderCleaner/a/b/c. A relative path would then point to a file that does not exist, and the
    // page would come without its styles.
    const page = read('Website', '404.html')
    const policy = /<meta http-equiv="Content-Security-Policy" content="([^"]+)">/
    expect(policy.exec(page)?.[1], 'the same policy as the start page').toBe(policy.exec(html)?.[1])
    expect(policy.exec(page)?.[1]).toMatch(/^default-src 'none';/)
    expect(page).toContain('<meta name="robots" content="noindex">')
    expect(page).not.toMatch(/<script|style=|<style/)
    const targets = [...page.matchAll(/(?:href|src)="([^"]+)"/g)].map((m) => m[1] ?? '')
    expect(targets.length).toBeGreaterThan(8)
    const local = targets.filter((t) => !t.startsWith('https://') && t !== '#main')
    for (const target of local) {
      expect(target, target).toMatch(/^\/SpiderCleaner\//)
      // And the file is part of the site.
      const file = target.slice('/SpiderCleaner/'.length).replace(/#.*$/, '') || 'index.html'
      expect(() => readFileSync(join(ROOT, 'Website', file)), target).not.toThrow()
    }
    for (const target of targets.filter((t) => t.startsWith('https://'))) {
      expect(target, target).toMatch(/^https:\/\/github\.com\/Fahed-Alhammadi\/SpiderCleaner(\/|$)/)
    }
    expect(page).toMatch(/<h1>Page not found<\/h1>/)
    expect(page).toContain('<a href="/SpiderCleaner/">Go to the start page</a>')
    // The anchors it names exist on the start page.
    for (const anchor of local.filter((t) => t.includes('#')).map((t) => t.split('#')[1] ?? '')) {
      expect(html, anchor).toContain(`id="${anchor}"`)
    }
  })

  it('keeps the table a table for a screen reader when the rows become blocks', () => {
    const table = /<table[\s\S]*?<\/table>/.exec(html)?.[0] ?? ''
    expect(table).toMatch(/^<table role="table" /)
    expect(table.match(/<thead role="rowgroup">|<tbody role="rowgroup">/g)).toHaveLength(2)
    const rows = table.match(/<tr[^>]*>/g) ?? []
    expect(rows.length).toBe(6)
    for (const row of rows) expect(row).toBe('<tr role="row">')
    const heads = [...table.matchAll(/<th scope="col" role="columnheader">([^<]+)<\/th>/g)].map((m) => m[1])
    expect(heads).toEqual(['Group', 'What it is', 'In the review'])
    expect(table.match(/<th scope="row" role="rowheader">/g)).toHaveLength(5)
    expect(table.match(/<th /g)).toHaveLength(8)
    // Every cell has its role and carries the name of its column, which the narrow layout shows.
    const cells = [...table.matchAll(/<td([^>]*)>/g)].map((m) => m[1])
    expect(cells).toHaveLength(10)
    cells.forEach((attributes, i) => {
      expect(attributes).toContain('role="cell"')
      expect(attributes).toContain(`data-label="${heads[1 + (i % 2)]}"`)
    })
    expect(css).toMatch(/td\[data-label\]::before \{[^}]*content: attr\(data-label\);[^}]*content: attr\(data-label\) \/ "";/)
    expect(css).not.toMatch(/the column names move into the cells\. \*\//)
  })
})
