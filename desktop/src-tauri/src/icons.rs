//! The icons the window shows: SpiderCleaner's own, and a memory of the ones the adapter gave.
//!
//! An icon is read, never written. Nothing here is stored on disk: after a restart the memory
//! is empty. An application that was uninstalled in this run keeps its icon here, so the
//! result, the leftovers, Recovery and History can still show it.
//!
//! SpiderCleaner's own row gets the icon this build carries. The adapter is not asked for it.

use spidercleaner_core::AppKey;
use spidercleaner_platform::AppIcon;
use spidercleaner_platform::deny::{SELF_RULES, denied};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::Duration;

/// How many icons are kept at most. The oldest goes for one more.
pub const MAX_KEPT_ICONS: usize = 512;

/// How many bytes the kept icons have together at most: 32 MiB. The oldest go first.
pub const MAX_KEPT_BYTES: usize = 33_554_432;

/// The app's own icon, 128 pixels wide and high, as the bundle carries it.
const OWN_ICON: &[u8] = include_bytes!("../icons/128x128.png");

/// True for SpiderCleaner itself: an identifier the deny rules of every system name as its
/// own. The same rules keep it from being offered for uninstalling.
pub fn is_own(app: &AppKey) -> bool {
    // Only the identifier is known here, so the rule for the name finds nothing.
    !denied(&[SELF_RULES], app.id.as_str(), "", None).is_empty()
}

#[derive(Default)]
struct Kept {
    by_key: HashMap<AppKey, Arc<AppIcon>>,
    /// The keys in the order they came in, oldest first.
    order: VecDeque<AppKey>,
    /// The bytes of all kept icons together.
    bytes: usize,
    /// The applications whose icon is being read right now.
    in_flight: HashSet<AppKey>,
}

impl Kept {
    fn remove(&mut self, app: &AppKey) {
        if let Some(icon) = self.by_key.remove(app) {
            self.bytes -= icon.bytes().len();
        }
    }
}

/// The icons in memory, by application.
pub struct IconCache {
    own: Option<Arc<AppIcon>>,
    kept: Mutex<Kept>,
    max: usize,
    max_bytes: usize,
}

impl Default for IconCache {
    fn default() -> Self {
        Self::with_room_for(MAX_KEPT_ICONS, MAX_KEPT_BYTES)
    }
}

/// Marks one application as "being read" for as long as it lives. It takes the mark away
/// when it is dropped, so a read that panics leaves none behind.
struct Reading<'a> {
    cache: &'a IconCache,
    app: &'a AppKey,
}

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        self.cache.kept().in_flight.remove(self.app);
    }
}

