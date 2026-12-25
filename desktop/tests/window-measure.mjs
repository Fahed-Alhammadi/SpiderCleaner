// Measures the interface in a small window and at 200 percent, and walks it with the keyboard.
//
// It is not part of `npm test`: it needs a Chromium browser and playwright-core, which the project installs
// neither of. It draws the app's own interface (src/) from a build made with `vite build --mode mock`, where
// the stand-in backend of src/mock plays the Rust side. So it measures the layout, not the app's window: no
// title bar, no native dialog (the browser's confirm box is accepted), the fonts of the system that runs it.
//
//   npm i --prefix /some/scratch/folder playwright-core
//   npx vite build --mode mock --outDir /some/scratch/mock
//   PLAYWRIGHT_CORE=/some/scratch/folder/ node tests/window-measure.mjs /some/scratch/mock /some/scratch/out
//
// It starts the browser that Playwright brings (as in the Playwright container image). Set PLAYWRIGHT_CHANNEL
// to "chrome" for an installed Google Chrome. SHOTS is a list of patterns, separated by commas, for the states
// to take a picture of, for example SHOTS="^narrow-zoom-200/sample/".
//
// What is measured, in every state of the walk (about 110 states a mode):
// - the page itself never scrolls, sideways or down: everything scrolls inside the window's own boxes;
// - every control can be scrolled into view, lies inside the window, is not cut by a box and not covered;
// - no text is cut by a box that cannot scroll, and no box but a wide table scrolls sideways;
// - with the Tab key every control that is not off is reached (in the first and the smallest mode);
// - the accessibility tree of each state is written to report.json, for reading (same two modes).
//
// Modes: the window as it opens (1120 x 760) and the smallest window (880 x 600), each at 100 percent and at
// 200 percent. A page at 200 percent is a window with half as many points, so the two are 560 x 380 and
// 440 x 300. These four fail the run when something is found.
// "text-200" doubles only the letters (every font size and line height of the style sheet). No setting of the
// app does that. It is told and never fails the run: in the smallest window the bar with the buttons of
// Leftovers then covers most of the list, which still scrolls under it.
//
// Left out on purpose (each is a decision, not an oversight):
// - below 960 points the sidebar shows icons only. The names stay for a screen reader and as tooltips.
// - below 1120 points the detail takes the place of the list. The heading of the screen stays in the page.
// - Recovery and History are wide tables. In a small window their frame scrolls sideways.
// - the checkbox of a row in Recovery takes no Tab stop: the row has it, and Space on the row toggles it.
import { createRequire } from 'node:module'
import { existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs'
import http from 'node:http'
import { extname, join, normalize, sep } from 'node:path'
import { pathToFileURL } from 'node:url'

const [dist, out, only] = process.argv.slice(2)
if (!dist || !out || !process.env.PLAYWRIGHT_CORE) {
  console.error('usage: PLAYWRIGHT_CORE=<folder with playwright-core>/ node tests/window-measure.mjs <mock build> <out folder> [mode]')
  process.exit(2)
}
const { chromium } = createRequire(pathToFileURL(process.env.PLAYWRIGHT_CORE).href)('playwright-core')
mkdirSync(out, { recursive: true })
const TYPES = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.svg': 'image/svg+xml' }
const root = normalize(dist + sep)
const server = http.createServer((request, response) => {
  const path = decodeURIComponent(new URL(request.url, 'http://x').pathname)
  const file = normalize(join(root, path === '/' ? 'index.html' : path))
  if (!file.startsWith(root) || !existsSync(file) || statSync(file).isDirectory()) return void response.writeHead(404).end()
  response.writeHead(200, { 'content-type': TYPES[extname(file)] ?? 'application/octet-stream' })
  response.end(readFileSync(file))
})
await new Promise((done) => server.listen(0, '127.0.0.1', done))
const base = `http://127.0.0.1:${server.address().port}/`

// zoom: the page at 200 percent is a window with half as many points. text: only the letters are doubled.
const MODES = {
  'default-100': { viewport: { width: 1120, height: 760 }, scale: 1, text: 1 },
  'narrow-100': { viewport: { width: 880, height: 600 }, scale: 1, text: 1 },
  'default-zoom-200': { viewport: { width: 560, height: 380 }, scale: 2, text: 1 },
  'narrow-zoom-200': { viewport: { width: 440, height: 300 }, scale: 2, text: 1 },
  'default-text-200': { viewport: { width: 1120, height: 760 }, scale: 1, text: 2 },
  'narrow-text-200': { viewport: { width: 880, height: 600 }, scale: 1, text: 2 },
}

const scaleText = (factor) => {
  const walk = (rules) => {
    for (const rule of rules) {
      if (rule.cssRules) walk(rule.cssRules)
      if (!rule.style) continue
      for (const prop of ['font-size', 'line-height']) {
        const m = /^([\d.]+)px$/.exec(rule.style.getPropertyValue(prop))
        if (m) rule.style.setProperty(prop, `${Number(m[1]) * factor}px`, rule.style.getPropertyPriority(prop))
      }
    }
  }
  for (const sheet of document.styleSheets) walk(sheet.cssRules)
}

const inspect = () => {
  const out = []
  const vw = window.innerWidth
  const vh = window.innerHeight
  const d = (el) => {
    if (!el) return 'nothing'
    const cls = typeof el.className === 'string' && el.className ? '.' + el.className.trim().split(/\s+/).join('.') : ''
    const text = (el.getAttribute('aria-label') ?? el.textContent ?? '').trim().replace(/\s+/g, ' ').slice(0, 40)
    return `${el.tagName.toLowerCase()}${cls} "${text}"`
  }
  const shown = (el) => el.checkVisibility({ visibilityProperty: true, opacityProperty: false })
  // Hidden from the eye and kept for a screen reader: the class for it, the names in the narrow sidebar, and
  // the list behind an open detail (its heading stays).
  const hiddenOnPurpose = (el) => {
    if (el.closest('.visually-hidden') !== null) return true
    const box = el.closest('.nav-label, .brand-name, .page.has-panel .page-main')
    return box !== null && box.getBoundingClientRect().width <= 1
  }
  const inWideTable = (el) => el.closest('.table.wide') !== null
  if (document.documentElement.scrollWidth > vw + 1) out.push(`PAGE scrolls sideways: ${document.documentElement.scrollWidth} > ${vw}`)
  if (document.documentElement.scrollHeight > vh + 1) out.push(`PAGE scrolls down: ${document.documentElement.scrollHeight} > ${vh}`)
  const clippers = (el) => {
    const r = el.getBoundingClientRect()
    for (let up = el.parentElement; up; up = up.parentElement) {
      const cs = getComputedStyle(up)
      const ur = up.getBoundingClientRect()
      if ((cs.overflowX === 'hidden' || cs.overflowX === 'clip') && (r.left < ur.left - 1 || r.right > ur.right + 1)) return `${d(up)} sideways`
      if ((cs.overflowY === 'hidden' || cs.overflowY === 'clip') && (r.top < ur.top - 1 || r.bottom > ur.bottom + 1)) return `${d(up)} in height`
    }
    return null
  }
  const controls = [...document.querySelectorAll('button, a[href], input, select, textarea, summary, [tabindex]:not([tabindex="-1"])')]
  for (const el of controls) {
    if (!shown(el) || hiddenOnPurpose(el)) continue
    el.scrollIntoView({ block: 'center', inline: 'center' })
    // A control that is drawn by its label (switch, radio of a segmented control) is measured by the label.
    const box = el.matches('input[type=radio], input[type=checkbox]') && el.closest('label') ? el.closest('label') : el
    const r = box.getBoundingClientRect()
    if (r.width < 1 || r.height < 1) {
      if (!hiddenOnPurpose(el)) out.push(`CONTROL without a size: ${d(el)}`)
      continue
    }
    const wideRow = el.matches('tr') && inWideTable(el)
    if (!wideRow && (r.left < -1 || r.right > vw + 1)) out.push(`CONTROL cut at the side of the window: ${d(el)} ${Math.round(r.left)}..${Math.round(r.right)} of ${vw}`)
    if ((r.top < -1 || r.bottom > vh + 1) && r.height <= vh) out.push(`CONTROL cannot be scrolled into view: ${d(el)} ${Math.round(r.top)}..${Math.round(r.bottom)} of ${vh}`)
    const clip = clippers(box)
    if (clip && !wideRow) out.push(`CONTROL cut by ${clip}: ${d(el)}`)
    const cx = Math.min(vw - 1, Math.max(0, (r.left + r.right) / 2))
    const cy = Math.min(vh - 1, Math.max(0, (r.top + r.bottom) / 2))
    const hit = document.elementFromPoint(cx, cy)
    if (!hit || !(box.contains(hit) || hit.contains(box))) out.push(`CONTROL covered by ${d(hit)}: ${d(el)}`)
    if (el.matches('button, a[href], select, input:not([type=radio]):not([type=checkbox])') && (r.width < 24 || r.height < 24)) out.push(`CONTROL smaller than 24 points: ${d(el)} ${Math.round(r.width)}x${Math.round(r.height)}`)
  }
  for (const el of document.querySelectorAll('body *')) {
    if (!shown(el) || hiddenOnPurpose(el)) continue
    if (![...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim())) continue
    const cs = getComputedStyle(el)
    if (cs.overflowX !== 'visible' && el.scrollWidth > el.clientWidth + 1) {
      out.push(`TEXT ${cs.textOverflow === 'ellipsis' ? 'shortened with dots' : cs.overflowX === 'auto' || cs.overflowX === 'scroll' ? 'scrolls sideways' : 'cut'}: ${d(el)}`)
    }
    if ((cs.overflowY === 'hidden' || cs.overflowY === 'clip') && el.scrollHeight > el.clientHeight + 1) out.push(`TEXT cut in height: ${d(el)}`)
    el.scrollIntoView({ block: 'center', inline: 'nearest' })
    const clip = clippers(el)
    if (clip) out.push(`TEXT cut by ${clip}: ${d(el)}`)
    const r = el.getBoundingClientRect()
    if (r.width > 0 && (r.left < -1 || r.right > vw + 1)) out.push(`TEXT outside the window: ${d(el)} ${Math.round(r.left)}..${Math.round(r.right)} of ${vw}`)
  }
  for (const el of document.querySelectorAll('body *')) {
    if (!shown(el)) continue
    const cs = getComputedStyle(el)
    const wide = el.matches('.table-wrap') && el.querySelector('.table.wide') !== null
    if (!wide && (cs.overflowX === 'auto' || cs.overflowX === 'scroll') && el.scrollWidth > el.clientWidth + 1) out.push(`BOX scrolls sideways: ${d(el)} ${el.scrollWidth} > ${el.clientWidth}`)
  }
  for (const element of document.querySelectorAll('*')) {
    if (element.scrollTop > 0) element.scrollTop = 0
    if (element.scrollLeft > 0) element.scrollLeft = 0
  }
  return [...new Set(out)]
}

/** Tab through the page. Returns the stops and the controls that Tab never reached. */
const tabOrder = async (page) => {
  await page.evaluate(() => {
    document.activeElement?.blur?.()
    window.getSelection()?.removeAllRanges()
  })
  const name = () =>
    page.evaluate(() => {
      const el = document.activeElement
      if (!el || el === document.body) return null
      el.dataset.tabbed = '1'
      const label = el.getAttribute('aria-label') ?? (el.labels?.[0]?.textContent || el.textContent || el.getAttribute('placeholder') || '')
      return `${el.tagName.toLowerCase()}${el.getAttribute('role') ? `[${el.getAttribute('role')}]` : ''}${el.type && el.tagName === 'INPUT' ? `[${el.type}]` : ''} "${label.trim().replace(/\s+/g, ' ').slice(0, 40)}"`
    })
  const stops = []
  let empty = 0
  // Tab starts where the last click was, and passes the end of the page once: go on until a stop repeats.
  for (let i = 0; i < 160; i += 1) {
    await page.keyboard.press('Tab')
    const stop = await name()
    if (stop === null) {
      empty += 1
      if (empty > 2) break
      continue
    }
    if (stops.includes(stop) && stops.indexOf(stop) === 0 && stops.length > 1) break
    stops.push(stop)
  }
  const missed = await page.evaluate(() => {
    const out = []
    for (const el of document.querySelectorAll('button, a[href], input, select, textarea, summary')) {
      if (!el.checkVisibility({ visibilityProperty: true }) || el.disabled) continue
      if (el.dataset.tabbed) continue
      // One radio of a group and one row of a table take Tab. The others are reached with the arrow keys.
      if (el.matches('input[type=radio]') && document.querySelector(`input[type=radio][name="${el.name}"][data-tabbed]`)) continue
      if (el.matches('tbody tr[data-row] input[type=checkbox]')) continue
      out.push(`${el.tagName.toLowerCase()} "${(el.getAttribute('aria-label') ?? el.textContent ?? '').trim().slice(0, 40)}"`)
    }
    for (const el of document.querySelectorAll('[data-tabbed]')) delete el.dataset.tabbed
    return out
  })
  await page.evaluate(() => document.activeElement?.blur?.())
  return { stops, missed }
}

const report = {}
const browser = await chromium.launch(process.env.PLAYWRIGHT_CHANNEL ? { channel: process.env.PLAYWRIGHT_CHANNEL } : {})
const shots = (process.env.SHOTS ?? '').split(',').filter(Boolean).map((pattern) => new RegExp(pattern))

async function run(mode, scenario, query, walk) {
  const { viewport, scale, text } = MODES[mode]
  const page = await browser.newPage({ viewport, deviceScaleFactor: scale, colorScheme: 'light' })
  page.on('dialog', (dialog) => dialog.accept())
  const errors = []
  page.on('pageerror', (error) => errors.push(String(error)))
  await page.goto(`${base}?scenario=${scenario}&appearance=light&step=0${query}`)
  await page.locator('h1').first().waitFor()
  await page.evaluate(() => document.fonts.ready)
  if (text !== 1) await page.evaluate(scaleText, text)
  const key = `${scenario}${query}`
  const visit = async (state) => {
    await page.waitForTimeout(150)
    const found = await page.evaluate(inspect)
    const entry = { problems: found }
    if (mode === 'default-100' || mode === 'narrow-zoom-200') {
      entry.tab = await tabOrder(page)
      entry.tree = await page.locator('body').ariaSnapshot()
    }
    ;((report[mode] ??= {})[key] ??= {})[state] = entry
    if (shots.some((pattern) => pattern.test(`${mode}/${key}/${state}`))) {
      await page.evaluate(() => document.activeElement?.blur?.())
      await page.screenshot({ path: join(out, `${mode}--${key.replace(/[^a-z0-9]+/gi, '-')}--${state}.png`) })
    }
  }
  try {
    await walk(page, visit)
  } catch (error) {
    ;((report[mode] ??= {})[key] ??= {}).WALK_FAILED = { problems: [String(error).split('\n')[0]] }
    await page.screenshot({ path: join(out, `FAILED--${mode}--${key.replace(/[^a-z0-9]+/gi, '-')}.png`) })
  }
  if (errors.length) ((report[mode] ??= {})[key] ??= {}).PAGE_ERRORS = { problems: errors }
  await page.close()
}

const press = (page, name) => page.getByRole('button', { name, exact: true }).click()
const nav = (page, name) => page.getByRole('navigation').getByRole('button', { name: new RegExp(`^${name}`) }).click()

const sampleFlow = async (page, visit) => {
  await page.locator('tbody tr').first().waitFor()
  await visit('applications')
  await page.locator('tbody tr', { hasText: 'Brightmere Calendar' }).click()
  await page.getByRole('heading', { level: 2 }).waitFor()
  await visit('detail')
  await press(page, 'Uninstall...')
  await page.getByText('Verified removed', { exact: true }).waitFor()
  await visit('removed')
  await press(page, 'Look for leftovers')
  await page.getByText('Leftovers of Brightmere Calendar').waitFor()
  await visit('leftovers')
  await press(page, 'Move to recovery folder...')
  await page.getByText('Moved to the recovery folder').waitFor()
  await visit('moved')
  await press(page, 'Open Recovery')
  await page.getByRole('button', { name: 'Delete for good...', exact: true }).waitFor()
  await page.locator('tbody input[type=checkbox]').first().check({ force: true })
  await visit('recovery')
  await nav(page, 'History')
  await page.locator('tbody tr').first().waitFor()
  await visit('history')
  const more = page.locator('tbody button').first()
  if (await more.count()) {
    await more.click()
    await visit('history-open')
  }
  await nav(page, 'Settings')
  await page.getByRole('switch').waitFor()
  await visit('settings')
  await page.getByRole('button', { name: 'About SpiderCleaner' }).click()
  await page.getByRole('heading', { level: 1, name: 'About SpiderCleaner' }).waitFor()
  await visit('about')
  const doc = page.getByRole('button', { name: /Licen|What.s new|Third/ }).first()
  if (await doc.count()) {
    await doc.click()
    await page.waitForTimeout(200)
    await visit('about-document')
  }
}

const listAndPanels = async (page, visit) => {
  await page.locator('tbody tr').first().waitFor()
  await visit('applications')
  const rows = await page.locator('tbody tr').count()
  for (let i = 0; i < Math.min(rows, 12); i += 1) {
    await page.locator('tbody tr').nth(i).click({ force: true })
    await page.getByRole('heading', { level: 2 }).waitFor()
    await page.waitForTimeout(100)
    await visit(`detail-${i}`)
    await page.keyboard.press('Escape')
  }
  await nav(page, 'Leftovers')
  await page.waitForTimeout(200)
  await visit('leftovers')
  await nav(page, 'Recovery')
  await page.waitForTimeout(200)
  await visit('recovery')
  await nav(page, 'History')
  await page.waitForTimeout(200)
  await visit('history')
  await nav(page, 'Settings')
  await page.getByRole('switch').waitFor()
  await visit('settings')
}

const systemFlow = (appName) => async (page, visit) => {
  await page.locator('tbody tr').first().waitFor()
  await page.locator('tbody tr', { hasText: appName }).first().click()
  await page.getByRole('button', { name: 'Uninstall...', exact: true }).waitFor()
  await page.waitForTimeout(200)
  await press(page, 'Uninstall...')
  await page.waitForTimeout(400)
  await visit('after-uninstall')
  const look = page.getByRole('button', { name: 'Look for leftovers', exact: true })
  if (await look.count()) {
    await look.click()
    await page.waitForTimeout(400)
    await visit('leftovers')
  }
}

for (const mode of Object.keys(MODES)) {
  if (only && !mode.includes(only)) continue
  await run(mode, 'sample', '', sampleFlow)
  await run(mode, 'sample', '&seeded=1', listAndPanels)
  for (const scenario of ['system-macos', 'system-linux', 'system-windows', 'journal-damaged', 'read-only']) await run(mode, scenario, '', listAndPanels)
  await run(mode, 'disk-full', '', async (page, visit) => {
    await page.getByRole('heading', { name: 'The disk is full' }).waitFor()
    await visit('unavailable')
  })
  await run(mode, 'release', '&update=ready&links=1', async (page, visit) => {
    await visit('unavailable')
    await nav(page, 'Settings')
    await page.getByRole('switch').waitFor()
    await visit('settings')
    await page.getByRole('button', { name: 'About SpiderCleaner' }).click()
    await page.getByRole('heading', { level: 1, name: 'About SpiderCleaner' }).waitFor()
    await visit('about')
  })
  // A removal that dpkg refused: the result shows the adapter's sentences and dpkg's lines (five lines).
  await run(mode, 'system-linux', '&fails=lumavane-notes', async (page, visit) => {
    await page.locator('tbody tr', { hasText: 'Lumavane Notes' }).first().click()
    await press(page, 'Uninstall...')
    await page.getByText('Not removed', { exact: true }).waitFor()
    await page.locator('.said .path', { hasText: 'The note removes nothing by itself.' }).waitFor()
    await visit('uninstall-failed')
  })
  for (const [scenario, app] of Object.entries(JSON.parse(process.env.SYSTEM_APPS ?? '{}'))) await run(mode, scenario, '', systemFlow(app))
}
await browser.close()
server.close()
writeFileSync(join(out, 'report.json'), JSON.stringify(report, null, 1))

// A short summary: per mode, each finding once with the states it showed in.
let failed = 0
for (const [mode, scenarios] of Object.entries(report)) {
  const seen = new Map()
  let states = 0
  const add = (problem, where) => seen.set(problem, [...(seen.get(problem) ?? []), where])
  for (const [scenario, list] of Object.entries(scenarios))
    for (const [state, entry] of Object.entries(list)) {
      states += 1
      for (const problem of entry.problems) add(problem, `${scenario}/${state}`)
      for (const missed of entry.tab?.missed ?? []) add(`TAB never reaches: ${missed}`, `${scenario}/${state}`)
    }
  const told = MODES[mode].text !== 1
  if (!told) failed += seen.size
  console.log(`\n=== ${mode}: ${states} states, ${seen.size} findings${told ? ' (told only)' : ''}`)
  for (const [problem, where] of seen) console.log(`- ${problem}  [${where.length}: ${where.slice(0, 3).join(', ')}${where.length > 3 ? ', ...' : ''}]`)
}
console.log(failed === 0 ? '\nNothing found at 100 and at 200 percent.' : `\n${failed} findings at 100 or 200 percent.`)
process.exit(failed === 0 ? 0 : 1)
