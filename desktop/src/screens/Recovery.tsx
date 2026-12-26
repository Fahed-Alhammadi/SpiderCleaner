import { useState } from 'react'
import { AlertTriangle, ArchiveRestore, CircleCheck, CircleDashed, Info } from 'lucide-react'
import { AppIcon } from '../AppIcon'
import { blockedReason, useLoad, useRunner, type Core } from '../core'
import { formatBytes, formatDate, isoTime } from '../format'
import { MAX_PURGE_ITEMS, type EntryState, type ItemId, type JobResult, type PlanView, type RecoveryEntry } from '../ipc'
import { t } from '../text'
import {
  ActionLines,
  Badge,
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
  useRowKeys,
} from '../ui'

const UNFINISHED: EntryState[] = ['intended', 'moved', 'restore-intended', 'purge-intended']
const canChoose = (item: RecoveryEntry) => item.state === 'committed' || item.state === 'needs-attention'

export function Recovery({ core, tick }: { core: Core; tick: number }) {
  const { ipc } = core
  const { data, failure, loading, reload } = useLoad(() => ipc.listRecovery(), tick)
  const [selected, setSelected] = useState<Set<ItemId>>(new Set())
  const runner = useRunner(core)
  const run = runner.run

  const items = data?.items ?? []
  const readOnlyList = data?.source === 'manifests'

  const chosen = items.filter((item) => selected.has(item.item) && canChoose(item))
  const allCommitted = chosen.length > 0 && chosen.every((item) => item.state === 'committed')
  const allAttention = chosen.length > 0 && chosen.every((item) => item.state === 'needs-attention')
  // The confirmation of a delete names every item, so one delete takes only so many.
  const tooManyToDelete = (allCommitted || allAttention) && chosen.length > MAX_PURGE_ITEMS
  const reason = readOnlyList ? t.disabled.journalDamaged : blockedReason(core)
  const busy = run.is === 'planning' || run.is === 'waiting'
  const totalBytes = items.reduce((sum, item) => sum + item.bytes, 0)

  const toggle = (item: RecoveryEntry) => {
    if (!canChoose(item) || readOnlyList) return
    setSelected((old) => {
      const next = new Set(old)
      if (next.has(item.item)) next.delete(item.item)
      else next.add(item.item)
      return next
    })
  }
  const keys = useRowKeys(items.length, undefined, (index) => toggle(items[index]!))

  const start = async (makePlan: (ids: ItemId[]) => Promise<PlanView>, ids = chosen.map((item) => item.item)) => {
    const end = await runner.start(() => makePlan(ids))
    if (end.is === 'result' || end.is === 'failed') {
      setSelected(new Set())
      reload()
    }
  }

  const finish = () => {
    runner.reset()
    reload()
  }

  const selectable = items.filter(canChoose)
  const allSelected = selectable.length > 0 && selectable.every((item) => selected.has(item.item))
  const report = core.rebuilt

  return (
    <section className="page" aria-labelledby="page-title">
      <div className="page-main">
        <header className="page-header">
          <div className="page-heading">
            <PageTitle>{t.routes.recovery}</PageTitle>
            {data && items.length > 0 && (
              <p className="page-count">{t.recovery.header(items.length, formatBytes(totalBytes))}</p>
            )}
          </div>
          <RefreshButton onClick={reload} busy={loading} />
        </header>

        {report?.journalRebuilt && (
          <div className="notice tone-success" role="status">
            <CircleCheck size={16} strokeWidth={1.75} aria-hidden="true" />
            <div>
              <p className="notice-title">{t.recovery.rebuilt.heading}</p>
              <p>{t.recovery.rebuilt.keptAs(report.journalRebuilt.keptAs)}</p>
              <p>{t.recovery.rebuilt.adopted(report.adopted.length)}</p>
              <p>{t.recovery.rebuilt.orphans(report.orphans.length)}</p>
            </div>
          </div>
        )}
        {readOnlyList && (
          <Banner tone="warning" icon={AlertTriangle}>
            {t.recovery.manifests}
          </Banner>
        )}
        {failure && <ErrorNote failure={failure} onRetry={reload} />}

        {run.is === 'waiting' && (
          <PlanWait plan={run.plan} job={core.state?.job ?? null} title={t.job.kind[run.plan.kind]} />
        )}
        {run.is === 'result' && run.result.kind !== 'uninstall' && run.result.kind !== 'cleanup' && (
          <ResultPanel
            kind={run.result.kind}
            plan={run.plan}
            result={run.result}
            reason={reason}
            onReview={(ids) => void start((list) => ipc.planPurgeChanged(list), ids)}
            onDone={finish}
          />
        )}

        {run.is !== 'waiting' && run.is !== 'result' && (
          <>
            {run.is === 'failed' && <ErrorNote failure={run.failure} />}
            {run.is === 'declined' && (
              <p className="inline-note" role="status">
                {t.job.declined}
              </p>
            )}
            {!data && loading && <LoadingRows />}
            {data && items.length === 0 && (
              <StateBlock icon={ArchiveRestore} heading={t.recovery.emptyHeading}>
                <p>{t.recovery.empty}</p>
              </StateBlock>
            )}
            {items.length > 0 && (
              <>
                <div className="table-wrap">
                  <table className="table wide" aria-label={t.recovery.tableLabel}>
                    <thead>
                      <tr>
                        <th scope="col" className="col-check">
                          <span className="visually-hidden">{t.recovery.chooseColumn}</span>
                          {!readOnlyList && (
                            <input
                              type="checkbox"
                              aria-label={t.recovery.selectAll}
                              title={t.recovery.selectAll}
                              checked={allSelected}
                              disabled={selectable.length === 0}
                              onChange={() =>
                                setSelected(allSelected ? new Set() : new Set(selectable.map((item) => item.item)))
                              }
                            />
                          )}
                        </th>
                        <th scope="col">{t.recovery.col.place}</th>
                        <th scope="col" className="col-app">
                          {t.recovery.col.app}
                        </th>
                        <th scope="col" className="col-category">
                          {t.recovery.col.category}
                        </th>
                        <th scope="col" className="col-size">
                          {t.recovery.col.size}
                        </th>
                        <th scope="col" className="col-date">
                          {t.recovery.col.moved}
                        </th>
                        <th scope="col" className="col-state">
                          {t.recovery.col.state}
                        </th>
                      </tr>
                    </thead>
                    <tbody onKeyDown={keys.onKeyDown}>
                      {items.map((item, index) => {
                        const isSelected = selected.has(item.item)
                        const attention = item.state === 'needs-attention'
                        const unfinished = UNFINISHED.includes(item.state)
                        return (
                          <tr
                            key={item.item}
                            {...keys.rowProps(index)}
                            className={isSelected ? 'row-selected' : undefined}
                          >
                            <td className="col-check">
                              {canChoose(item) && !readOnlyList && (
                                <input
                                  type="checkbox"
                                  tabIndex={-1}
                                  aria-label={t.recovery.selectLabel(item.displayPath)}
                                  checked={isSelected}
                                  onChange={() => toggle(item)}
                                />
                              )}
                            </td>
                            <th scope="row">
                              <PathText>{item.displayPath}</PathText>
                              {attention && isSelected && <span className="cell-note">{t.recovery.attentionNote}</span>}
                              {unfinished && <span className="cell-note">{t.recovery.unfinishedNote}</span>}
                            </th>
                            <td className="col-app">
                              <span className="with-icon">
                                <AppIcon app={item.app} name={item.appName ?? item.app.id} size="row" />
                                <span className="with-icon-text">{item.appName ?? <PathText>{item.app.id}</PathText>}</span>
                              </span>
                            </td>
                            <td className="col-category">{t.category[item.category]}</td>
                            <td className="col-size num">{formatBytes(item.bytes)}</td>
                            <td className="col-date">
                              <time dateTime={isoTime(item.quarantinedAtMs)}>{formatDate(item.quarantinedAtMs)}</time>
                            </td>
                            <td className="col-state">
                              {attention && (
                                <Badge tone="warning" icon={AlertTriangle}>
                                  {t.recovery.state.attention}
                                </Badge>
                              )}
                              {unfinished && (
                                <Badge tone="info" icon={CircleDashed}>
                                  {t.recovery.state.unfinished}
                                </Badge>
                              )}
                              {!attention && !unfinished && item.state !== 'committed' && (
                                <Badge tone="neutral" icon={Info}>
                                  {t.recovery.stateLabel[item.state]}
                                </Badge>
                              )}
                            </td>
                          </tr>
                        )
                      })}
                    </tbody>
                  </table>
                </div>
                {!readOnlyList && (
                  <footer className="action-bar">
                    <div className="action-bar-text">
                      <p className="action-bar-count" role="status">
                        {chosen.length === 0 ? t.recovery.noneChosen : t.recovery.chosen(chosen.length)}
                      </p>
                      {(reason || (chosen.length > 0 && !allCommitted && !allAttention)) && (
                        <p className="note" id="recovery-note">
                          {reason ?? t.recovery.mixedHint}
                        </p>
                      )}
                      {!reason && tooManyToDelete && (
                        <p className="note" id="recovery-delete-note">
                          {t.recovery.tooManyToDelete(MAX_PURGE_ITEMS)}
                        </p>
                      )}
                    </div>
                    <div className="action-bar-buttons">
                      <button
                        type="button"
                        className="button"
                        data-run-opener
                        disabled={chosen.length === 0 || reason !== null || busy}
                        onClick={() => void start((ids) => ipc.planRestore(ids))}
                      >
                        {t.recovery.restore}
                      </button>
                      {allAttention ? (
                        <button
                          type="button"
                          className="button danger"
                          disabled={reason !== null || busy || tooManyToDelete}
                          aria-describedby={tooManyToDelete ? 'recovery-delete-note' : undefined}
                          onClick={() => void start((ids) => ipc.planPurgeChanged(ids))}
                        >
                          {t.recovery.purgeChanged}
                        </button>
                      ) : (
                        <button
                          type="button"
                          className="button danger"
                          disabled={!allCommitted || reason !== null || busy || tooManyToDelete}
                          aria-describedby={tooManyToDelete ? 'recovery-delete-note' : undefined}
                          onClick={() => void start((ids) => ipc.planPurge(ids))}
                        >
                          {t.recovery.purge}
                        </button>
                      )}
                    </div>
                  </footer>
                )}
              </>
            )}
            {data && data.orphans.length > 0 && (
              <div className="orphans">
                <p>{t.recovery.orphans(data.orphans.length)}</p>
                <ul>
                  {data.orphans.map((name) => (
                    <li key={name} className="path">
                      {name}
                    </li>
                  ))}
                </ul>
              </div>
            )}
            {readOnlyList && data.unreadable.length > 0 && (
              <div className="orphans">
                <p>{t.recovery.unreadable(data.unreadable.length)}</p>
                <ul>
                  {data.unreadable.map((name) => (
                    <li key={name} className="path">
                      {name}
                    </li>
                  ))}
                </ul>
              </div>
            )}
          </>
        )}
      </div>
    </section>
  )
}

