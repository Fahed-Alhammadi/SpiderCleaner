/** Small parts that several screens use. No part here decides anything: each shows what it is given. */
import { Fragment, useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import {
  AlertTriangle,
  Ban,
  Check,
  CircleAlert,
  CircleCheck,
  CircleDashed,
  CircleSlash,
  Info,
  RefreshCw,
  Undo2,
  type LucideIcon,
} from 'lucide-react'
import { failureText, type Failure } from './core'
import { formatBytes, planDigits } from './format'
import type { ActionOutcome, ActionResult, FoundObject, JobOutcome, PlanActionView, PlanView, RunningJob } from './ipc'
import { t } from './text'

export const ICON = { size: 16, strokeWidth: 1.75, 'aria-hidden': true } as const

export type Tone = 'neutral' | 'info' | 'success' | 'warning' | 'danger'

/**
 * A path or an identifier in the fixed-width face. A long one breaks after a separator: `/`, and `\` as
 * Windows writes its paths. Only a single name that is too long for a line of its own breaks further, at a
 * space or after a dot, and inside a word only when there is nothing else.
 */
export function PathText({ children }: { children: string }) {
  const names = (children.match(/[^/\\]*[/\\]?/g) ?? [children]).filter((name) => name !== '')
  return (
    <span className="path">
      {names.map((name, i) => (
        <span className="path-name" key={i}>
          {(name.match(/[^.]*\.?/g) ?? [name])
            .filter((part) => part !== '')
            .map((part, k) => (
              <Fragment key={k}>
                {k > 0 && <wbr />}
                {part}
              </Fragment>
            ))}
        </span>
      ))}
    </span>
  )
}

/** The heading of a screen. A new screen moves the focus here. */
export function PageTitle({ children, id = 'page-title' }: { children: ReactNode; id?: string }) {
  const ref = useRef<HTMLHeadingElement>(null)
  useEffect(() => {
    ref.current?.focus({ preventScroll: true })
  }, [])
  return (
    <h1 id={id} ref={ref} tabIndex={-1}>
      {children}
    </h1>
  )
}

/** A line across the screen: an icon, a sentence, and at most one button. */
export function Banner({
  tone,
  icon: Icon = Info,
  children,
  action,
  alert = false,
}: {
  tone: Tone
  icon?: LucideIcon
  children: ReactNode
  action?: ReactNode
  alert?: boolean
}) {
  return (
    <div className={`banner tone-${tone}`} role={alert ? 'alert' : undefined}>
      <Icon {...ICON} />
      <p className="banner-text">{children}</p>
      {action}
    </div>
  )
}

/** A whole-screen state: an icon, a heading and one or two sentences. Never a colour alone. */
export function StateBlock({
  icon: Icon,
  heading,
  children,
  action,
  tone = 'neutral',
}: {
  icon: LucideIcon
  heading: string
  children?: ReactNode
  action?: ReactNode
  tone?: Tone
}) {
  return (
    <div className={`state tone-${tone}`}>
      <span className="state-icon" aria-hidden="true">
        <Icon size={24} strokeWidth={1.75} />
      </span>
      <h2 className="state-heading">{heading}</h2>
      {children && <div className="state-body">{children}</div>}
      {action && <div className="state-action">{action}</div>}
    </div>
  )
}

/** A refused call, with "Try again". */
export function ErrorNote({ failure, onRetry }: { failure: Failure; onRetry?: () => void }) {
  return (
    <div className="banner tone-danger" role="alert">
      <CircleAlert {...ICON} />
      <p className="banner-text">{failureText(failure)}</p>
      {onRetry && (
        <button type="button" className="button" onClick={onRetry}>
          {t.common.tryAgain}
        </button>
      )}
    </div>
  )
}

/** Placeholder rows while the first answer is on its way. */
export function LoadingRows({ rows = 6 }: { rows?: number }) {
  return (
    <div className="loading" aria-busy="true" aria-label={t.common.loading}>
      {Array.from({ length: rows }, (_, i) => (
        <div key={i} className="loading-row" />
      ))}
    </div>
  )
}

export function RefreshButton({ onClick, busy }: { onClick: () => void; busy: boolean }) {
  return (
    <button type="button" className="button" onClick={onClick} disabled={busy}>
      <RefreshCw {...ICON} />
      {t.common.refresh}
    </button>
  )
}

/** An icon with a text: a state, a blocker, an outcome. */
export function Badge({ tone, icon: Icon, children }: { tone: Tone; icon: LucideIcon; children: ReactNode }) {
  return (
    <span className={`badge tone-${tone}`}>
      <Icon size={14} strokeWidth={2} aria-hidden="true" />
      {children}
    </span>
  )
}

const OUTCOME: Record<JobOutcome, { tone: Tone; icon: LucideIcon }> = {
  completed: { tone: 'success', icon: CircleCheck },
  partial: { tone: 'warning', icon: AlertTriangle },
  failed: { tone: 'danger', icon: CircleAlert },
  // Skipped is not failed: nothing went wrong, and each step names its reason.
  skipped: { tone: 'warning', icon: CircleSlash },
  cancelled: { tone: 'neutral', icon: Ban },
  interrupted: { tone: 'warning', icon: CircleSlash },
}

export function outcomeLook(outcome: JobOutcome) {
  return OUTCOME[outcome]
}

export function OutcomeBadge({ outcome }: { outcome: JobOutcome | null }) {
  if (!outcome) {
    return (
      <Badge tone="info" icon={CircleDashed}>
        {t.job.running}
      </Badge>
    )
  }
  const look = OUTCOME[outcome]
  return (
    <Badge tone={look.tone} icon={look.icon}>
      {t.job.outcome[outcome]}
    </Badge>
  )
}

const ACTION: Record<ActionOutcome, { tone: Tone; icon: LucideIcon }> = {
  done: { tone: 'success', icon: Check },
  skipped: { tone: 'warning', icon: CircleSlash },
  'rolled-back': { tone: 'warning', icon: Undo2 },
  failed: { tone: 'danger', icon: CircleAlert },
  cancelled: { tone: 'neutral', icon: Ban },
}

export function ActionBadge({ result, warn = false }: { result: ActionOutcome; warn?: boolean }) {
  const look = warn ? { tone: 'warning' as const, icon: AlertTriangle } : ACTION[result]
  return (
    <Badge tone={look.tone} icon={look.icon}>
      {t.action.outcome[result]}
    </Badge>
  )
}

/** The sentence for why one action did not do what the plan said. */
export function reasonText(action: ActionResult): string | null {
  const reason = action.reason
  if (!reason) return null
  switch (reason.kind) {
    case 'skip':
      return action.action === 'purge' && reason.code === 'stale' ? t.action.purgeStale : t.skip[reason.code]
    case 'not-removed':
      return t.apps.result.reason[reason.code]
    case 'blocked':
      return t.blocker.sentence[reason.code]
    case 'needs-attention':
      return t.action.needsAttention
    case 'changed-in-recovery':
      return t.action.changedInRecovery
  }
}

/** One line per action of a finished job: the path, done or skipped, and the reason. */
export function ActionLines({ actions, plan }: { actions: ActionResult[]; plan: PlanView }) {
  const pathOf = (action: ActionResult): string => {
    if (action.displayPath) return action.displayPath
    const planned = plan.actions[action.index]
    return planned && 'displayPath' in planned ? planned.displayPath : t.action.unknownPath
  }
  return (
    <ul className="lines">
      {actions.map((action) => {
        const reason = reasonText(action)
        return (
          <li key={action.index} className="line">
            <PathText>{pathOf(action)}</PathText>
            <ActionBadge result={action.result} warn={action.result === 'done' && action.reason !== null} />
            {reason && <span className="line-reason">{reason}</span>}
          </li>
        )
      })}
    </ul>
  )
}

function sizeLine(found: Pick<FoundObject, 'kind' | 'bytes' | 'entries'>): string {
  return `${t.objectKind[found.kind]}, ${formatBytes(found.bytes)}, ${t.entries(found.entries)}`
}

function PlanAction({ action }: { action: PlanActionView }) {
  if (action.type === 'native-uninstall') return null
  const changed = action.type === 'purge' && action.content.is === 'changed' ? action.content : null
  return (
    <li className="line">
      <PathText>{action.displayPath}</PathText>
      {changed ? (
        <dl className="compare">
          <div>
            <dt>{t.recovery.changed.movedIn}</dt>
            <dd>{sizeLine(action)}</dd>
          </div>
          <div>
            <dt>{t.recovery.changed.now}</dt>
            <dd>{changed.found ? sizeLine(changed.found) : t.recovery.changed.nothing}</dd>
          </div>
        </dl>
      ) : (
        <span className="line-reason">{sizeLine(action)}</span>
      )}
    </li>
  )
}

/**
 * Shown from the moment a plan is made until its job has ended. While the native dialog is open it says so
 * and shows the same eight digits as the dialog. It asks nothing itself.
 */
export function PlanWait({
  plan,
  job,
  title,
  children,
}: {
  plan: PlanView
  job: RunningJob | null
  title: string
  children?: ReactNode
}) {
  // Rust reports no job while its dialog is open. The job appears after the yes.
  const confirming = !job
  const ref = useRef<HTMLHeadingElement>(null)
  useEffect(() => {
    ref.current?.focus({ preventScroll: true })
  }, [])
  return (
    <section className="wait" aria-labelledby="wait-title">
      <h2 id="wait-title" ref={ref} tabIndex={-1}>
        {title}
      </h2>
      <p className="wait-status">
        {confirming ? t.job.confirming : job.stage ? t.job.stage[job.stage] : t.job.preparing}
      </p>
      <p className="plan-tag" title={t.job.planHint}>
        {t.job.planLabel(planDigits(plan.digest))}
      </p>
      {plan.kind === 'uninstall' ? (
        <p className="note">{t.job.uninstallerNote}</p>
      ) : (
        <ul className="lines">
          {plan.actions.map((action, i) => (
            <PlanAction key={i} action={action} />
          ))}
        </ul>
      )}
      {children}
    </section>
  )
}

/** The heading of a result. It takes the focus when the job has ended. */
export function ResultHeading({ tone, icon: Icon, children }: { tone: Tone; icon: LucideIcon; children: ReactNode }) {
  const ref = useRef<HTMLHeadingElement>(null)
  useEffect(() => {
    ref.current?.focus({ preventScroll: true })
  }, [])
  return (
    <h2 className={`result-heading tone-${tone}`} ref={ref} tabIndex={-1}>
      <Icon size={20} strokeWidth={2} aria-hidden="true" />
      {children}
    </h2>
  )
}

/** A status line that is announced politely, such as "Copied". It clears itself. */
export function useStatus(): [string, (text: string) => void] {
  const [status, setStatus] = useState('')
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined)
  useEffect(() => () => clearTimeout(timer.current), [])
  const say = (text: string) => {
    setStatus(text)
    clearTimeout(timer.current)
    timer.current = setTimeout(() => setStatus(''), 4000)
  }
  return [status, say]
}