impl IconCache {
    fn with_room_for(max: usize, max_bytes: usize) -> Self {
        IconCache {
            own: AppIcon::from_bytes(OWN_ICON.to_vec()).map(Arc::new),
            kept: Mutex::new(Kept::default()),
            max,
            max_bytes,
        }
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The icon of `app`. SpiderCleaner's own first, then the memory, then `ask`, whose answer
    /// is kept. "No icon" is not kept: the next call asks again.
    ///
    /// Only one read runs for an application at a time. A call that comes while another one
    /// reads the same icon answers "no icon" at once and starts no second read. So a read
    /// that never ends holds one thread, however often the icon is asked for.
    ///
    /// The lock is not held while `ask` runs, so a slow read holds up no other row.
    pub fn get(&self, app: &AppKey, ask: impl FnOnce() -> Option<AppIcon>) -> Option<Arc<AppIcon>> {
        if is_own(app) {
            return self.own.clone();
        }
        {
            let mut kept = self.kept();
            if let Some(icon) = kept.by_key.get(app) {
                return Some(Arc::clone(icon));
            }
            if !kept.in_flight.insert(app.clone()) {
                return None;
            }
        }
        // Dropped at every way out of here, also when `ask` panics.
        let reading = Reading { cache: self, app };
        let icon = Arc::new(ask()?);
        self.keep(app, &icon);
        drop(reading);
        Some(icon)
    }

    /// As [`IconCache::get`], but the read runs on a helper thread and this call waits for it
    /// at most `wait`. After that it answers "no icon" and goes on. The helper may end later.
    /// Its answer is then kept for the next call.
    pub fn get_within(
        self: &Arc<Self>,
        app: &AppKey,
        wait: Duration,
        ask: impl FnOnce() -> Option<AppIcon> + Send + 'static,
    ) -> Option<Arc<AppIcon>> {
        let (answer, answered) = mpsc::channel();
        let cache = Arc::clone(self);
        let key = app.clone();
        std::thread::Builder::new()
            .name("icon-read".to_owned())
            .spawn(move || {
                // Nobody listens any more after the wait. That is no failure.
                let _ = answer.send(cache.get(&key, ask));
            })
            .ok()?;
        // A helper that panicked closes the channel: no icon, at once.
        answered.recv_timeout(wait).ok().flatten()
    }

    /// Keeps `icon` for `app` unless one is kept already. The oldest icons go until there is
    /// room for it, by count and by bytes.
    pub fn keep(&self, app: &AppKey, icon: &Arc<AppIcon>) {
        let size = icon.bytes().len();
        let mut kept = self.kept();
        if kept.by_key.contains_key(app) || size > self.max_bytes || self.max == 0 {
            return;
        }
        while kept.by_key.len() >= self.max || kept.bytes + size > self.max_bytes {
            let Some(oldest) = kept.order.pop_front() else {
                break;
            };
            kept.remove(&oldest);
        }
        kept.by_key.insert(app.clone(), Arc::clone(icon));
        kept.order.push_back(app.clone());
        kept.bytes += size;
    }

    /// Forgets the icons of the applications in `listed`, so each is read anew when it is
    /// asked for next. Called when the list of applications was read anew: an application
    /// that was replaced since then gets its new picture. The icons of applications that are
    /// not listed stay. Those were removed, and their pages still show them.
    pub fn forget_listed<'a>(&self, listed: impl IntoIterator<Item = &'a AppKey>) {
        let mut kept = self.kept();
        let mut forgot = false;
        for app in listed {
            if kept.by_key.contains_key(app) {
                kept.remove(app);
                forgot = true;
            }
        }
        if forgot {
            let Kept { by_key, order, .. } = &mut *kept;
            order.retain(|app| by_key.contains_key(app));
        }
    }

    /// Forgets every icon but the app's own.
    pub fn clear(&self) {
        let mut kept = self.kept();
        kept.by_key.clear();
        kept.order.clear();
        kept.bytes = 0;
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        let kept = self.kept();
        assert_eq!(kept.by_key.len(), kept.order.len());
        let bytes: usize = kept.by_key.values().map(|icon| icon.bytes().len()).sum();
        assert_eq!(kept.bytes, bytes);
        assert!(kept.bytes <= self.max_bytes);
        kept.by_key.len()
    }

