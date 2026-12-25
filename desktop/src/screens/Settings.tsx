import { useEffect, useState, type ReactNode } from 'react'
import {
  ArrowUpRight,
  ChevronRight,
  Download,
  FolderOpen,
  Info,
  Palette,
  RefreshCw,
  RotateCcw,
  Power,
  type LucideIcon,
} from 'lucide-react'
import { blockedReason, toFailure, type Core, type Failure } from '../core'
import { formatBytes, formatDateTime } from '../format'
import { APPEARANCES, type UpdateState } from '../ipc'
import { t } from '../text'
import { ErrorNote, PageTitle } from '../ui'

type TileTone = 'blue' | 'slate' | 'gold' | 'green'

function Row({
  icon: Icon,
  tone,
  title,
  detail,
  children,
}: {
  icon: LucideIcon
  tone: TileTone
  title: ReactNode
  detail?: ReactNode
  children?: ReactNode
}) {
  return (
    <div className="setting">
      <span className={`tile tile-${tone}`} aria-hidden="true">
        <Icon size={16} strokeWidth={2} />
      </span>
      <div className="setting-text">
        <div className="setting-title">{title}</div>
        {detail && <div className="setting-detail">{detail}</div>}
      </div>
      {children && <div className="setting-control">{children}</div>}
    </div>
  )
}

function updateText(update: UpdateState): string {
  switch (update.state) {
    case 'unsupported':
      return t.settings.update.unsupported
    case 'idle':
      return update.lastCheckedAtMs === null
        ? t.settings.update.never
        : t.settings.update.lastChecked(formatDateTime(update.lastCheckedAtMs))
    case 'checking':
      return t.settings.update.checking
    case 'up-to-date':
      return t.settings.update.upToDate(formatDateTime(update.checkedAtMs))
    case 'available':
      return t.settings.update.available(update.version)
    case 'downloading':
      return update.totalBytes === null
        ? t.settings.update.downloading(update.version)
        : t.settings.update.downloadingOf(update.version, formatBytes(update.downloadedBytes), formatBytes(update.totalBytes))
    case 'ready':
      return t.settings.update.ready(update.version)
    case 'failed':
      return t.settings.update.failed[update.step]
  }
}

