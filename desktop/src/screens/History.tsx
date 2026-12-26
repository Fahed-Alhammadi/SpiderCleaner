import { Fragment, useState } from 'react'
import { ChevronDown, ChevronRight, History as HistoryIcon } from 'lucide-react'
import { AppIcon } from '../AppIcon'
import { useLoad, type Core } from '../core'
import { formatDateTime, isoTime } from '../format'
import { SKIP_REASONS, type HistoryAction, type JobId, type SkipReason } from '../ipc'
import { t } from '../text'
import { ActionBadge, ErrorNote, LoadingRows, OutcomeBadge, PageTitle, PathText, RefreshButton, StateBlock } from '../ui'

/** A stored reason as a sentence. One the window has no sentence for is shown as it is, as plain text. */
function storedReason(action: HistoryAction): string | null {
  const reason = action.reason
  if (reason === null) return null
  if ((SKIP_REASONS as readonly string[]).includes(reason)) {
    return action.action === 'purge' && reason === 'stale' ? t.action.purgeStale : t.skip[reason as SkipReason]
  }
  return t.history.reason[reason] ?? reason
}

export function History({ core, tick }: { core: Core; tick: number }) {
  const { data, failure, loading, reload } = useLoad(() => core.ipc.listHistory(200), tick)
  const [open, setOpen] = useState<Set<JobId>>(new Set())
  const jobs = data?.jobs ?? []

  const toggle = (id: JobId) =>
    setOpen((old) => {
      const next = new Set(old)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })

  return (
    <section className="page" aria-labelledby="page-title">
      <div className="page-main">
        <header className="page-header">
          <div className="page-heading">
            <PageTitle>{t.routes.history}</PageTitle>
          </div>
          <RefreshButton onClick={reload} busy={loading} />
        </header>
        {failure && <ErrorNote failure={failure} onRetry={reload} />}
        {!data && loading && <LoadingRows />}
        {data && jobs.length === 0 && (
          <StateBlock icon={HistoryIcon} heading={t.history.emptyHeading}>
            <p>{t.history.empty}</p>
          </StateBlock>
        )}
        {jobs.length > 0 && (
          <div className="table-wrap">
            <table className="table wide" aria-label={t.history.tableLabel}>
              <thead>
                <tr>
                  <th scope="col" className="col-expand">
                    <span className="visually-hidden">{t.history.stepsColumn}</span>
                  </th>
                  <th scope="col">{t.history.col.time}</th>
                  <th scope="col">{t.history.col.kind}</th>
                  <th scope="col">{t.history.col.app}</th>
                  <th scope="col" className="col-state">
                    {t.history.col.outcome}
                  </th>
                </tr>
              </thead>
              <tbody>
                {jobs.map((job) => {
                  const isOpen = open.has(job.id)
                  const time = formatDateTime(job.startedAtMs)
                  const kind = t.job.kind[job.kind]
                  const Chevron = isOpen ? ChevronDown : ChevronRight
                  return (
                    <Fragment key={job.id}>
                      <tr className="row-open" onClick={() => toggle(job.id)}>
                        <td className="col-expand">
                          <button
                            type="button"
                            className="icon-button"
                            aria-expanded={isOpen}
                            aria-controls={`steps-${job.id}`}
                            aria-label={t.history.showActions(kind, time)}
                            title={t.history.showActions(kind, time)}
                            onClick={(event) => {
                              event.stopPropagation()
                              toggle(job.id)
                            }}
                          >
                            <Chevron size={16} strokeWidth={1.75} aria-hidden="true" />
                          </button>
                        </td>
                        <th scope="row" className="num">
                          <time dateTime={isoTime(job.startedAtMs)}>{time}</time>
                        </th>
                        <td>{kind}</td>
                        <td>
                          {job.app ? (
                            <span className="with-icon">
                              <AppIcon app={job.app.key} name={job.app.name ?? job.app.key.id} size="row" />
                              <span className="with-icon-text">{job.app.name ?? <PathText>{job.app.key.id}</PathText>}</span>
                            </span>
                          ) : (
                            <span className="muted">{t.history.noApp}</span>
                          )}
                        </td>
                        <td className="col-state">
                          <OutcomeBadge outcome={job.outcome} />
                        </td>
                      </tr>
                      {isOpen && (
                        <tr className="row-detail" id={`steps-${job.id}`}>
                          <td />
                          <td colSpan={4}>
                            {job.actions.length === 0 ? (
                              <p className="note">{t.history.noActions}</p>
                            ) : (
                              <table className="subtable" aria-label={t.history.actionsLabel}>
                                <thead>
                                  <tr>
                                    <th scope="col">{t.history.actionCol.index}</th>
                                    <th scope="col">{t.history.actionCol.action}</th>
                                    <th scope="col">{t.history.actionCol.item}</th>
                                    <th scope="col">{t.history.actionCol.result}</th>
                                    <th scope="col">{t.history.actionCol.reason}</th>
                                  </tr>
                                </thead>
                                <tbody>
                                  {job.actions.map((action) => (
                                    <tr key={action.index}>
                                      <td className="num">{action.index + 1}</td>
                                      <td>{t.action.kind[action.action]}</td>
                                      <td className="selectable">
                                        {action.displayPath !== null && <PathText>{action.displayPath}</PathText>}
                                      </td>
                                      <td>
                                        <ActionBadge
                                          result={action.result}
                                          warn={action.result === 'done' && action.reason !== null}
                                        />
                                      </td>
                                      <td className="selectable">{storedReason(action) ?? ''}</td>
                                    </tr>
                                  ))}
                                </tbody>
                              </table>
                            )}
                          </td>
                        </tr>
                      )}
                    </Fragment>
                  )
                })}
              </tbody>
            </table>
          </div>
        )}
      </div>
    </section>
  )
}
