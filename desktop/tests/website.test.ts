// @vitest-environment node
// The website (Website/): facts that were wrong once, and rules of its pages a browser does not show. They read
// files only. The workflow Website (pages.yml) runs them before it publishes. CI leaves this file out, so a
// change of the website starts nothing of the app, and nothing is tested twice. `npm test` runs it too.
import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { BEFORE_THE_RELEASE, BEFORE_THE_TEST_BY_HAND, DOWNLOADS, IN_DEVELOPMENT, MAC_NEVER_RAN, MADE_UP_SYSTEMS_ONLY, MORE_THAN_IT_WAS, NOT_SEEN, PUT_BACK_OPEN, RELEASES, UPDATE_ON_MACOS_OPEN } from './pageFacts'

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..')
const read = (...p: string[]) => readFileSync(join(ROOT, ...p), 'utf8')
/** Running text on one line, so that a line break in a sentence does not hide it. */
const flat = (text: string) => text.replace(/\s+/g, ' ')

describe('what the website says about the release', () => {
  const start = read('Website', 'index.html')

  it('names the release page and the file for each system', () => {
    expect(start).toContain(RELEASES)
    for (const file of DOWNLOADS) expect(start, file).toContain(file)
    expect(start).toContain('sudo apt install ./SpiderCleaner_X.Y.Z_amd64.deb')
    expect(flat(start)).not.toMatch(/will be a free|How it will work/)
  })

  it('says nothing that is not true any more, and nothing that is more than was seen', () => {
    for (const page of ['index.html', 'privacy.html', '404.html']) {
      const text = flat(read('Website', page))
      for (const words of [BEFORE_THE_RELEASE, IN_DEVELOPMENT, MAC_NEVER_RAN, MADE_UP_SYSTEMS_ONLY, BEFORE_THE_TEST_BY_HAND, MORE_THAN_IT_WAS]) expect(text, page).not.toMatch(words)
    }
  })

  it('says what the test by hand on a real Mac showed, and what is still not seen', () => {
    const text = flat(start)
    expect(text).toMatch(/tested (the released (0\.1\.0|app) |macOS |it )?by hand|test by hand/)
    expect(text).toMatch(/Mac in daily use/)
    expect(text).toMatch(/one Mac/i)
    for (const seen of ['Put Back', 'Restore', 'Delete for good']) expect(text, seen).toContain(seen)
    expect(text).toMatch(NOT_SEEN)
    expect(text).not.toMatch(UPDATE_ON_MACOS_OPEN)
    expect(text).not.toMatch(PUT_BACK_OPEN)
    // The difference between the systems is said: automatic tests there, one test by hand here.
    expect(text).toMatch(/automatic(ally)? tests?|tested automatically/)
  })
})

describe('the website', () => {
  const html = read('Website', 'index.html')
  const css = read('Website', 'style.css')

  it('says about Windows what the README says: MSI products too', () => {
    // The README's sentence is held by public-pages.test.ts.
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
