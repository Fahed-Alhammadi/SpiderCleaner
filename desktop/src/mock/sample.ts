/**
 * The made-up applications of the sample backend. They mirror the sample system of the Rust fixture
 * (`crates/platform/src/fixture/sample.rs`, macOS column). Every name, publisher and identifier is invented.
 * None is a real product.
 */
import type {
  AppEntry,
  AppSizeView,
  BlockReason,
  DataPlaceView,
  InstallSource,
  InstalledFor,
  Platform,
  ReadOnlyReason,
  Scope,
  UninstallMethod,
} from '../ipc'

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
  /**
   * How large it is, in the stand-ins for a real system. Not there: not known. (The sample system of a
   * development run has its sizes in `contract/sizes.json`, written by the Rust side.)
   */
  size?: AppSizeView
  /**
   * What it keeps under its exact identifier, in the stand-ins for a real system. Not there: no folder can
   * provably belong to this kind of application, so nothing is said. An empty list: it keeps nothing.
   */
  keeps?: DataPlaceView[]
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
  return { key: { source, scope, id }, name, version, publisher, blockers, installedFor: null, installed: null, behaviour }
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
    app('SpiderCleaner', 'Fahed Alhammadi', '0.2.3', 'app-bundle', 'current-user', 'io.spidercleaner.desktop', 'succeeds', [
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
    installed: null,
    behaviour,
    readOnly,
    method: Array.isArray(offer) ? undefined : offer,
    location,
    unreadable,
  }
}

const MB = 1_000_000

/** With a size as its system would tell it. `more`: the size could not be read to the end. */
function sized(app: SampleApp, megabytes: number, more = false): SampleApp {
  return { ...app, size: { bytes: Math.round(megabytes * MB), complete: !more } }
}

/** With what it keeps under its identifier: each place with its size, null for one that was not measured. */
function keeping(app: SampleApp, places: [displayPath: string, bytes: number | null][]): SampleApp {
  return { ...app, keeps: places.map(([displayPath, bytes]) => ({ displayPath, bytes, entries: bytes === null ? null : 3 })) }
}

/**
 * A made-up real system, for the stand-in backend: what each adapter lists, with every kind of read-only
 * reason it knows. The names are invented, as everywhere in this file.
 */
export function systemApps(platform: Platform): SampleApp[] {
  return listedOn(platform).map((app) => dated(platform, app))
}

/** Made-up days on which the stand-in applications were installed or last updated, by name. */
const INSTALLED_ON: Record<string, [year: number, month: number, day: number]> = {
  'Lumavane Notes': [2026, 3, 12],
  'Brightmere Calendar': [2025, 1, 15],
  'Tidewick Mail': [2025, 8, 4],
  'Saffrowell Chat': [2026, 12, 19],
  'Pixelgrove Paint': [2026, 6, 2],
  'Maplewick Print Driver': [2026, 9, 27],
  'Maplewick Files': [2026, 9, 27],
  'Fennick Terminal': [2025, 12, 1],
  'Ironbriar Shield': [2023, 10, 9],
  'Ironbriar Firewall': [2023, 10, 9],
  'Quillmoor Writer': [2026, 11, 30],
  'Havenreef Sync': [2024, 5, 21],
  'Cindervale Player': [2026, 2, 28],
  SpiderCleaner: [2026, 12, 26],
}

/**
 * With the date its system would name, as the adapters do: macOS and dpkg give an instant (noon in UTC here,
 * so the day reads the same in most time zones), Windows a calendar day. A Flatpak and a snap have none, and
 * neither has a Windows entry whose installer recorded no size: such an installer records no date here.
 */
function dated(platform: Platform, app: SampleApp): SampleApp {
  const on = INSTALLED_ON[app.name]
  if (!on) return app
  const [year, month, day] = on
  if (platform === 'windows') return app.size ? { ...app, installed: { kind: 'day', year, month, day } } : app
  if (platform === 'linux' && app.key.source !== 'deb') return app
  return { ...app, installed: { kind: 'at', ms: Date.UTC(year, month - 1, day, 12) } }
}

