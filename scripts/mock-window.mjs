// The interface of the app in a browser, for the sharp pictures of the README and the website.
//
// The Mac the window screenshots are taken on has a display with one pixel per point, so a cut from
// screenshots/desktop/ is blurry on a modern screen. These pictures are drawn by Chromium at two pixels
// per point instead. What is drawn is the app's own interface (desktop/src), built with
// `vite build --mode mock`: the same screens, styles and texts, with the sample backend of
// desktop/src/mock/ in the place of the Rust side. That backend plays the sample applications of a
// development run with the leftovers the app shows for them (desktop/contract/sample.json, which a test of
// the Rust side holds to the sample system), and the flow tests check that it behaves as Rust does.
//
// It is not a window of the app: there is no title bar, the browser's own confirm box stands in for the
// native dialog (it is accepted and never in a picture), and the letters are the fonts of the system
// that runs the browser. The true window screenshots stay in screenshots/desktop/.
import { existsSync, readFileSync, statSync } from 'node:fs'
import http from 'node:http'
import { extname, join, normalize, sep } from 'node:path'

const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript',
  '.css': 'text/css',
  '.png': 'image/png',
  '.svg': 'image/svg+xml',
  '.json': 'application/json',
}

/** Serves a folder on a free port of this computer only. */
async function serve(dir) {
  const root = normalize(dir + sep)
  const server = http.createServer((request, response) => {
    const path = decodeURIComponent(new URL(request.url, 'http://x').pathname)
    const file = normalize(join(root, path === '/' ? 'index.html' : path))
    if (!file.startsWith(root) || !existsSync(file) || statSync(file).isDirectory()) {
      response.writeHead(404).end()
      return
    }
    response.writeHead(200, { 'content-type': TYPES[extname(file)] ?? 'application/octet-stream' })
    response.end(readFileSync(file))
  })
  await new Promise((done) => server.listen(0, '127.0.0.1', done))
  return { url: `http://127.0.0.1:${server.address().port}/`, close: () => new Promise((done) => server.close(done)) }
}

/** The window of the app is 1120 x 760 points (tauri.conf.json). */
export const WINDOW = { width: 1120, height: 760 }

/**
 * Walks the sample flow once and returns PNG pictures of the whole page, `scale` pixels per point:
 * `applications` (the list), `removed` (the list with "Verified removed" beside it), `leftovers`
 * (the review, the two caches chosen as the app starts) and `recovery` (the two moved items).
 * `dist` is the folder of a build made with `vite build --mode mock`.
 */
export async function mockPictures(browser, dist, appearance = 'light', scale = 2) {
  if (!existsSync(join(dist, 'index.html'))) throw new Error(`no mock build in ${dist}: run "npx vite build --mode mock --outDir ${dist}" in desktop/`)
  const site = await serve(dist)
  const page = await browser.newPage({ viewport: WINDOW, deviceScaleFactor: scale, colorScheme: appearance })
  page.on('dialog', (dialog) => dialog.accept())
  const picture = async () => {
    // No focus ring, no hover, every list at its top.
    await page.evaluate(() => {
      document.activeElement?.blur?.()
      for (const element of document.querySelectorAll('*')) if (element.scrollTop > 0) element.scrollTop = 0
    })
    await page.mouse.move(1, WINDOW.height - 1)
    await page.waitForTimeout(300)
    return page.screenshot()
  }
  const press = (name) => page.getByRole('button', { name, exact: true }).click()
  const pictures = {}
  try {
    await page.goto(`${site.url}?scenario=sample&appearance=${appearance}&step=0`)
    await page.locator('tbody tr').first().waitFor()
    await page.evaluate(() => document.fonts.ready)
    pictures.applications = await picture()

    await page.locator('tbody tr', { hasText: 'Brightmere Calendar' }).click()
    await press('Uninstall...')
    await page.getByText('Verified removed', { exact: true }).waitFor()
    pictures.removed = await picture()

    await press('Look for leftovers')
    await page.getByText('Leftovers of Brightmere Calendar').waitFor()
    pictures.leftovers = await picture()

    await press('Move to recovery folder...')
    await page.getByText('Moved to the recovery folder').waitFor()
    await press('Open Recovery')
    await page.getByRole('button', { name: 'Delete for good...', exact: true }).waitFor()
    pictures.recovery = await picture()
  } finally {
    await page.close()
    await site.close()
  }
  return pictures
}
