/**
 * The made-up applications of the sample backend. They mirror the sample system of the Rust fixture
 * (`crates/platform/src/fixture/sample.rs`, macOS column). Every name, publisher and identifier is invented.
 * None is a real product.
 */
import type { AppEntry, BlockReason, InstallSource, InstalledFor, Platform, ReadOnlyReason, Scope, UninstallMethod } from '../ipc'

/**
 * What the made-up uninstaller of an application does. The last two are answers of a real system: the system
 * refuses for a missing permission, and what would be removed changed after the confirmation.
 */
export type Behaviour =
  | 'succeeds'
  | 'fails'
  | 'says-done-but-stays'
  | 'needs-restart'
  | 'cancelled'
  | 'permission-needed'
  | 'preview-changed'

export interface SampleApp extends AppEntry {
  behaviour: Behaviour
  /** What the adapter of a real system would say. Only in the stand-ins for a real system. */
  readOnly?: ReadOnlyReason[]
  method?: UninstallMethod
  location?: string
  /** One place of this application's leftovers cannot be read. */
  unreadable?: boolean
}

function app(
  name: string,
  publisher: string,
  version: string,
  source: InstallSource,
  scope: Scope,
  id: string,
  behaviour: Behaviour = 'succeeds',
  blockers: BlockReason[] = [],
): SampleApp {
  return { key: { source, scope, id }, name, version, publisher, blockers, installedFor: null, behaviour }
}

export function sampleApps(): SampleApp[] {
  return [
    app('Lumavane Notes', 'Lumavane Labs', '4.2.1', 'app-bundle', 'current-user', 'com.example.lumavane.notes'),
    app('Lumavane Notes Helper', 'Lumavane Labs', '4.2.1', 'app-bundle', 'current-user', 'com.example.lumavane.notes.helper'),
    app('Tidewick Mail', 'Tidewick Software', '12.0', 'app-bundle', 'current-user', 'com.example.tidewick.mail'),
    app('Quillmoor Writer', 'Quillmoor', '2.8.0', 'app-bundle', 'current-user', 'com.example.quillmoor.writer', 'fails'),
    app('Havenreef Sync', 'Havenreef Works', '7.14.3', 'app-bundle', 'current-user', 'com.example.havenreef.sync', 'says-done-but-stays'),
    app('Pixelgrove Paint', 'Pixelgrove Studio', '2026.3', 'app-bundle', 'current-user', 'com.example.pixelgrove.paint', 'needs-restart'),
    app('Cindervale Player', 'Cindervale Project', '3.1.4', 'app-bundle', 'current-user', 'com.example.cindervale.player', 'cancelled'),
    app('Brightmere Calendar', 'Brightmere', '1.9.2', 'app-bundle', 'current-user', 'com.example.brightmere.calendar'),
    app('Brightmere Tasks', 'Brightmere', '1.2.0', 'app-bundle', 'current-user', 'com.example.brightmere.tasks'),
    app('Fennick Terminal', 'Fennick', '0.38.0', 'homebrew', 'current-user', 'fennick-terminal'),
    app('Saffrowell Chat', 'Saffrowell Apps', '5.0.2', 'app-bundle', 'current-user', 'com.example.saffrowell.chat', 'succeeds', ['running']),
    app('Ironbriar Shield', 'Ironbriar Security', '11.4', 'pkg-receipt', 'machine', 'com.example.ironbriar.shield', 'succeeds', [
      'security-product',
      'needs-admin',
    ]),
    app('Maplewick Print Driver', 'Maplewick Systems', '6.2', 'pkg-receipt', 'machine', 'com.example.maplewick.printdriver', 'succeeds', [
      'needs-admin',
    ]),
    app('SpiderCleaner', 'Fahed Alhammadi', '0.1.0', 'app-bundle', 'current-user', 'io.spidercleaner.desktop', 'succeeds', [
      'self-or-runtime',
    ]),
  ]
}