function ResultPanel({
  kind,
  plan,
  result,
  reason,
  onReview,
  onDone,
}: {
  kind: 'restore' | 'purge'
  plan: PlanView
  result: Extract<JobResult, { kind: 'restore' | 'purge' }>
  reason: string | null
  onReview: (items: ItemId[]) => void
  onDone: () => void
}) {
  // A purge skips what is not as it was moved in. Those items can be reviewed and deleted as they are now.
  const stale = result.actions
    .filter((a) => a.action === 'purge' && a.result === 'skipped' && a.reason?.kind === 'skip' && a.reason.code === 'stale')
    .map((a) => a.item ?? (plan.actions[a.index] as { item?: ItemId } | undefined)?.item)
    .filter((id): id is ItemId => typeof id === 'string')
  const total = result.actions.length
  return (
    <section className="result">
      <ResultHeading {...outcomeLook(result.outcome)}>{t.recovery.result[kind][result.outcome]}</ResultHeading>
      <p>{kind === 'restore' ? t.recovery.result.restored(result.done, total) : t.recovery.result.purged(result.done, total)}</p>
      <ActionLines actions={result.actions} plan={plan} />
      <div className="panel-actions row">
        {stale.length > 0 && (
          <button type="button" className="button danger" disabled={reason !== null} onClick={() => onReview(stale)}>
            {t.recovery.result.reviewChanged}
          </button>
        )}
        <button type="button" className="button" onClick={onDone}>
          {t.common.done}
        </button>
      </div>
    </section>
  )
}