    #[cfg(test)]
    fn reading(&self) -> usize {
        self.kept().in_flight.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spidercleaner_core::{InstallSource, Scope};
    use spidercleaner_platform::{ICON_MAX_BYTES, IconFormat};
    use std::cell::Cell;

    fn key(id: &str) -> AppKey {
        AppKey {
            source: InstallSource::AppBundle,
            scope: Scope::CurrentUser,
            id: id.parse().unwrap(),
        }
    }

    fn svg(mark: usize) -> Option<AppIcon> {
        AppIcon::from_bytes(
            format!(r#"<svg xmlns="http://www.w3.org/2000/svg" id="i{mark}"/>"#).into_bytes(),
        )
    }

    #[test]
    fn the_own_icon_is_the_bundled_png_and_passes_the_check() {
        assert!(OWN_ICON.len() <= ICON_MAX_BYTES);
        let cache = IconCache::default();
        let own = cache
            .own
            .clone()
            .expect("the bundled icon is a PNG below the limit");
        assert_eq!(own.format(), IconFormat::Png);
        assert_eq!(own.bytes(), OWN_ICON);
        // 128 x 128, as the header says (width and height follow the first chunk's name).
        assert_eq!(&OWN_ICON[16..24], [0, 0, 0, 128, 0, 0, 0, 128]);
    }

    #[test]
    fn spidercleaner_itself_is_known_by_its_identifier_only() {
        for id in [
            "io.spidercleaner.desktop",
            "io.spidercleaner.desktop.dev",
            "spidercleaner",
            "SpiderCleaner",
        ] {
            assert!(is_own(&key(id)), "{id}");
        }
        for id in [
            "io.spidercleaner.desktop2",
            "com.example.spidercleaner",
            "spidercleaner-tools",
            "com.example.lumavane.notes",
        ] {
            assert!(!is_own(&key(id)), "{id}");
        }
    }

    #[test]
    fn the_own_icon_is_served_without_asking() {
        let cache = IconCache::default();
        let icon = cache
            .get(&key("io.spidercleaner.desktop"), || {
                panic!("asked for the own icon")
            })
            .unwrap();
        assert_eq!(icon.bytes(), OWN_ICON);
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn an_icon_is_asked_for_once_and_no_icon_every_time() {
        let cache = IconCache::default();
        let asked = Cell::new(0);
        let ask = |answer: Option<AppIcon>| {
            asked.set(asked.get() + 1);
            answer
        };
        let notes = key("com.example.lumavane.notes");
        let first = cache.get(&notes, || ask(svg(1))).unwrap();
        // The second answer would differ. It is never asked for.
        let second = cache.get(&notes, || ask(svg(2))).unwrap();
        assert_eq!(asked.get(), 1);
        assert_eq!(first, second);
        // The same identifier from another source is another application.
        let mut other = notes.clone();
        other.scope = Scope::Machine;
        assert_eq!(cache.get(&other, || ask(None)), None);
        assert_eq!(cache.get(&other, || ask(None)), None);
        assert_eq!(asked.get(), 3);
        assert_eq!(cache.len(), 1);
        assert!(cache.get(&other, || ask(svg(3))).is_some());
        assert_eq!(cache.len(), 2);

        cache.clear();
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.get(&notes, || None), None);
    }

    #[test]
    fn the_oldest_icon_goes_when_the_memory_is_full() {
        let cache = IconCache::with_room_for(3, MAX_KEPT_BYTES);
        for n in 0..3 {
            cache
                .get(&key(&format!("com.example.app{n}")), || svg(n))
                .unwrap();
        }
        assert_eq!(cache.len(), 3);
        // A read does not make an icon newer: the order is the order of arrival.
        cache
            .get(&key("com.example.app0"), || panic!("kept"))
            .unwrap();
        cache.get(&key("com.example.app3"), || svg(3)).unwrap();
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.get(&key("com.example.app0"), || None), None);
        for n in 1..=3 {
            cache
                .get(&key(&format!("com.example.app{n}")), || panic!("kept"))
                .unwrap();
        }
        // The real limit.
        let cache = IconCache::default();
        for n in 0..MAX_KEPT_ICONS + 5 {
            cache
                .get(&key(&format!("com.example.app{n}")), || svg(n))
                .unwrap();
        }
        assert_eq!(cache.len(), MAX_KEPT_ICONS);
        assert_eq!(MAX_KEPT_ICONS, 512);
    }

    /// An SVG of exactly `len` bytes.
    fn svg_of(len: usize) -> Option<AppIcon> {
        let mut text = r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#.to_owned();
        assert!(len >= text.len());
        text.push_str(&" ".repeat(len - text.len()));
        AppIcon::from_bytes(text.into_bytes())
    }

    #[test]
    fn the_oldest_icons_go_when_the_bytes_are_full() {
        // Room for 250 bytes, and for more icons than will come.
        let cache = IconCache::with_room_for(100, 250);
        for n in 0..2 {
            cache
                .get(&key(&format!("com.example.app{n}")), || svg_of(100))
                .unwrap();
        }
        assert_eq!(cache.len(), 2);
        // Exactly full with the third one.
        cache.get(&key("com.example.app2"), || svg_of(50)).unwrap();
        assert_eq!(cache.len(), 3);
        // One byte more than fits: the oldest goes, and only that one.
        cache.get(&key("com.example.app3"), || svg_of(60)).unwrap();
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.get(&key("com.example.app0"), || None), None);
        cache
            .get(&key("com.example.app1"), || panic!("kept"))
            .unwrap();
        // A large one pushes out as many as it needs.
        cache.get(&key("com.example.app4"), || svg_of(240)).unwrap();
        assert_eq!(cache.len(), 1);
        // One that can never fit is served and not kept. The others stay.
        let large = cache.get(&key("com.example.app5"), || svg_of(251)).unwrap();
        assert_eq!(large.bytes().len(), 251);
        assert_eq!(cache.len(), 1);
        cache
            .get(&key("com.example.app4"), || panic!("kept"))
            .unwrap();

        // The real limit: 32 MiB, which is fewer than 512 icons of the largest size.
        assert_eq!(MAX_KEPT_BYTES, 32 * 1024 * 1024);
        const { assert!(MAX_KEPT_ICONS * ICON_MAX_BYTES > MAX_KEPT_BYTES) };
        let cache = IconCache::default();
        let most = spidercleaner_platform::icon::SVG_MAX_BYTES;
        let fit = MAX_KEPT_BYTES / most;
        for n in 0..fit + 3 {
            cache
                .get(&key(&format!("com.example.app{n}")), || svg_of(most))
                .unwrap();
        }
        assert_eq!(cache.len(), fit);
        assert_eq!(cache.get(&key("com.example.app2"), || None), None);
        cache
            .get(&key("com.example.app3"), || panic!("kept"))
            .unwrap();
    }