/** A long list, to see that the screens stay usable. The names say that they are made up. */
export function manySampleApps(count: number): SampleApp[] {
  const base = sampleApps()
  const sources: InstallSource[] = ['app-bundle', 'homebrew', 'pkg-receipt']
  const list = [...base]
  for (let i = 1; list.length < count; i += 1) {
    const number = String(i).padStart(3, '0')
    list.push(
      app(
        `Sample Application ${number}`,
        `Sample Publisher ${(i % 12) + 1}`,
        `1.${i % 10}.${i % 7}`,
        sources[i % sources.length]!,
        i % 9 === 0 ? 'machine' : 'current-user',
        `com.sample-publisher.app${number}`,
        'succeeds',
        i % 9 === 0 ? ['needs-admin'] : [],
      ),
    )
  }
  return list.slice(0, count)
}

const blockerOf = (reason: ReadOnlyReason): BlockReason =>
  typeof reason === 'object'
    ? reason.denied
    : reason === 'running'
      ? 'running'
      : reason === 'app-store' || reason === 'not-owned-by-user'
        ? 'needs-admin'
        : reason === 'essential-package'
          ? 'system-component'
          : 'unsupported-source'

function real(
  name: string,
  publisher: string | null,
  version: string | null,
  source: InstallSource,
  scope: Scope,
  id: string,
  location: string,
  offer: UninstallMethod | ReadOnlyReason[],
  behaviour: Behaviour = 'succeeds',
  unreadable = false,
  installedFor: InstalledFor | null = null,
): SampleApp {
  const readOnly = Array.isArray(offer) ? offer : []
  return {
    key: { source, scope, id },
    name,
    version,
    publisher,
    // The blockers of the record follow from the reasons, as on the Rust side.
    blockers: [...new Set(readOnly.map(blockerOf))],
    installedFor,
    behaviour,
    readOnly,
    method: Array.isArray(offer) ? undefined : offer,
    location,
    unreadable,
  }
}

/**
 * A made-up real system, for the stand-in backend: what each adapter lists, with every kind of read-only
 * reason it knows. The names are invented, as everywhere in this file.
 */
