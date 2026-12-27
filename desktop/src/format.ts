/** Sizes and dates as text, in the system's language. */
import type { InstalledWhen } from './ipc'

const UNITS = ['kB', 'MB', 'GB', 'TB', 'PB'] as const

/**
 * A size as text: "512 bytes", "1.5 kB", "48 kB", "2.3 GB".
 *
 * One rule for the window and the native dialogs: decimal units, tenths of the unit rounded down (a size is
 * never shown larger than it is), a tenth of zero left out. Rust writes the dialogs with the same rule
 * (`size_text` in `src-tauri/src/views.rs`), and both are tested against the cases of `contract/words.json`,
 * so the dialog and the window never name two sizes for one folder. The text is not put into the system's
 * language: a dialog and a list that differ in a digit would look like two different folders.
 */
export function formatBytes(bytes: number): string {
  const whole = Math.max(0, Math.floor(bytes))
  if (whole === 1) return '1 byte'
  if (whole < 1000) return `${whole} bytes`
  let tenths = Math.floor(whole / 100)
  let unit = 0
  while (tenths >= 10_000 && unit + 1 < UNITS.length) {
    tenths = Math.floor(tenths / 1000)
    unit += 1
  }
  const tenth = tenths % 10
  return `${Math.floor(tenths / 10)}${tenth === 0 ? '' : `.${tenth}`} ${UNITS[unit]}`
}

const dateTime = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' })
const dateOnly = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium' })

export function formatDateTime(ms: number): string {
  return dateTime.format(new Date(ms))
}

export function formatDate(ms: number): string {
  return dateOnly.format(new Date(ms))
}

/** A calendar day as text, whatever the time zone: the day itself is what was recorded. */
export function formatDay(year: number, month: number, day: number): string {
  return dateOnly.format(new Date(year, month - 1, day))
}

/** The day an application was installed or last updated, as text. Null: not known. */
export function formatInstalled(when: InstalledWhen | null | undefined): string | null {
  if (!when) return null
  if (when.kind === 'day') return formatDay(when.year, when.month, when.day)
  return when.kind === 'at' && Number.isFinite(when.ms) ? formatDate(when.ms) : null
}

/** For `<time dateTime>`. */
export function isoTime(ms: number): string {
  return new Date(ms).toISOString()
}

/** The first eight digits of a plan digest, exactly as the native dialog shows them. */
export function planDigits(digest: string): string {
  return digest.slice(0, 8)
}
