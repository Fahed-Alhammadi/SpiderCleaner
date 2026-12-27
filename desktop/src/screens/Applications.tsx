import { useEffect, useMemo, useRef, useState } from 'react'
import {
  ArrowDown,
  ArrowLeft,
  ArrowUp,
  CircleAlert,
  CircleCheck,
  Copy,
  Lock,
  PackageSearch,
  Play,
  Search,
  ShieldAlert,
  ShieldCheck,
  Wrench,
  X,
  type LucideIcon,
} from 'lucide-react'
import { AppIcon, refreshIcons } from '../AppIcon'
import { AppSizeCell, AppSizeFact, refreshSizes, sizeText, useAppSizes } from '../AppSize'
import { blockedReason, failureText, toFailure, useLoad, useRunner, type Core, type Failure } from '../core'
import { formatBytes, formatInstalled } from '../format'
import { SORT_ORDERS, afterClick, keepOrder, keptOrder, orderId, orderOf, sortApps, type SortKey, type SortOrder } from '../sortApps'
import {
  ACCESS_GAPS,
  type AccessGap,
  type AppDataView,
  type AppDetail,
  type AppEntry,
  type AppKey,
  type BlockReason,
  type InstallSource,
  type JobId,
  type ReadOnlyReason,
  type Stage,
  type UninstallResult,
} from '../ipc'
import { t } from '../text'
import {
  Badge,
  Banner,
  copyText,
  ErrorNote,
  ICON,
  LoadingRows,
  PageTitle,
  PathText,
  PlanWait,
  RefreshButton,
  ResultHeading,
  StateBlock,
  useRowKeys,
  useStatus,
} from '../ui'

const BLOCKER_ICON: Record<BlockReason, LucideIcon> = {
  running: Play,
  'needs-admin': Lock,
  'security-product': ShieldAlert,
  'system-component': Wrench,
  'self-or-runtime': ShieldCheck,
  'unsupported-source': CircleAlert,
}

const UNINSTALL_STAGES: Stage[] = ['preflight', 'native-uninstall', 'verify']

/** What the adapter of a real system said about the open application, or that it is still being asked. */
type DetailState = { is: 'asking' } | { is: 'ready'; detail: AppDetail } | { is: 'failed'; failure: Failure }

/** One whole sentence for a reason. A reason that is a blocker uses the sentence of that blocker. */
function readOnlyLine(reason: ReadOnlyReason): { key: string; icon: LucideIcon; text: string } {
  if (typeof reason === 'object') {
    return { key: `denied-${reason.denied}`, icon: BLOCKER_ICON[reason.denied], text: t.blocker.sentence[reason.denied] }
  }
  return { key: reason, icon: reason === 'running' ? Play : CircleAlert, text: t.readOnly[reason] }
}

const accessGapOf = (failure: Failure): AccessGap | null =>
  failure.code === 'permission-needed' ? (ACCESS_GAPS.find((gap) => gap === failure.detail) ?? null) : null

const keyOf = (key: AppKey) => `${key.source}/${key.scope}/${key.id}`

/** For whom an application is installed: what the system's own records say, else the place of its entry. */
function installedForText(app: AppEntry): string {
  return app.installedFor ? t.installedFor[app.installedFor] : t.scope[app.key.scope]
}

/** The source, and for whom, unless that is this user alone (the usual case, which the list does not repeat). */
function sourceText(app: AppEntry): string {
  const own = app.installedFor ? app.installedFor === 'this-user' : app.key.scope === 'current-user'
  return own ? t.source[app.key.source] : `${t.source[app.key.source]}, ${installedForText(app)}`
}

/** What the list shows: everything, only what can be uninstalled, or only what is listed and no more. */
type Show = 'all' | 'offered' | 'listed'
const SHOWS: readonly Show[] = ['all', 'offered', 'listed']

/** The head of a column the list can be sorted by. An arrow names the order while it is sorted by this one. */
function SortHead({
  label,
  column,
  order,
  onSort,
}: {
  label: string
  column: SortKey
  order: SortOrder
  onSort: (order: SortOrder) => void
}) {
  const on = order.key === column
  const Arrow = order.descending ? ArrowDown : ArrowUp
  return (
    <button
      type="button"
      className={`sort-head${on ? ' sort-on' : ''}`}
      title={t.apps.sort.by(label)}
      onClick={() => onSort(afterClick(order, column))}
    >
      {label}
      {on && <Arrow size={14} strokeWidth={2} aria-hidden="true" />}
    </button>
  )
}