export function systemApps(platform: Platform): SampleApp[] {
  if (platform === 'macos') {
    const at = (name: string) => `/Applications/${name}.app`
    return [
      real('Lumavane Notes', null, '4.2.1', 'app-bundle', 'machine', 'com.example.lumavane.notes', at('Lumavane Notes'), 'mac-trash', 'succeeds', true),
      real('Brightmere Calendar', null, '1.9.2', 'app-bundle', 'current-user', 'com.example.brightmere.calendar', '~/Applications/Brightmere Calendar.app', 'mac-trash'),
      real('Tidewick Mail', null, '12.0', 'app-bundle', 'machine', 'com.example.tidewick.mail', at('Tidewick Mail'), 'mac-trash', 'permission-needed'),
      real('Saffrowell Chat', null, '5.0.2', 'app-bundle', 'machine', 'com.example.saffrowell.chat', at('Saffrowell Chat'), ['running']),
      real('Pixelgrove Paint', null, '2026.3', 'app-bundle', 'machine', 'com.example.pixelgrove.paint', at('Pixelgrove Paint'), ['app-store']),
      real('Maplewick Print Driver', null, '6.2', 'pkg-receipt', 'machine', 'com.example.maplewick.printdriver', at('Maplewick Print Driver'), [
        'not-owned-by-user',
        'installed-by-package',
      ]),
      real('Fennick Terminal', null, '0.38.0', 'homebrew', 'machine', 'com.example.fennick.terminal', at('Fennick Terminal'), ['homebrew']),
      real('Ironbriar Shield', null, '11.4', 'pkg-receipt', 'machine', 'com.example.ironbriar.shield', at('Ironbriar Shield'), [
        { denied: 'security-product' },
        'not-owned-by-user',
      ]),
      real('SpiderCleaner', null, '0.1.0', 'app-bundle', 'machine', 'io.spidercleaner.desktop', at('SpiderCleaner'), [{ denied: 'self-or-runtime' }]),
    ]
  }
  if (platform === 'linux') {
    return [
      real('Lumavane Notes', null, '4.2.1-1', 'deb', 'machine', 'lumavane-notes', 'lumavane-notes', 'apt-remove'),
      real('Quillmoor Writer', null, '2.8.0-2', 'deb', 'machine', 'quillmoor-writer', 'quillmoor-writer', 'apt-remove', 'preview-changed'),
      real('Brightmere Calendar', null, '1.9.2', 'flatpak', 'current-user', 'com.example.brightmere.Calendar', 'com.example.brightmere.Calendar/x86_64/stable', 'flatpak-user'),
      real('Tidewick Mail', null, '12.0', 'flatpak', 'machine', 'com.example.tidewick.Mail', 'com.example.tidewick.Mail/x86_64/stable', ['flatpak-system-wide']),
      real('Cindervale Player', null, '3.1.4', 'snap', 'machine', 'cindervale-player', 'cindervale-player', ['snap']),
      real('Havenreef Sync', null, '7.14.3', 'deb', 'machine', 'havenreef-sync', 'havenreef-sync', ['would-remove-others']),
      real('Maplewick Files', null, '6.2', 'deb', 'machine', 'maplewick-files', 'maplewick-files', ['essential-package']),
      real('Ironbriar Firewall', null, '11.4', 'deb', 'machine', 'ironbriar-firewall', 'ironbriar-firewall', [{ denied: 'security-product' }]),
    ]
  }
  const at = (name: string) => `C:\\Program Files\\${name}`
  // Below the home folder a location is written from `~`, as Rust shows it (`Paths::shown_text`).
  return [
    real('Lumavane Notes', 'Lumavane Labs', '4.2.1', 'uninstall-entry', 'current-user', 'LumavaneNotes', '~\\AppData\\Local\\Programs\\Lumavane Notes', 'windows-uninstaller'),
    real('Tidewick Mail', 'Tidewick Software', '12.0', 'uninstall-entry', 'machine', 'TidewickMail', at('Tidewick Mail'), 'windows-uninstaller', 'says-done-but-stays'),
    real('Brightmere Calendar', 'Brightmere', '1.9.2', 'msi', 'machine', '{6F1D2C3B-4A5E-4F60-8B7A-9C0D1E2F3A4B}', at('Brightmere Calendar'), 'windows-msi'),
    real('Quillmoor Writer', 'Quillmoor', '2.8.0', 'uninstall-entry', 'machine', 'QuillmoorWriter', at('Quillmoor Writer'), ['unsafe-uninstall-command']),
    real('Havenreef Sync', 'Havenreef Works', '7.14.3', 'uninstall-entry', 'machine', 'HavenreefSync', at('Havenreef Sync'), ['no-uninstaller']),
    real('Pixelgrove Paint', 'Pixelgrove Studio', '2026.3', 'msi', 'machine', '{0A1B2C3D-4E5F-4061-8273-8495A6B7C8D9}', at('Pixelgrove Paint'), ['duplicate']),
    real('Ironbriar Shield', 'Ironbriar Security', '11.4', 'uninstall-entry', 'machine', 'IronbriarShield', at('Ironbriar Shield'), [{ denied: 'security-product' }]),
    real('SpiderCleaner', 'Fahed Alhammadi', '0.1.0', 'uninstall-entry', 'current-user', 'SpiderCleaner', '~\\AppData\\Local\\SpiderCleaner', [{ denied: 'self-or-runtime' }]),
    // Two MSI products whose entries lie in the machine's list, as Windows Installer writes them for a product of
    // one user too. Windows Installer has the first for this user and the second for nobody this user may ask about.
    real(
      'Cindervale Player',
      'Cindervale Project',
      '3.1.4',
      'msi',
      'machine',
      '{1B2C3D4E-5F60-4172-8394-A5B6C7D8E9F0}',
      'D:\\Programs\\Cindervale Player',
      'windows-msi',
      'succeeds',
      false,
      'this-user',
    ),
    real(
      'Saffrowell Chat',
      'Saffrowell Apps',
      '5.0.2',
      'msi',
      'machine',
      '{2C3D4E5F-6071-4283-94A5-B6C7D8E9F0A1}',
      'C:\\Users\\Public\\Saffrowell Chat',
      ['not-installed-for-this-user'],
      'succeeds',
      false,
      'not-this-user',
    ),
  ]
}