export function Settings({ core, onAbout }: { core: Core; onAbout: () => void }) {
  const { ipc, settings, update, state } = core
  const [failure, setFailure] = useState<Failure | null>(null)
  const [sampleNote, setSampleNote] = useState('')
  const [working, setWorking] = useState(false)
  // A build that cannot update itself links to the release page, when there is one.
  const unsupported = update?.state === 'unsupported'
  const [releasesLink, setReleasesLink] = useState(false)
  useEffect(() => {
    if (!unsupported) return
    let current = true
    ipc.aboutInfo().then(
      (info) => current && setReleasesLink(info.links.includes('releases')),
      () => {},
    )
    return () => {
      current = false
    }
  }, [ipc, unsupported])

  const attempt = async (work: () => Promise<void>) => {
    setFailure(null)
    try {
      await work()
    } catch (error) {
      setFailure(toFailure(error))
    }
  }
  const change = (next: Parameters<typeof ipc.setSettings>[0]) =>
    attempt(async () => core.setSettings(await ipc.setSettings(next)))

  const sample = state?.engine.mode === 'sample' ? state.engine : null
  const canReset = sample !== null || (state?.engine.mode === 'unavailable' && state.engine.canResetSample)
  const sampleReason = sample ? blockedReason(core) : state?.job ? t.disabled.jobRunning : null

  const reset = () =>
    attempt(async () => {
      setWorking(true)
      try {
        const answer = await ipc.resetSampleData()
        if (answer.status === 'done') core.setState(answer.state)
        setSampleNote(answer.status === 'done' ? t.settings.resetDone : t.settings.resetDeclined)
      } finally {
        setWorking(false)
      }
    })
  const playRestart = () =>
    attempt(async () => {
      setWorking(true)
      try {
        setSampleNote(t.settings.restartPlayed(await ipc.samplePlayRestart()))
      } finally {
        setWorking(false)
      }
    })

  return (
    <section className="page" aria-labelledby="page-title">
      <div className="page-main narrow">
        <header className="page-header">
          <div className="page-heading">
            <PageTitle>{t.routes.settings}</PageTitle>
          </div>
        </header>
        {failure && <ErrorNote failure={failure} />}
        {core.settingsFailure && <ErrorNote failure={core.settingsFailure} onRetry={core.loadSettings} />}

        {settings && (
          <div className="group-card">
            <Row icon={Palette} tone="blue" title={<span id="appearance-label">{t.settings.appearance}</span>}>
              <div className="segmented" role="radiogroup" aria-labelledby="appearance-label">
                {APPEARANCES.map((appearance) => (
                  <label key={appearance} className="segment">
                    <input
                      type="radio"
                      name="appearance"
                      value={appearance}
                      checked={settings.appearance === appearance}
                      onChange={() => void change({ appearance })}
                    />
                    <span>{t.settings.appearanceOption[appearance]}</span>
                  </label>
                ))}
              </div>
            </Row>
          </div>
        )}

        {settings && (
          <div className="group-card">
            <Row
              icon={Download}
              tone="green"
              title={<label htmlFor="automatic-updates">{t.settings.automaticUpdates}</label>}
              detail={
                // A build that never checks does not say that it checks once a day.
                <span id="automatic-updates-detail">
                  {unsupported
                    ? t.settings.update.unsupported
                    : settings.automaticUpdates
                      ? t.settings.automaticUpdatesOn
                      : t.settings.automaticUpdatesOff}
                </span>
              }
            >
              <input
                id="automatic-updates"
                className="switch"
                type="checkbox"
                role="switch"
                aria-describedby="automatic-updates-detail"
                checked={settings.automaticUpdates}
                onChange={(event) => void change({ automaticUpdates: event.target.checked })}
              />
            </Row>
            {unsupported && releasesLink && (
              <button
                type="button"
                className="setting setting-link"
                onClick={() => void attempt(async () => void (await ipc.openLink('releases')))}
              >
                <span className="tile tile-slate" aria-hidden="true">
                  <Download size={16} strokeWidth={2} />
                </span>
                <span className="setting-text">
                  <span className="setting-title">{t.about.link.releases}</span>
                </span>
                <span className="visually-hidden">, {t.common.opensInBrowser}</span>
                <ArrowUpRight size={16} strokeWidth={1.75} aria-hidden="true" className="chevron" />
              </button>
            )}
            {update && update.state !== 'unsupported' && (
              <Row
                icon={RefreshCw}
                tone="slate"
                title={t.settings.checkForUpdates}
                detail={
                  <span role="status">
                    {updateText(update)}
                    {update.state === 'downloading' && (
                      <progress
                        className="progress"
                        aria-label={t.settings.update.downloading(update.version)}
                        max={update.totalBytes ?? undefined}
                        value={update.totalBytes === null ? undefined : update.downloadedBytes}
                      />
                    )}
                  </span>
                }
              >
                {(update.state === 'idle' || update.state === 'up-to-date' || update.state === 'failed') && (
                  <button
                    type="button"
                    className="button"
                    // The answer is not shown: the events say how the check goes on and ends.
                    onClick={() => void attempt(async () => void (await ipc.updateCheck()))}
                  >
                    {t.settings.check}
                  </button>
                )}
                {update.state === 'available' && (
                  <button
                    type="button"
                    className="button primary"
                    onClick={() => void attempt(async () => void (await ipc.updateDownload()))}
                  >
                    {t.settings.download}
                  </button>
                )}
                {update.state === 'ready' && (
                  <button
                    type="button"
                    className="button primary"
                    disabled={Boolean(state?.job)}
                    onClick={() => void attempt(async () => void (await ipc.updateRestart()))}
                  >
                    <Power size={16} strokeWidth={1.75} aria-hidden="true" />
                    {t.settings.restart}
                  </button>
                )}
              </Row>
            )}
          </div>
        )}

        {canReset && (
          <div className="group-card">
            <Row icon={RotateCcw} tone="gold" title={t.settings.resetSample} detail={t.settings.resetSampleDetail}>
              <button type="button" className="button" disabled={working || sampleReason !== null} onClick={() => void reset()}>
                {t.settings.reset}
              </button>
            </Row>
            {sample && (
              <Row icon={Power} tone="gold" title={t.settings.playRestart} detail={t.settings.playRestartDetail}>
                <button
                  type="button"
                  className="button"
                  disabled={working || sampleReason !== null}
                  onClick={() => void playRestart()}
                >
                  {t.settings.play}
                </button>
              </Row>
            )}
            {sample && (
              <Row
                icon={FolderOpen}
                tone="gold"
                title={t.settings.sandboxPath}
                detail={<span className="path selectable">{sample.sandboxPath}</span>}
              />
            )}
            {(sampleReason || sampleNote) && (
              <p className="setting-foot" role="status">
                {sampleReason ?? sampleNote}
              </p>
            )}
          </div>
        )}

        <div className="group-card">
          <button type="button" className="setting setting-link" onClick={onAbout}>
            <span className="tile tile-blue" aria-hidden="true">
              <Info size={16} strokeWidth={2} />
            </span>
            <span className="setting-text">
              <span className="setting-title">{t.settings.about}</span>
            </span>
            <ChevronRight size={16} strokeWidth={1.75} aria-hidden="true" className="chevron" />
          </button>
        </div>
      </div>
    </section>
  )
}
