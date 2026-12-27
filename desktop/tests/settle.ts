/**
 * Every wait of the screen tests (`findBy...`, `waitFor`) starts from a window that has settled.
 *
 * Why: the fake backends answer at once, but the window draws an answer a moment later. Without this file a
 * wait polled the page against the clock while React drew in between, and it gave up after one second. On
 * a machine that is very slow, one second can pass before the answer is drawn: on 2026-12-25 a hosted
 * macOS runner failed "offers nothing when the application is installed again" that way, with the list
 * still showing "Loading". The limit was never part of what a test asserts.
 *
 * What it does: before a wait starts, every answer that has already arrived is handed to React and drawn,
 * inside `act`. That takes work and no time limit. The wait then looks at the page, and in the usual case
 * its first look succeeds. A wait for something that really needs time (a timer of the window, a promise
 * the test settles later) polls as before, with the limit of the library.
 *
 * What it does not do: it settles no promise, runs no timer and raises no limit. A state that only shows
 * while a call is on its way must be held by the test itself (`pending()` in helpers.tsx), as before.
 *
 * The test runner loads this file before every test file (`setupFiles` in vitest.config.mts).
 */
import { act, configure, getConfig } from '@testing-library/react'

const { asyncWrapper } = getConfig()

configure({
  // A text search never finds the entry of a menu (`<option>`): the Show menu of the list has entries with
  // the words of a row ("Can be uninstalled", "Listed only"). A test that means a menu asks for it by role.
  defaultIgnore: 'script, style, option',
  asyncWrapper: async (wait) => {
    await act(async () => {})
    return asyncWrapper(wait)
  },
})