    #[test]
    fn a_second_call_for_an_icon_that_is_being_read_gets_no_icon_at_once() {
        let cache = Arc::new(IconCache::default());
        let notes = key("com.example.lumavane.notes");
        let (started, has_started) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let first = {
            let (cache, notes) = (Arc::clone(&cache), notes.clone());
            std::thread::spawn(move || {
                cache.get(&notes, || {
                    started.send(()).unwrap();
                    // Hangs until the test lets go, as a read from a dead network path does.
                    released.recv().unwrap();
                    svg(1)
                })
            })
        };
        has_started.recv().unwrap();
        assert_eq!(cache.reading(), 1);
        // However often it is asked: no second read, and no waiting.
        for _ in 0..3 {
            assert_eq!(cache.get(&notes, || panic!("a second read")), None);
        }
        // Another application is read meanwhile.
        assert!(cache.get(&key("com.example.other"), || svg(2)).is_some());
        assert_eq!(cache.reading(), 1);

        release.send(()).unwrap();
        let read = first.join().unwrap().unwrap();
        assert_eq!(cache.reading(), 0);
        assert_eq!(cache.get(&notes, || panic!("kept")).unwrap(), read);
    }

    #[test]
    fn a_read_that_ends_without_an_icon_or_panics_leaves_no_mark() {
        let cache = IconCache::default();
        let notes = key("com.example.lumavane.notes");
        assert_eq!(cache.get(&notes, || None), None);
        assert_eq!(cache.reading(), 0);
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            cache.get(&notes, || panic!("the read broke"))
        }));
        assert!(panicked.is_err());
        assert_eq!(cache.reading(), 0);
        // The next call reads again.
        assert!(cache.get(&notes, || svg(1)).is_some());
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn a_read_that_hangs_is_waited_for_only_so_long_and_may_fill_the_memory_later() {
        let cache = Arc::new(IconCache::default());
        let notes = key("com.example.lumavane.notes");
        let (release, released) = mpsc::channel::<()>();
        let (ended, has_ended) = mpsc::channel();
        // The read ends only when the test lets go, so the wait always runs out.
        let none = cache.get_within(&notes, Duration::from_millis(20), move || {
            released.recv().unwrap();
            ended.send(()).unwrap();
            svg(1)
        });
        assert_eq!(none, None);
        assert_eq!(cache.reading(), 1);
        assert_eq!(cache.len(), 0);
        // Asked again while the helper hangs: no second helper.
        let again = cache.get_within(&notes, Duration::from_secs(600), || panic!("a second read"));
        assert_eq!(again, None);

        release.send(()).unwrap();
        has_ended.recv().unwrap();
        // The helper keeps its answer a moment after the read ended.
        while cache.reading() == 1 {
            std::thread::yield_now();
        }
        assert_eq!(cache.len(), 1);
        assert!(cache.get(&notes, || panic!("kept")).is_some());
    }

    #[test]
    fn a_read_on_the_helper_answers_as_a_plain_read_does() {
        let cache = Arc::new(IconCache::default());
        let notes = key("com.example.lumavane.notes");
        let long = Duration::from_secs(600);
        let icon = cache.get_within(&notes, long, || svg(1)).unwrap();
        assert_eq!(Some(icon), svg(1).map(Arc::new));
        assert!(cache.get_within(&notes, long, || panic!("kept")).is_some());
        assert_eq!(
            cache.get_within(&key("com.example.none"), long, || None),
            None
        );
        // A helper that panics is "no icon" at once, not a wait of ten minutes.
        let broken = key("com.example.broken");
        assert_eq!(
            cache.get_within(&broken, long, || panic!("the read broke")),
            None
        );
        assert_eq!(cache.reading(), 0);
        // The own icon needs no read.
        let own = key("io.spidercleaner.desktop");
        assert!(cache.get_within(&own, long, || panic!("asked")).is_some());
    }

    #[test]
    fn the_icons_of_listed_applications_are_forgotten_and_the_others_stay() {
        let cache = IconCache::with_room_for(4, MAX_KEPT_BYTES);
        let keys: Vec<AppKey> = (0..4)
            .map(|n| key(&format!("com.example.app{n}")))
            .collect();
        for (n, app) in keys.iter().enumerate() {
            cache.get(app, || svg(n)).unwrap();
        }
        // The new list holds 1 and 3, and one that was never asked for.
        let never = key("com.example.never");
        cache.forget_listed([&keys[1], &keys[3], &never]);
        assert_eq!(cache.len(), 2);
        // 0 and 2 are no longer installed: their pictures stay for the pages that show them.
        cache.get(&keys[0], || panic!("kept")).unwrap();
        cache.get(&keys[2], || panic!("kept")).unwrap();
        // 1 was replaced since: it is read anew and gets its new picture.
        let new = cache.get(&keys[1], || svg(11)).unwrap();
        assert_eq!(Some(new), svg(11).map(Arc::new));
        assert_eq!(cache.get(&keys[3], || None), None);
        assert_eq!(cache.len(), 3);
        // The order of arrival still holds: 0 is the oldest and goes first.
        cache.get(&keys[3], || svg(3)).unwrap();
        cache.get(&never, || svg(9)).unwrap();
        assert_eq!(cache.len(), 4);
        assert_eq!(cache.get(&keys[0], || None), None);
        cache.forget_listed([]);
        assert_eq!(cache.len(), 4);
    }

    #[test]
    fn an_icon_is_put_back_only_where_none_is_kept() {
        let cache = IconCache::default();
        let notes = key("com.example.lumavane.notes");
        let old = Arc::new(svg(1).unwrap());
        cache.keep(&notes, &old);
        assert_eq!(cache.len(), 1);
        cache.keep(&notes, &Arc::new(svg(2).unwrap()));
        assert_eq!(cache.get(&notes, || panic!("kept")).unwrap(), old);
        assert_eq!(cache.len(), 1);
    }
}
