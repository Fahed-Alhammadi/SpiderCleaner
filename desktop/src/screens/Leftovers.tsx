import { useCallback, useEffect, useRef, useState } from 'react'
import { ArchiveRestore, CircleAlert, EyeOff, FolderLock, FolderSearch, PackageCheck, ScanSearch } from 'lucide-react'
import { AppIcon } from '../AppIcon'
import { blockedReason, toFailure, useLoad, useRunner, type Core, type Failure } from '../core'
import { formatBytes, formatDate, isoTime } from '../format'
import type { AccessGap, CandidateId, CandidateView, JobId, RemovedApp, ScanView } from '../ipc'
import { t } from '../text'
import {
  ActionLines,
  Banner,
  ErrorNote,
  LoadingRows,
  outcomeLook,
  PageTitle,
  PathText,
  PlanWait,
  RefreshButton,
  ResultHeading,
  StateBlock,
} from '../ui'

type GroupId = 'transient' | 'appData' | 'uncertain' | 'protected'
const GROUPS: GroupId[] = ['transient', 'appData', 'uncertain', 'protected']

function groupOf(candidate: CandidateView): GroupId {
  switch (candidate.class) {
    case 'verified-transient':
      return 'transient'
    case 'verified-app-data':
      return 'appData'
    case 'protected':
      return 'protected'
    default:
      return 'uncertain'
  }
}

/** Why a row is listed, and for a row that cannot be chosen, why not. Always visible text. */
function whyLines(candidate: CandidateView): string[] {
  // Windows: the proof is the folder the entry named, not a name made from an identifier.
  if (candidate.selectable) {
    return [candidate.place === 'win-install-folder' ? t.leftovers.why.installFolder : t.leftovers.why.verified]
  }
  const lines: string[] = []
  const { identity, inspectionComplete, contradictions } = candidate.evidence
  const byName = candidate.place === 'win-roaming-app-data' || candidate.place === 'win-local-app-data'
  if (byName) lines.push(t.leftovers.why.knownName)
  else if (identity === 'supporting') lines.push(t.leftovers.why.supporting)
  else if (identity === 'weak') lines.push(t.leftovers.why.weak)
  else if (identity === 'none') lines.push(t.leftovers.why.none)
  if (!inspectionComplete) lines.push(t.leftovers.why.incomplete)
  for (const contradiction of contradictions) lines.push(t.leftovers.contradiction[contradiction])
  if (candidate.blocked) lines.push(t.skip[candidate.blocked])
  if (lines.length === 0) lines.push(t.leftovers.why.incomplete)
  return lines
}