/** Copies a text. False when the web view refuses the clipboard. */
export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text)
    return true
  } catch {
    return false
  }
}

/**
 * Keys of a table body: Up and Down move between the rows, Home and End go to the ends, Enter opens the row
 * and Space toggles its checkbox. One row at a time can be reached with Tab.
 */
export function useRowKeys(count: number, onOpen?: (index: number) => void, onToggle?: (index: number) => void) {
  const [active, setActive] = useState(0)
  const current = Math.min(active, Math.max(count - 1, 0))
  const onKeyDown = (event: KeyboardEvent<HTMLTableSectionElement>) => {
    const row = (event.target as HTMLElement).closest('tr[data-row]')
    if (!row || event.target !== row) return
    const index = Number(row.getAttribute('data-row'))
    const go = (next: number) => {
      event.preventDefault()
      const clamped = Math.max(0, Math.min(count - 1, next))
      setActive(clamped)
      event.currentTarget.querySelector<HTMLElement>(`tr[data-row="${clamped}"]`)?.focus()
    }
    if (event.key === 'ArrowDown') go(index + 1)
    else if (event.key === 'ArrowUp') go(index - 1)
    else if (event.key === 'Home') go(0)
    else if (event.key === 'End') go(count - 1)
    else if (event.key === 'Enter' && onOpen) {
      event.preventDefault()
      onOpen(index)
    } else if (event.key === ' ' && onToggle) {
      event.preventDefault()
      onToggle(index)
    }
  }
  const rowProps = (index: number) => ({
    'data-row': index,
    tabIndex: index === current ? 0 : -1,
    onFocus: () => setActive(index),
  })
  return { onKeyDown, rowProps }
}