/** For `aria-sort` of a column head. */
const sortSaid = (order: SortOrder, column: SortKey) =>
  order.key !== column ? 'none' : order.descending ? 'descending' : 'ascending'

export function Applications({
  core,
  tick,
  onLeftovers,
}: {
  core: Core
  tick: number
  onLeftovers: (removal: JobId) => void
}) {
  const { ipc } = core
  const { data, failure, loading, reload } = useLoad(() => ipc.listApps(), tick)
  const [query, setQuery] = useState('')
  const [source, setSource] = useState<InstallSource | 'all'>('all')
  const [show, setShow] = useState<Show>('all')
  // The order holds while the window lives, also when another page was open in between. It is not stored.
  const [order, setOrderNow] = useState<SortOrder>(() => keptOrder(ipc))
  const setOrder = (next: SortOrder) => {
    keepOrder(ipc, next)
    setOrderNow(next)
  }
  const [openKey, setOpenKey] = useState<string | null>(null)
  const runner = useRunner(core)
  // The application of the plan that waits or has ended. It may be gone from the list by then.
  const [subject, setSubject] = useState<AppEntry | null>(null)
  const searchRef = useRef<HTMLInputElement>(null)
  // A real system: the adapter is asked about the application whose panel is open. Sample data has no more
  // to say than the list.
  const system = core.state?.engine.mode === 'system' ? core.state.engine : null
  const onSystem = system !== null
  const [detail, setDetail] = useState<DetailState | null>(null)
  // "Also remove system settings". Off whenever another application is opened.
  const [purge, setPurge] = useState(false)
  const [settingsNote, setSettingsNote] = useState('')
  // "Data it keeps" of the application whose panel is open, once it was measured. Kept nowhere else.
  const [keeps, setKeeps] = useState<{ key: string; view: AppDataView } | null>(null)
  // The panel that is open now, and how often it asked: an answer for another panel is dropped.
  const keepsFor = useRef<{ key: string | null; asked: number }>({ key: null, asked: 0 })

  // By name, as a person looks for an application. The list arrives in the order of the system's records.
  const apps = useMemo(
    () =>
      [...(data?.apps ?? [])].sort(
        (a, b) => a.name.localeCompare(b.name) || a.key.id.localeCompare(b.key.id) || a.key.source.localeCompare(b.key.source),
      ),
    [data],
  )
  // The sources keep the order in which the system's records name them.
  const sources = useMemo(() => [...new Set((data?.apps ?? []).map((app) => app.key.source))], [data])
  const matching = useMemo(() => {
    const needle = query.trim().toLocaleLowerCase()
    return apps.filter(
      (app) =>
        (source === 'all' || app.key.source === source) &&
        (show === 'all' || (show === 'offered') === (app.blockers.length === 0)) &&
        (needle === '' ||
          app.name.toLocaleLowerCase().includes(needle) ||
          (app.publisher ?? '').toLocaleLowerCase().includes(needle) ||
          app.key.id.toLocaleLowerCase().includes(needle)),
    )
  }, [apps, query, source, show])
  // The sizes arrive one by one after the list. Sorted by size, an application takes its place when its
  // size is there, and one whose size is not there yet, or is not known, stands at the end.
  const bySize = order.key === 'size'
  const matchingKeys = useMemo(() => matching.map((app) => app.key), [matching])
  const [sizeOf, sizesArrived] = useAppSizes(matchingKeys, bySize)
  const shown = useMemo(
    () => sortApps(matching, order, (app) => sizeOf(app.key)),
    // `sizesArrived` stands for what `sizeOf` would answer now.
    [matching, order, sizesArrived],
  )
  const measured = bySize ? matching.filter((app) => sizeOf(app.key) !== undefined).length : matching.length
  // A list that was read anew may hold an application that had no icon before, or one that was replaced and
  // has another picture now: the listed ones are asked again. A picture stays until its new answer is there.
  // The sizes too: Rust has forgotten them with the new list. A number stays until its new answer is there.
  useEffect(() => {
    if (!data) return
    const listed = data.apps.map((app) => app.key)
    refreshIcons(listed)
    refreshSizes(listed)
  }, [data])

  const open = apps.find((app) => keyOf(app.key) === openKey) ?? null
  const busy = runner.run.is === 'planning' || runner.run.is === 'waiting'
  const panel = runner.run.is === 'waiting' || runner.run.is === 'result' ? 'job' : open ? 'detail' : null

  // Opens the panel of an application. What the last uninstall said (cancelled, refused, a missing
  // permission) was about the application it was tried on: it does not follow to another one.
  const openApp = (key: string) => {
    if (busy) return
    if (key !== openKey && (runner.run.is === 'failed' || runner.run.is === 'declined')) runner.reset()
    setOpenKey(key)
  }

  const keys = useRowKeys(shown.length, (index) => openApp(keyOf(shown[index]!.key)))

  // Asked when a panel opens and again when the list was read anew.
  useEffect(() => {
    setPurge(false)
    setSettingsNote('')
    const app = (data?.apps ?? []).find((entry) => keyOf(entry.key) === openKey)
    if (!onSystem || !app) {
      setDetail(null)
      return
    }
    let current = true
    setDetail({ is: 'asking' })
    ipc.appDetail(app.key).then(
      (answer) => current && setDetail({ is: 'ready', detail: answer }),
      (error: unknown) => current && setDetail({ is: 'failed', failure: toFailure(error) }),
    )
    return () => {
      current = false
    }
  }, [ipc, onSystem, openKey, data])

  // What the open application keeps on this computer: asked when its panel opens and again when the list was
  // read anew. For showing only. While it is asked again, what was shown stays, so the panel does not jump.
  useEffect(() => {
    const at = keepsFor.current
    const app = (data?.apps ?? []).find((entry) => keyOf(entry.key) === openKey)
    const key = app ? openKey : null
    at.key = key
    const asked = (at.asked += 1)
    setKeeps((before) => (before && before.key === key ? before : null))
    if (!app || key === null) return
    // A refusal and every answer but a measurement show nothing. Nothing is said about either.
    const nothing = () => {
      if (at.key === key && at.asked === asked) setKeeps(null)
    }
    ipc.appData(app.key).then((view) => {
      // A measurement of the open application is taken, also one that was asked a moment earlier.
      if (view?.state === 'measured' && Array.isArray(view.places)) return void (at.key === key && setKeeps({ key, view }))
      // "Busy": a measurement of it is still on its way, or a job runs. What is shown stays.
      if (view?.state !== 'busy') nothing()
    }, nothing)
  }, [ipc, openKey, data])
  useEffect(() => {
    const at = keepsFor.current
    return () => {
      at.key = null
    }
  }, [])

  const closeDetail = () => {
    if (busy) return
    runner.reset()
    setOpenKey(null)
  }

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !busy && (openKey || runner.run.is === 'result')) {
        runner.reset()
        setOpenKey(null)
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [busy, openKey, runner])

  const uninstall = async (app: AppEntry) => {
    setSubject(app)
    setSettingsNote('')
    const end = await runner.start(() => ipc.planUninstall(app.key, { removeSystemSettings: purge }))
    // After a job the list is read again: the job may have changed it.
    if (end.is === 'result' || end.is === 'failed') reload()
  }

  const openSettings = async (gap: AccessGap) => {
    try {
      await ipc.openSettings(gap)
      setSettingsNote(t.access.opening)
    } catch (error) {
      setSettingsNote(failureText(toFailure(error)))
    }
  }

  const clearFilters = () => {
    setQuery('')
    setSource('all')
    setShow('all')
    searchRef.current?.focus()
  }

  return (
    <section className={`page${panel ? ' has-panel' : ''}`} aria-labelledby="page-title">
      <div className="page-main">
        <header className="page-header">
          <div className="page-heading">
            <PageTitle>{t.routes.applications}</PageTitle>
            {data && (
              <p className="page-count">
                {shown.length === apps.length ? t.apps.count(apps.length) : t.apps.countOf(shown.length, apps.length)}
                {measured < matching.length && <span className="page-count-note">{t.apps.measuring(measured, matching.length)}</span>}
              </p>
            )}
          </div>
          <RefreshButton onClick={reload} busy={loading} />
        </header>

        {system && <p className="note page-note">{t.apps.platformNote[system.platform]}</p>}
        {data && !data.complete && (
          <Banner tone="warning" icon={CircleAlert}>
            {t.apps.incomplete}
          </Banner>
        )}
        {failure && <ErrorNote failure={failure} onRetry={reload} />}

        {data && apps.length > 0 && (
          <div className="toolbar">
            <label className="search">
              <Search {...ICON} />
              <span className="visually-hidden">{t.apps.searchLabel}</span>
              <input
                ref={searchRef}
                type="search"
                data-search
                placeholder={t.apps.search}
                value={query}
                onChange={(event) => setQuery(event.target.value)}
              />
            </label>
            <label className="select">
              <span className="visually-hidden">{t.apps.sourceFilter}</span>
              <select value={source} onChange={(event) => setSource(event.target.value as InstallSource | 'all')}>
                <option value="all">{t.apps.allSources}</option>
                {sources.map((s) => (
                  <option key={s} value={s}>
                    {t.source[s]}
                  </option>
                ))}
              </select>
            </label>
            <label className="select">
              <span className="visually-hidden">{t.apps.show.label}</span>
              <select data-show value={show} onChange={(event) => setShow(SHOWS.find((s) => s === event.target.value) ?? 'all')}>
                {SHOWS.map((s) => (
                  <option key={s} value={s}>
                    {t.apps.show[s]}
                  </option>
                ))}
              </select>
            </label>
            <label className="select">
              <span className="visually-hidden">{t.apps.sort.label}</span>
              <select data-sort value={orderId(order)} onChange={(event) => setOrder(orderOf(event.target.value))}>
                {SORT_ORDERS.map((o) => (
                  <option key={orderId(o)} value={orderId(o)}>
                    {t.apps.sort.order[orderId(o)]}
                  </option>
                ))}
              </select>
            </label>
          </div>
        )}

        {!data && loading && <LoadingRows />}
        {data && apps.length === 0 && (
          <StateBlock icon={PackageSearch} heading={t.apps.empty} />
        )}
        {data && apps.length > 0 && shown.length === 0 && (
          <StateBlock
            icon={Search}
            heading={t.apps.noMatch}
            action={
              <button type="button" className="button" onClick={clearFilters}>
                {t.apps.clearFilters}
              </button>
            }
          />
        )}
        {shown.length > 0 && (
          <div className="table-wrap">
            <table className="table" aria-label={t.apps.tableLabel}>
              <thead>
                <tr>
                  <th scope="col" aria-sort={sortSaid(order, 'name')}>
                    <SortHead label={t.apps.col.name} column="name" order={order} onSort={setOrder} />
                  </th>
                  <th scope="col" className="col-version">
                    {t.apps.col.version}
                  </th>
                  <th scope="col" className="col-source">
                    {t.apps.col.source}
                  </th>
                  <th scope="col" className="col-size col-size-app" aria-sort={sortSaid(order, 'size')}>
                    <SortHead label={t.apps.col.size} column="size" order={order} onSort={setOrder} />
                  </th>
                  <th scope="col" className="col-status">
                    {t.apps.col.status}
                  </th>
                </tr>
              </thead>
              <tbody onKeyDown={keys.onKeyDown}>
                {shown.map((app, index) => {
                  const key = keyOf(app.key)
                  const blocker = app.blockers[0]
                  return (
                    <tr
                      key={key}
                      {...keys.rowProps(index)}
                      className="row-open"
                      aria-current={key === openKey ? 'true' : undefined}
                      onClick={() => openApp(key)}
                    >
                      <th scope="row">
                        <span className="with-icon">
                          <AppIcon app={app.key} name={app.name} size="row" />
                          <span className="with-icon-text">
                            <span className="cell-title">{app.name}</span>
                            <span className="cell-sub">{app.publisher ?? t.common.noPublisher}</span>
                          </span>
                        </span>
                      </th>
                      <td className="col-version num">{app.version ?? ''}</td>
                      <td className="col-source">{sourceText(app)}</td>
                      <td className="col-size col-size-app num">
                        <AppSizeCell app={app.key} />
                      </td>
                      <td className="col-status">
                        {blocker && (
                          <Badge tone="neutral" icon={BLOCKER_ICON[blocker]}>
                            {t.blocker.short[blocker]}
                          </Badge>
                        )}
                      </td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </div>
        )}
      </div>

      {panel === 'detail' && open && (
        <Detail
          app={open}
          reason={blockedReason(core)}
          detail={onSystem ? (detail ?? { is: 'asking' }) : null}
          keeps={keeps && keeps.key === openKey ? keeps.view : null}
          purge={purge}
          onPurge={setPurge}
          access={runner.run.is === 'failed' ? accessGapOf(runner.run.failure) : null}
          settingsNote={settingsNote}
          onOpenSettings={(gap) => void openSettings(gap)}
          planning={runner.run.is === 'planning'}
          note={
            runner.run.is === 'declined'
              ? t.job.declined
              : runner.run.is === 'failed'
                ? runner.run.failure.code === 'blocked' && runner.run.failure.detail
                  ? (t.blocker.sentence[runner.run.failure.detail as BlockReason] ?? failureText(runner.run.failure))
                  : failureText(runner.run.failure)
                : null
          }
          noteIsError={runner.run.is === 'failed'}
          onClose={closeDetail}
          onUninstall={() => void uninstall(open)}
        />
      )}
      {panel === 'job' && runner.run.is === 'waiting' && (
        <aside className="panel" aria-label={t.apps.detail.heading}>
          <PlanWait
            plan={runner.run.plan}
            job={core.state?.job ?? null}
            title={subject?.name ?? runner.run.plan.app?.name ?? t.job.kind.uninstall}
          >
            <ol className="stages" aria-label={t.apps.stagesLabel}>
              {UNINSTALL_STAGES.map((stage, index) => {
                const at = UNINSTALL_STAGES.indexOf(core.state?.job?.stage ?? 'purge')
                return (
                  <li key={stage} className={index < at ? 'stage-done' : undefined} aria-current={index === at ? 'step' : undefined}>
                    {t.job.stageShort[stage]}
                  </li>
                )
              })}
            </ol>
          </PlanWait>
        </aside>
      )}
      {panel === 'job' && runner.run.is === 'result' && runner.run.result.kind === 'uninstall' && (
        <aside className="panel" aria-label={t.apps.detail.heading}>
          <UninstallOutcome
            result={runner.run.result}
            name={subject?.name ?? runner.run.result.app.name ?? runner.run.result.app.key.id}
            onLeftovers={onLeftovers}
            onDone={closeDetail}
          />
        </aside>
      )}
    </section>
  )
}

function Detail({
  app,
  reason,
  detail,
  keeps,
  purge,
  onPurge,
  access,
  settingsNote,
  onOpenSettings,
  planning,
  note,
  noteIsError,
  onClose,
  onUninstall,
}: {
  app: AppEntry
  reason: string | null
  /** Null in sample mode: the list says all there is. */
  detail: DetailState | null
  /** What the application keeps on this computer, when that was measured. Null: nothing is said about it. */
  keeps: AppDataView | null
  purge: boolean
  onPurge: (on: boolean) => void
  /** The permission the system found missing in the uninstall that just failed. */
  access: AccessGap | null
  settingsNote: string
  onOpenSettings: (gap: AccessGap) => void
  planning: boolean
  note: string | null
  noteIsError: boolean
  onClose: () => void
  onUninstall: () => void
}) {
  const [status, say] = useStatus()
  const headingRef = useRef<HTMLHeadingElement>(null)
  useEffect(() => {
    headingRef.current?.focus({ preventScroll: true })
  }, [app.key.id, app.key.source, app.key.scope])
  const known = detail?.is === 'ready' ? detail.detail : null
  // On a real system the adapter's reasons are the finer ones. They never disagree with the blockers.
  const reasons = known && known.readOnly.length > 0 ? known.readOnly.map(readOnlyLine) : null
  const blocked = app.blockers.length > 0 || reasons !== null
  // Nothing is offered before the adapter has answered.
  const unanswered = detail !== null && detail.is !== 'ready'
  const why = blocked ? null : reason

  return (
    <aside className="panel" aria-labelledby="detail-title">
      <div className="panel-top">
        <button type="button" className="button quiet panel-back" onClick={onClose}>
          <ArrowLeft {...ICON} />
          {t.apps.detail.backToList}
        </button>
        <button
          type="button"
          className="icon-button panel-close"
          onClick={onClose}
          aria-label={t.apps.detail.close}
          title={t.apps.detail.close}
        >
          <X {...ICON} />
        </button>
      </div>
      <div className="with-icon panel-title">
        <AppIcon app={app.key} name={app.name} size="panel" />
        <h2 id="detail-title" ref={headingRef} tabIndex={-1}>
          {app.name}
        </h2>
      </div>
      <dl className="facts">
        <div>
          <dt>{t.apps.detail.publisher}</dt>
          <dd>{app.publisher ?? t.common.noPublisher}</dd>
        </div>
        <div>
          <dt>{t.apps.detail.version}</dt>
          <dd className="num">{app.version ?? t.common.unknownVersion}</dd>
        </div>
        <div>
          <dt>{t.apps.detail.identifier}</dt>
          <dd className="fact-copy">
            <PathText>{app.key.id}</PathText>
            <button
              type="button"
              className="icon-button"
              aria-label={t.apps.detail.copyIdentifier}
              title={t.apps.detail.copyIdentifier}
              onClick={async () => (await copyText(app.key.id)) && say(t.apps.detail.identifierCopied)}
            >
              <Copy {...ICON} />
            </button>
          </dd>
        </div>
        <div>
          <dt>{t.apps.detail.source}</dt>
          <dd>{t.source[app.key.source]}</dd>
        </div>
        <div>
          <dt>{t.apps.detail.scope}</dt>
          <dd>{installedForText(app)}</dd>
        </div>
        {known?.location && (
          <div>
            <dt>{t.apps.detail.location}</dt>
            <dd>
              <PathText>{known.location}</PathText>
            </dd>
          </div>
        )}
        <div>
          <dt>{t.apps.detail.size}</dt>
          <dd className="num fact-size">
            <AppSizeFact app={app.key} />
          </dd>
        </div>
        <div>
          <dt>{t.apps.detail.installed}</dt>
          <dd className="num">{formatInstalled(app.installed) ?? t.size.notKnown}</dd>
        </div>
        {keeps && keeps.places.length > 0 && (
          <div>
            <dt>{t.apps.detail.data.heading}</dt>
            <dd className="num">
              {t.apps.detail.data.summary(
                sizeText({ bytes: keeps.totalBytes, complete: keeps.complete }) ?? '',
                keeps.places.length,
              )}
            </dd>
          </div>
        )}
      </dl>
      {/* For reading only: nothing here can be chosen. The choice comes after the uninstall, under Leftovers. */}
      {keeps && keeps.places.length > 0 && (
        <div className="keeps">
          <ul className="keeps-places" aria-label={t.apps.detail.data.listLabel}>
            {keeps.places.map((place) => (
              <li key={place.displayPath}>
                <PathText>{place.displayPath}</PathText>
                <span className="keeps-size num">{place.bytes === null ? t.common.notMeasured : formatBytes(place.bytes)}</span>
              </li>
            ))}
          </ul>
          <p className="note">{t.apps.detail.data.note}</p>
        </div>
      )}
      {keeps && keeps.places.length === 0 && <p className="note">{t.apps.detail.data.none}</p>}
      <p className="visually-hidden" role="status">
        {status}
      </p>

      {detail?.is === 'asking' && (
        <p className="note" role="status" aria-busy="true">
          {t.apps.detail.asking}
        </p>
      )}
      {detail?.is === 'failed' && <ErrorNote failure={detail.failure} />}
      {blocked ? (
        <>
          {reasons && <p className="side-heading">{t.apps.detail.listedOnly}</p>}
          <ul className="blockers" id="uninstall-why">
            {reasons
              ? reasons.map(({ key, icon: Icon, text }) => (
                  <li key={key}>
                    <Icon {...ICON} />
                    <span>{text}</span>
                  </li>
                ))
              : app.blockers.map((blocker) => {
                  const Icon = BLOCKER_ICON[blocker]
                  return (
                    <li key={blocker}>
                      <Icon {...ICON} />
                      <span>{t.blocker.sentence[blocker]}</span>
                    </li>
                  )
                })}
          </ul>
        </>
      ) : (
        !unanswered && <p className="note">{known?.method ? t.method[known.method] : t.apps.detail.whatHappens}</p>
      )}
      {!blocked && known?.method === 'apt-remove' && (
        <label className="check-line">
          <input
            type="checkbox"
            checked={purge}
            disabled={planning}
            aria-labelledby="purge-title"
            aria-describedby="purge-hint"
            onChange={(event) => onPurge(event.target.checked)}
          />
          <span>
            <span className="check-title" id="purge-title">
              {t.apps.detail.purge}
            </span>
            <span className="note" id="purge-hint">
              {t.apps.detail.purgeHint}
            </span>
          </span>
        </label>
      )}

      <div className="panel-actions stay">
        <button
          type="button"
          data-run-opener
          className="button primary"
          disabled={blocked || why !== null || planning || unanswered}
          aria-describedby={blocked || why ? 'uninstall-why' : undefined}
          onClick={onUninstall}
        >
          {t.apps.detail.uninstall}
        </button>
        {why && (
          <p className="note" id="uninstall-why">
            {why}
          </p>
        )}
      </div>
      {access ? (
        <div className="access" role="alert">
          <p className="inline-note tone-danger">{t.access.notRemoved}</p>
          <p className="note">{t.access.explain[access]}</p>
          <div className="panel-actions row">
            <button type="button" className="button" onClick={() => onOpenSettings(access)}>
              {t.access.openSettings}
            </button>
            <button type="button" className="button" disabled={planning} onClick={onUninstall}>
              {t.common.tryAgain}
            </button>
          </div>
          {settingsNote && (
            <p className="note" role="status">
              {settingsNote}
            </p>
          )}
        </div>
      ) : (
        note && (
          <p className={noteIsError ? 'inline-note tone-danger' : 'inline-note'} role={noteIsError ? 'alert' : 'status'}>
            {note}
          </p>
        )
      )}
    </aside>
  )
}

/** "Verified removed" is said only with the proof. Everything else is worded as what it is. */
function UninstallOutcome({
  result,
  name,
  onLeftovers,
  onDone,
}: {
  result: UninstallResult
  name: string
  onLeftovers: (removal: JobId) => void
  onDone: () => void
}) {
  if (result.verifiedRemoved) {
    return (
      <section className="result">
        <ResultHeading tone="success" icon={CircleCheck}>
          {t.apps.result.verified}
        </ResultHeading>
        <div className="with-icon">
          <AppIcon app={result.app.key} name={name} size="result" />
          <p className="result-name">{name}</p>
        </div>
        <p>{t.apps.result.verifiedBody(name)}</p>
        <div className="panel-actions row">
          <button type="button" className="button primary" onClick={() => onLeftovers(result.job)}>
            {t.apps.result.lookForLeftovers}
          </button>
          <button type="button" className="button" onClick={onDone}>
            {t.common.done}
          </button>
        </div>
      </section>
    )
  }
  const reason = result.reason
  const notVerified =
    reason?.kind === 'not-removed' &&
    (reason.code === 'needs-restart' || reason.code === 'still-installed' || reason.code === 'inventory-incomplete')
  const sentence =
    reason?.kind === 'not-removed'
      ? t.apps.result.reason[reason.code]
      : reason?.kind === 'blocked'
        ? t.blocker.sentence[reason.code]
        : t.apps.result.unknownReason
  return (
    <section className="result">
      <ResultHeading tone={notVerified ? 'warning' : 'danger'} icon={CircleAlert}>
        {notVerified ? t.apps.result.notVerified : t.apps.result.notRemoved}
      </ResultHeading>
      <div className="with-icon">
        <AppIcon app={result.app.key} name={name} size="result" />
        <p className="result-name">{name}</p>
      </div>
      <p>{sentence}</p>
      {reason?.kind === 'blocked' && <p>{t.apps.result.blocked}</p>}
      {result.native?.outcome === 'failed' && (
        <div className="said">
          <p className="said-label">{t.apps.result.uninstallerSaid}</p>
          {result.native.exitCode !== null && <p className="path">{t.apps.result.exitCode(result.native.exitCode)}</p>}
          <p className="path">{result.native.message}</p>
        </div>
      )}
      <p className="note">{t.apps.result.noLeftovers}</p>
      <div className="panel-actions row">
        <button type="button" className="button" onClick={onDone}>
          {t.common.done}
        </button>
      </div>
    </section>
  )
}