export function Leftovers({
  core,
  tick,
  initialRemoval,
  onRecovery,
}: {
  core: Core
  tick: number
  initialRemoval: JobId | null
  onRecovery: () => void
}) {
  const { ipc } = core
  const removals = useLoad(() => ipc.listRemovals(), tick)
  const [chosen, setChosen] = useState<JobId | null>(initialRemoval)
  const [scan, setScan] = useState<ScanView | null>(null)
  const [scanning, setScanning] = useState(false)
  const [scanFailure, setScanFailure] = useState<Failure | null>(null)
  const [selected, setSelected] = useState<Set<CandidateId>>(new Set())
  const runner = useRunner(core)
  const scanSeq = useRef(0)
  const [settingsNote, setSettingsNote] = useState('')

  const openSettings = async (gap: AccessGap) => {
    try {
      await ipc.openSettings(gap)
      setSettingsNote(t.access.opening)
    } catch (error) {
      setSettingsNote(t.errors.byCode[toFailure(error).code ?? 'internal'])
    }
  }

  const doScan = useCallback(
    async (removal: JobId): Promise<ScanView | null> => {
      const seq = ++scanSeq.current
      setScanning(true)
      setScanFailure(null)
      try {
        const next = await ipc.scanLeftovers(removal)
        if (seq !== scanSeq.current) return null
        setScan(next)
        // Only what Rust marked: a verified cache and nothing else starts out chosen.
        setSelected(new Set(next.candidates.filter((c) => c.selectable && c.preselected).map((c) => c.id)))
        return next
      } catch (error) {
        if (seq === scanSeq.current) {
          setScan(null)
          setScanFailure(toFailure(error))
        }
        return null
      } finally {
        if (seq === scanSeq.current) setScanning(false)
      }
    },
    [ipc],
  )

  useEffect(() => {
    if (chosen) void doScan(chosen)
  }, [chosen, doScan, tick])

  const choose = (removal: RemovedApp) => {
    if (!removal.canScan) return
    runner.reset()
    setChosen(removal.job)
  }

  const move = async () => {
    if (!scan) return
    const ids = scan.candidates.filter((c) => selected.has(c.id)).map((c) => c.id)
    let end = await runner.start(() => ipc.planCleanup(scan.id, ids))
    if (end.is === 'failed' && end.failure.code === 'unknown-scan' && chosen) {
      // The scan is gone on the Rust side. Look once more, and keep what is still there chosen.
      const fresh = await doScan(chosen)
      if (!fresh) return
      const wanted = new Set(scan.candidates.filter((c) => selected.has(c.id)).map((c) => c.path.join('/')))
      const again = fresh.candidates.filter((c) => c.selectable && wanted.has(c.path.join('/')))
      setSelected(new Set(again.map((c) => c.id)))
      if (again.length === 0) return
      end = await runner.start(() => ipc.planCleanup(fresh.id, again.map((c) => c.id)))
    }
  }

  const finish = () => {
    runner.reset()
    if (chosen) void doScan(chosen)
  }

  const list = removals.data?.removed ?? []
  const reason = blockedReason(core)
  const selectedBytes = scan
    ? scan.candidates.filter((c) => selected.has(c.id)).reduce((sum, c) => sum + (c.bytes ?? 0), 0)
    : 0
  const run = runner.run

  return (
    <section className="page" aria-labelledby="page-title">
      <div className="page-main">
        <header className="page-header">
          <div className="page-heading">
            <PageTitle>{t.routes.leftovers}</PageTitle>
          </div>
          <RefreshButton onClick={removals.reload} busy={removals.loading} />
        </header>
        {removals.failure && <ErrorNote failure={removals.failure} onRetry={removals.reload} />}
        {!removals.data && removals.loading && <LoadingRows />}
        {removals.data && list.length === 0 && (
          <StateBlock icon={PackageCheck} heading={t.leftovers.emptyHeading}>
            <p>{t.leftovers.empty}</p>
          </StateBlock>
        )}
        {list.length > 0 && (
          <div className="split">
            <div className="split-side">
              <h2 className="side-heading" id="removed-heading">
                {t.leftovers.removedHeading}
              </h2>
              <ul className="pick" aria-labelledby="removed-heading">
                {list.map((removal) => (
                  <li key={removal.job}>
                    <button
                      type="button"
                      className="pick-item"
                      aria-current={removal.job === chosen ? 'true' : undefined}
                      disabled={!removal.canScan || run.is === 'planning' || run.is === 'waiting'}
                      aria-describedby={removal.canScan ? undefined : `cannot-${removal.job}`}
                      onClick={() => choose(removal)}
                    >
                      <span className="with-icon">
                        <AppIcon app={removal.app} name={removal.name} size="row" />
                        <span className="with-icon-text">
                          <span className="cell-title">{removal.name}</span>
                          <span className="cell-sub">
                            <time dateTime={isoTime(removal.verifiedAtMs)}>
                              {t.leftovers.verifiedOn(formatDate(removal.verifiedAtMs))}
                            </time>
                          </span>
                        </span>
                      </span>
                    </button>
                    {!removal.canScan && (
                      <p className="pick-note" id={`cannot-${removal.job}`}>
                        {t.leftovers.cannotScan}
                      </p>
                    )}
                  </li>
                ))}
              </ul>
            </div>

            <div className="split-main">
              {run.is === 'waiting' && (
                <PlanWait plan={run.plan} job={core.state?.job ?? null} title={t.job.kind.cleanup} />
              )}
              {run.is === 'result' && run.result.kind === 'cleanup' && (
                <section className="result">
                  <ResultHeading {...outcomeLook(run.result.outcome)}>
                    {t.leftovers.result.heading[run.result.outcome]}
                  </ResultHeading>
                  <p>{t.leftovers.result.moved(run.result.done, run.result.actions.length)}</p>
                  <ActionLines actions={run.result.actions} plan={run.plan} />
                  {run.result.outcome === 'completed' && <p className="note">{t.leftovers.moveNote}</p>}
                  <div className="panel-actions row">
                    {/* Only when this job put something there. After "Nothing was moved" there is nothing to open. */}
                    {run.result.done > 0 && (
                      <button type="button" className="button" onClick={onRecovery}>
                        <ArchiveRestore size={16} strokeWidth={1.75} aria-hidden="true" />
                        {t.leftovers.result.openRecovery}
                      </button>
                    )}
                    <button type="button" className="button" onClick={finish}>
                      {t.common.done}
                    </button>
                  </div>
                </section>
              )}
              {run.is !== 'waiting' && run.is !== 'result' && (
                <>
                  {!chosen && (
                    <StateBlock icon={ScanSearch} heading={t.leftovers.chooseHeading}>
                      <p>{t.leftovers.choose}</p>
                    </StateBlock>
                  )}
                  {chosen && scanning && !scan && <LoadingRows rows={4} />}
                  {chosen && scanFailure && scanFailure.code === 'not-removed' && (
                    <StateBlock icon={CircleAlert} heading={t.leftovers.installedAgain} tone="warning" />
                  )}
                  {chosen && scanFailure && scanFailure.code !== 'not-removed' && (
                    <ErrorNote failure={scanFailure} onRetry={() => void doScan(chosen)} />
                  )}
                  {scan && scan.unreadable.length > 0 && (
                    <section className="unreadable" aria-labelledby="unreadable-heading">
                      <h2 className="scan-heading" id="unreadable-heading">
                        {t.leftovers.unreadableHeading}
                      </h2>
                      {scan.unreadable.map((place) => (
                        <Banner key={place.place} tone="warning" icon={EyeOff}>
                          {t.leftovers.unreadable(place.displayPath)}
                        </Banner>
                      ))}
                      {scan.accessGap && (
                        <>
                          <p className="note">{t.access.explain[scan.accessGap]}</p>
                          <div className="panel-actions row">
                            <button
                              type="button"
                              className="button"
                              onClick={() => scan.accessGap && void openSettings(scan.accessGap)}
                            >
                              {t.access.openSettings}
                            </button>
                            <button type="button" className="button" onClick={() => chosen && void doScan(chosen)}>
                              {t.leftovers.scanAgain}
                            </button>
                          </div>
                          {settingsNote && (
                            <p className="note" role="status">
                              {settingsNote}
                            </p>
                          )}
                        </>
                      )}
                    </section>
                  )}
                  {/* A folder the application named that lies where nothing is moved: told, never offered. */}
                  {scan && scan.outside.length > 0 && (
                    <section className="unreadable" aria-labelledby="outside-heading">
                      <h2 className="scan-heading" id="outside-heading">
                        {t.leftovers.outsideHeading}
                      </h2>
                      {scan.outside.map((folder) => (
                        <Banner key={folder.displayPath} tone="warning" icon={FolderLock}>
                          <span className="outside-path">{t.leftovers.outside(folder.displayPath)}</span>
                          <span className="outside-reason">{t.leftovers.outsideReason[folder.reason]}</span>
                        </Banner>
                      ))}
                    </section>
                  )}
                  {/* "No leftovers found" is said only when every place was read and nothing was named. */}
                  {scan &&
                    scan.candidates.length === 0 &&
                    scan.unreadable.length === 0 &&
                    scan.outside.length === 0 && (
                      <StateBlock icon={FolderSearch} heading={t.leftovers.noneHeading}>
                        <p>{t.leftovers.none}</p>
                      </StateBlock>
                    )}
                  {scan && scan.candidates.length > 0 && (
                    <>
                      <div className="with-icon scan-title">
                        <AppIcon app={scan.app.key} name={scan.app.name ?? scan.app.key.id} size="result" />
                        <h2 className="scan-heading">{t.leftovers.scanHeading(scan.app.name ?? scan.app.key.id)}</h2>
                      </div>
                      {run.is === 'failed' && <ErrorNote failure={run.failure} />}
                      {run.is === 'declined' && (
                        <p className="inline-note" role="status">
                          {t.job.declined}
                        </p>
                      )}
                      <div className="groups">
                        {GROUPS.map((group) => {
                          const rows = scan.candidates.filter((c) => groupOf(c) === group)
                          if (rows.length === 0) return null
                          const note =
                            group === 'appData'
                              ? t.leftovers.appDataNote
                              : group === 'uncertain'
                                ? t.leftovers.uncertainNote
                                : group === 'protected'
                                  ? t.leftovers.protectedNote
                                  : null
                          return (
                            <section key={group} className="group" aria-labelledby={`group-${group}`}>
                              <h3 id={`group-${group}`}>{t.leftovers.group[group]}</h3>
                              {note && <p className="note">{note}</p>}
                              <ul className="candidates">
                                {rows.map((candidate) => (
                                  <Candidate
                                    key={candidate.id}
                                    candidate={candidate}
                                    checked={selected.has(candidate.id)}
                                    onToggle={() =>
                                      setSelected((old) => {
                                        const next = new Set(old)
                                        if (next.has(candidate.id)) next.delete(candidate.id)
                                        else next.add(candidate.id)
                                        return next
                                      })
                                    }
                                  />
                                ))}
                              </ul>
                            </section>
                          )
                        })}
                      </div>
                      <footer className="action-bar">
                        <div className="action-bar-text">
                          <p className="action-bar-count" role="status">
                            {selected.size === 0
                              ? t.leftovers.noneChosen
                              : t.leftovers.chosen(selected.size, formatBytes(selectedBytes))}
                          </p>
                          <p className="note" id="move-note">
                            {!scan.cleanupAvailable ? t.leftovers.shownOnly : (reason ?? t.leftovers.moveNote)}
                          </p>
                        </div>
                        <button
                          type="button"
                          className="button primary"
                          data-run-opener
                          disabled={
                            selected.size === 0 || reason !== null || run.is === 'planning' || !scan.cleanupAvailable
                          }
                          aria-describedby="move-note"
                          onClick={() => void move()}
                        >
                          {t.leftovers.move}
                        </button>
                      </footer>
                    </>
                  )}
                </>
              )}
            </div>
          </div>
        )}
      </div>
    </section>
  )
}

function Candidate({
  candidate,
  checked,
  onToggle,
}: {
  candidate: CandidateView
  checked: boolean
  onToggle: () => void
}) {
  const meta = `${t.category[candidate.category]}, ${t.objectKind[candidate.kind]}`
  const body = (
    <>
      <PathText>{candidate.displayPath}</PathText>
      <span className="candidate-meta">{meta}</span>
      <span className="candidate-size num">
        {candidate.bytes === null ? t.common.notMeasured : formatBytes(candidate.bytes)}
      </span>
      <span className="candidate-why">
        {whyLines(candidate).map((line) => (
          <span key={line}>{line}</span>
        ))}
      </span>
    </>
  )
  if (!candidate.selectable) return <li className="candidate fixed">{body}</li>
  return (
    <li className="candidate">
      <label>
        <input
          type="checkbox"
          checked={checked}
          onChange={onToggle}
          aria-label={t.leftovers.selectLabel(candidate.displayPath)}
        />
        {body}
      </label>
    </li>
  )
}