function listedOn(platform: Platform): SampleApp[] {
  if (platform === 'macos') {
    const at = (name: string) => `/Applications/${name}.app`
    const kept = (id: string, ...places: [place: string, bytes: number | null][]) =>
      places.map(([place, bytes]): [string, number | null] => [`~/Library/${place}/${id}${place === 'Preferences' ? '.plist' : ''}`, bytes])
    // Every bundle has a size: the adapter adds up its files. What an application keeps is said for the bundles
    // only, never for a package, a Homebrew cask or SpiderCleaner itself. The closed Containers folder of the
    // first one is a place that was not measured.
    return [
      keeping(
        sized(
          real('Lumavane Notes', null, '4.2.1', 'app-bundle', 'machine', 'com.example.lumavane.notes', at('Lumavane Notes'), 'mac-trash', 'succeeds', true),
          148.3,
        ),
        kept('com.example.lumavane.notes', ['Application Support', 1_204_500_000], ['Caches', 310_500_000], ['Containers', null], ['Preferences', 4096]),
      ),
      keeping(
        sized(
          real('Brightmere Calendar', null, '1.9.2', 'app-bundle', 'current-user', 'com.example.brightmere.calendar', '~/Applications/Brightmere Calendar.app', 'mac-trash'),
          58.1,
        ),
        kept('com.example.brightmere.calendar', ['Application Support', 46_080], ['Caches', 77_824]),
      ),
      keeping(
        sized(real('Tidewick Mail', null, '12.0', 'app-bundle', 'machine', 'com.example.tidewick.mail', at('Tidewick Mail'), 'mac-trash', 'permission-needed'), 412.6),
        kept('com.example.tidewick.mail', ['Caches', 79_872]),
      ),
      keeping(
        sized(real('Saffrowell Chat', null, '5.0.2', 'app-bundle', 'machine', 'com.example.saffrowell.chat', at('Saffrowell Chat'), ['running']), 534.2),
        kept('com.example.saffrowell.chat', ['Application Support', 41_984], ['Caches', 73_728], ['Logs', 28_672]),
      ),
      keeping(
        sized(real('Pixelgrove Paint', null, '2026.3', 'app-bundle', 'machine', 'com.example.pixelgrove.paint', at('Pixelgrove Paint'), ['app-store']), 2914.3, true),
        [],
      ),
      sized(
        real('Maplewick Print Driver', null, '6.2', 'pkg-receipt', 'machine', 'com.example.maplewick.printdriver', at('Maplewick Print Driver'), [
          'not-owned-by-user',
          'installed-by-package',
        ]),
        12.4,
      ),
      sized(real('Fennick Terminal', null, '0.38.0', 'homebrew', 'machine', 'com.example.fennick.terminal', at('Fennick Terminal'), ['homebrew']), 71.5),
      sized(
        real('Ironbriar Shield', null, '11.4', 'pkg-receipt', 'machine', 'com.example.ironbriar.shield', at('Ironbriar Shield'), [
          { denied: 'security-product' },
          'not-owned-by-user',
        ]),
        1273.8,
      ),
      sized(real('SpiderCleaner', null, '0.2.3', 'app-bundle', 'machine', 'io.spidercleaner.desktop', at('SpiderCleaner'), [{ denied: 'self-or-runtime' }]), 31.7),
    ]
  }
  if (platform === 'linux') {
    // A package and a Flatpak have the size their system records. A snap has none. Only a Flatpak has a
    // folder that carries its identifier (`~/.var/app/<id>`): the second one keeps nothing for this user.
    return [
      sized(real('Lumavane Notes', null, '4.2.1-1', 'deb', 'machine', 'lumavane-notes', 'lumavane-notes', 'apt-remove'), 148.3),
      sized(real('Quillmoor Writer', null, '2.8.0-2', 'deb', 'machine', 'quillmoor-writer', 'quillmoor-writer', 'apt-remove', 'preview-changed'), 986.4),
      keeping(
        sized(
          real('Brightmere Calendar', null, '1.9.2', 'flatpak', 'current-user', 'com.example.brightmere.Calendar', 'com.example.brightmere.Calendar/x86_64/stable', 'flatpak-user'),
          58.1,
        ),
        [['~/.var/app/com.example.brightmere.Calendar', 48_128]],
      ),
      keeping(
        sized(real('Tidewick Mail', null, '12.0', 'flatpak', 'machine', 'com.example.tidewick.Mail', 'com.example.tidewick.Mail/x86_64/stable', ['flatpak-system-wide']), 412.6),
        [],
      ),
      real('Cindervale Player', null, '3.1.4', 'snap', 'machine', 'cindervale-player', 'cindervale-player', ['snap']),
      sized(real('Havenreef Sync', null, '7.14.3', 'deb', 'machine', 'havenreef-sync', 'havenreef-sync', ['would-remove-others']), 267.9),
      sized(real('Maplewick Files', null, '6.2', 'deb', 'machine', 'maplewick-files', 'maplewick-files', ['essential-package']), 12.4),
      sized(real('Ironbriar Firewall', null, '11.4', 'deb', 'machine', 'ironbriar-firewall', 'ironbriar-firewall', [{ denied: 'security-product' }]), 1.2),
    ]
  }
  const at = (name: string) => `C:\\Program Files\\${name}`
  // Below the home folder a location is written from `~`, as Rust shows it (`Paths::shown_text`).
  // The size is the one the installer recorded. Some installers record none (three here). No folder provably
  // belongs to a Windows program before it is uninstalled, so nothing is said about what one keeps.
  return [
    sized(real('Lumavane Notes', 'Lumavane Labs', '4.2.1', 'uninstall-entry', 'current-user', 'LumavaneNotes', '~\\AppData\\Local\\Programs\\Lumavane Notes', 'windows-uninstaller'), 148.3),
    real('Tidewick Mail', 'Tidewick Software', '12.0', 'uninstall-entry', 'machine', 'TidewickMail', at('Tidewick Mail'), 'windows-uninstaller', 'says-done-but-stays'),
    sized(real('Brightmere Calendar', 'Brightmere', '1.9.2', 'msi', 'machine', '{6F1D2C3B-4A5E-4F60-8B7A-9C0D1E2F3A4B}', at('Brightmere Calendar'), 'windows-msi'), 58.1),
    sized(real('Quillmoor Writer', 'Quillmoor', '2.8.0', 'uninstall-entry', 'machine', 'QuillmoorWriter', at('Quillmoor Writer'), ['unsafe-uninstall-command']), 986.4),
    real('Havenreef Sync', 'Havenreef Works', '7.14.3', 'uninstall-entry', 'machine', 'HavenreefSync', at('Havenreef Sync'), ['no-uninstaller']),
    sized(real('Pixelgrove Paint', 'Pixelgrove Studio', '2026.3', 'msi', 'machine', '{0A1B2C3D-4E5F-4061-8273-8495A6B7C8D9}', at('Pixelgrove Paint'), ['duplicate']), 2914.3),
    sized(real('Ironbriar Shield', 'Ironbriar Security', '11.4', 'uninstall-entry', 'machine', 'IronbriarShield', at('Ironbriar Shield'), [{ denied: 'security-product' }]), 1273.8),
    sized(real('SpiderCleaner', 'Fahed Alhammadi', '0.2.3', 'uninstall-entry', 'current-user', 'SpiderCleaner', '~\\AppData\\Local\\SpiderCleaner', [{ denied: 'self-or-runtime' }]), 31.7),
    // Two MSI products whose entries lie in the machine's list, as Windows Installer writes them for a product of
    // one user too. Windows Installer has the first for this user and the second for nobody this user may ask about.
    sized(real(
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
    ), 96.4),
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
