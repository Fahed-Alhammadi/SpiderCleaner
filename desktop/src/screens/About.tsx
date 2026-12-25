import { useEffect, useState } from 'react'
import {
  ArrowLeft,
  ArrowUpRight,
  BookOpen,
  ChevronRight,
  Code2,
  FileClock,
  FileText,
  Globe,
  MessageSquare,
  Scale,
  ScrollText,
  Shield,
  type LucideIcon,
} from 'lucide-react'
import { toFailure, useLoad, type Core, type Failure } from '../core'
import type { AboutInfo, DocumentId, LinkId } from '../ipc'
import { t } from '../text'
import { copyText, ErrorNote, LoadingRows, PageTitle, useStatus } from '../ui'
import iconUrl from '../../src-tauri/icons/128x128@2x.png'

const LINK_ICON: Record<LinkId, LucideIcon> = {
  help: BookOpen,
  feedback: MessageSquare,
  website: Globe,
  source: Code2,
  privacy: Shield,
  releases: ScrollText,
}
const DOCUMENT_ICON: Record<DocumentId, LucideIcon> = {
  license: Scale,
  'whats-new': FileClock,
  'third-party': FileText,
}

type RowSpec = { link: LinkId } | { document: DocumentId }
/** The sections of the approved layout. A row is shown only when this build lists its destination. */
const SECTIONS: { title: string; rows: RowSpec[] }[] = [
  { title: t.about.section.support, rows: [{ link: 'help' }, { link: 'feedback' }] },
  { title: t.about.section.project, rows: [{ link: 'website' }, { link: 'source' }, { document: 'whats-new' }] },
  { title: t.about.section.legal, rows: [{ link: 'privacy' }, { document: 'license' }, { document: 'third-party' }] },
]

const has = (info: AboutInfo, row: RowSpec) =>
  'link' in row ? info.links.includes(row.link) : info.documents.includes(row.document)

export function About({ core, onBack }: { core: Core; onBack: () => void }) {
  const { ipc } = core
  const { data: info, failure, loading, reload } = useLoad(() => ipc.aboutInfo(), 0)
  const [document, setDocument] = useState<DocumentId | null>(null)
  const [linkFailure, setLinkFailure] = useState<Failure | null>(null)
  const [status, say] = useStatus()

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      if (document) setDocument(null)
      else onBack()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [document, onBack])

  if (document) return <DocumentView core={core} document={document} onBack={() => setDocument(null)} />

  const open = async (link: LinkId) => {
    setLinkFailure(null)
    try {
      await ipc.openLink(link)
    } catch (error) {
      setLinkFailure(toFailure(error))
    }
  }

  return (
    <section className="page" aria-labelledby="page-title">
      <div className="page-main about">
        <header className="about-top">
          <button type="button" className="button quiet back" onClick={onBack}>
            <ArrowLeft size={16} strokeWidth={1.75} aria-hidden="true" />
            {t.about.backToSettings}
          </button>
          <PageTitle>{t.about.title}</PageTitle>
        </header>
        {failure && <ErrorNote failure={failure} onRetry={reload} />}
        {linkFailure && <ErrorNote failure={linkFailure} />}
        {!info && loading && <LoadingRows rows={3} />}
        {info && (
          <>
            <div className="brand-panel">
              <img className="brand-motif" src={iconUrl} alt="" aria-hidden="true" />
              <img className="brand-icon" src={iconUrl} alt="" width={84} height={84} />
              <p className="brand-title">{info.name}</p>
              {info.tagline && <p className="brand-tagline">{info.tagline}</p>}
              <button
                type="button"
                className="capsule"
                aria-label={t.about.copyVersion(info.version)}
                title={t.common.copy}
                onClick={async () => (await copyText(info.version)) && say(t.about.versionCopied)}
              >
                {t.about.version(info.version)}
              </button>
              <p className="brand-by">{t.about.developedBy}</p>
              <p className="brand-status" role="status">
                {status}
              </p>
            </div>

            {SECTIONS.map((section) => {
              const rows = section.rows.filter((row) => has(info, row))
              if (rows.length === 0) return null
              return (
                <section key={section.title} className="about-section" aria-label={section.title}>
                  <h2>{section.title}</h2>
                  <div className="group-card">
                    {rows.map((row) =>
                      'link' in row ? (
                        <AboutRow
                          key={row.link}
                          icon={LINK_ICON[row.link]}
                          title={t.about.link[row.link]}
                          hidden={t.common.opensInBrowser}
                          end={ArrowUpRight}
                          onClick={() => void open(row.link)}
                        />
                      ) : (
                        <AboutRow
                          key={row.document}
                          icon={DOCUMENT_ICON[row.document]}
                          title={t.about.document[row.document]}
                          detail={row.document === 'license' ? info.licenseName : undefined}
                          end={ChevronRight}
                          onClick={() => setDocument(row.document)}
                        />
                      ),
                    )}
                  </div>
                </section>
              )
            })}

            <p className="about-footer">{t.about.footer(info.year)}</p>
          </>
        )}
      </div>
    </section>
  )
}

function AboutRow({
  icon: Icon,
  title,
  detail,
  hidden,
  end: End,
  onClick,
}: {
  icon: LucideIcon
  title: string
  detail?: string
  hidden?: string
  end: LucideIcon
  onClick: () => void
}) {
  return (
    <button type="button" className="setting setting-link" onClick={onClick}>
      <Icon size={18} strokeWidth={1.75} aria-hidden="true" className="about-symbol" />
      <span className="setting-text">
        <span className="setting-title">
          {title}
          {hidden && <span className="visually-hidden">, {hidden}</span>}
        </span>
      </span>
      {detail && <span className="setting-value">{detail}</span>}
      <End size={16} strokeWidth={1.75} aria-hidden="true" className="chevron" />
    </button>
  )
}

/**
 * How a bundled text is laid out. The license and the third-party notices come with their own line breaks
 * (a license text is set in lines of 100 characters, a single long word more): they keep those lines exactly, in a wider block
 * that scrolls sideways where the window is too narrow, so no line is broken a second time. "What's new" is
 * running text and wraps to the block.
 */
const FIXED_LINES: Record<DocumentId, boolean> = { license: true, 'third-party': true, 'whats-new': false }

/** A text that is bundled with the app, shown as plain text. Never as HTML. */
function DocumentView({ core, document, onBack }: { core: Core; document: DocumentId; onBack: () => void }) {
  const { data, failure, loading, reload } = useLoad(() => core.ipc.aboutDocument(document), 0)
  const fixed = FIXED_LINES[document]
  return (
    <section className="page" aria-labelledby="page-title">
      <div className={`page-main about document${fixed ? ' fixed-lines' : ''}`}>
        <header className="about-top">
          <button type="button" className="button quiet back" onClick={onBack}>
            <ArrowLeft size={16} strokeWidth={1.75} aria-hidden="true" />
            {t.about.backToAbout}
          </button>
          <PageTitle>{t.about.document[document]}</PageTitle>
        </header>
        {failure && <ErrorNote failure={failure} onRetry={reload} />}
        {!data && loading && <LoadingRows rows={4} />}
        {data && (
          <pre className={`document-text${fixed ? ' fixed-lines' : ''}`} tabIndex={0}>
            {data.text}
          </pre>
        )}
      </div>
    </section>
  )
}
