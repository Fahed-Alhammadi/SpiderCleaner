//! The sizes the window shows: a memory of what the adapter said, and the mark "is being
//! measured" that keeps one measurement from being started twice.
//!
//! A size is read, never written. Nothing here is stored on disk: after a restart the memory
//! is empty. Nothing here leads to a plan or a move: a size is a number and a yes or no.

use spidercleaner_core::AppKey;
use spidercleaner_platform::AppSize;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Condvar, Mutex, MutexGuard};

/// How many sizes are kept at most. The oldest goes for one more.
pub const MAX_KEPT_SIZES: usize = 4096;

/// The applications that are being measured right now. One measurement per application at a
/// time: a walk through a large folder that is asked for again and again holds one thread.
#[derive(Default)]
pub struct Measuring {
    apps: Mutex<HashSet<AppKey>>,
}

/// Marks one application as "being measured" for as long as it lives. It takes the mark away
/// when it is dropped, so a measurement that panics leaves none behind.
pub struct Mark<'a> {
    of: &'a Measuring,
    app: &'a AppKey,
}

impl Drop for Mark<'_> {
    fn drop(&mut self) {
        self.of.apps().remove(self.app);
    }
}

impl Measuring {
    fn apps(&self) -> MutexGuard<'_, HashSet<AppKey>> {
        self.apps.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Marks `app` as being measured. `None` when it is marked already: the caller then
    /// starts no second measurement.
    pub fn begin<'a>(&'a self, app: &'a AppKey) -> Option<Mark<'a>> {
        // A mark is made only for a new entry: a mark takes its entry away when it goes.
        let new = self.apps().insert(app.clone());
        new.then(|| Mark { of: self, app })
    }

    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        self.apps().len()
    }
}

/// How many sizes are measured at the same time at most. A further request waits its turn.
pub const MAX_SIZE_MEASUREMENTS: usize = 4;

/// How many measurements of "data it keeps" run at the same time at most.
pub const MAX_DATA_MEASUREMENTS: usize = 2;

/// Lets at most `limit` measurements run at once. A further one waits until one ends.
///
/// The window asks for four sizes at a time, and that is only the window's manners. This is
/// the limit that holds whoever asks: each measurement can walk a large folder on a thread
/// of its own.
pub struct Turns {
    limit: usize,
    running: Mutex<usize>,
    ended: Condvar,
}

/// One running measurement. Its place is given back when it is dropped, so a measurement
/// that panics holds none.
pub struct Turn<'a> {
    of: &'a Turns,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut running = self.of.running();
        *running = running.saturating_sub(1);
        drop(running);
        self.of.ended.notify_one();
    }
}

impl Turns {
    /// `limit` is at least one: with none, nobody would ever get a turn.
    pub fn new(limit: usize) -> Self {
        Turns {
            limit: limit.max(1),
            running: Mutex::new(0),
            ended: Condvar::new(),
        }
    }

    fn running(&self) -> MutexGuard<'_, usize> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits until fewer than `limit` measurements run, then takes a place. The caller must
    /// hold no lock while it waits here: it can wait as long as a walk takes.
    pub fn wait(&self) -> Turn<'_> {
        let mut running = self.running();
        while *running >= self.limit {
            running = self.ended.wait(running).unwrap_or_else(|e| e.into_inner());
        }
        *running += 1;
        Turn { of: self }
    }

    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        *self.running()
    }
}

#[derive(Default)]
struct Kept {
    by_key: HashMap<AppKey, AppSize>,
    /// The keys in the order they came in, oldest first.
    order: VecDeque<AppKey>,
    /// Raised each time sizes are forgotten. A measurement that began under an older number
    /// is of an application as it was before: its answer is not kept.
    generation: u64,
}

/// The sizes in memory, by application.
pub struct SizeCache {
    kept: Mutex<Kept>,
    measuring: Measuring,
    max: usize,
}

impl Default for SizeCache {
    fn default() -> Self {
        Self::with_room_for(MAX_KEPT_SIZES)
    }
}

impl SizeCache {
    fn with_room_for(max: usize) -> Self {
        SizeCache {
            kept: Mutex::new(Kept::default()),
            measuring: Measuring::default(),
            max,
        }
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The size of `app`: the memory first, then `ask`, whose answer is kept. "Not known" is
    /// not kept: the next call asks again.
    ///
    /// Only one measurement runs for an application at a time. A call that comes while
    /// another one measures the same application answers "not known" at once and starts no
    /// second measurement.
    ///
    /// The lock is not held while `ask` runs, so a slow measurement holds up no other row.
    ///
    /// When sizes were forgotten while `ask` ran (the list was read anew, or all were
    /// cleared), the answer is given to this caller and not kept: it may be the size the
    /// application had before. The next call asks again.
    pub fn get(&self, app: &AppKey, ask: impl FnOnce() -> Option<AppSize>) -> Option<AppSize> {
        let began = {
            let kept = self.kept();
            if let Some(size) = kept.by_key.get(app) {
                return Some(*size);
            }
            kept.generation
        };
        // Dropped at every way out of here, also when `ask` panics.
        let mark = self.measuring.begin(app)?;
        let size = ask()?;
        self.keep(app, size, began);
        drop(mark);
        Some(size)
    }

    fn keep(&self, app: &AppKey, size: AppSize, began: u64) {
        let mut kept = self.kept();
        if kept.generation != began || kept.by_key.contains_key(app) || self.max == 0 {
            return;
        }
        while kept.by_key.len() >= self.max {
            let Some(oldest) = kept.order.pop_front() else {
                break;
            };
            kept.by_key.remove(&oldest);
        }
        kept.by_key.insert(app.clone(), size);
        kept.order.push_back(app.clone());
    }

    /// Forgets the sizes of the applications in `listed`, so each is asked anew when the
    /// window wants it next. Called when the list of applications was read anew: an
    /// application that was updated since then has another size. The sizes of applications
    /// that are not listed stay until they are the oldest.
    ///
    /// A measurement that runs right now began before the list was read: what it brings is
    /// not kept either.
    pub fn forget_listed<'a>(&self, listed: impl IntoIterator<Item = &'a AppKey>) {
        let mut kept = self.kept();
        kept.generation = kept.generation.wrapping_add(1);
        let mut forgot = false;
        for app in listed {
            forgot |= kept.by_key.remove(app).is_some();
        }
        if forgot {
            let Kept { by_key, order, .. } = &mut *kept;
            order.retain(|app| by_key.contains_key(app));
        }
    }

    /// Forgets every size, and keeps none that is being measured right now.
    pub fn clear(&self) {
        let mut kept = self.kept();
        kept.generation = kept.generation.wrapping_add(1);
        kept.by_key.clear();
        kept.order.clear();
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        let kept = self.kept();
        assert_eq!(kept.by_key.len(), kept.order.len());
        kept.by_key.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spidercleaner_core::{InstallSource, Scope};
    use std::cell::Cell;
    use std::sync::{Arc, mpsc};

    fn key(id: &str) -> AppKey {
        AppKey {
            source: InstallSource::AppBundle,
            scope: Scope::CurrentUser,
            id: id.parse().unwrap(),
        }
    }

    fn size(bytes: u64) -> Option<AppSize> {
        Some(AppSize {
            bytes,
            complete: true,
        })
    }

    #[test]
    fn a_size_is_asked_for_once_and_not_known_every_time() {
        let cache = SizeCache::default();
        let asked = Cell::new(0);
        let ask = |answer: Option<AppSize>| {
            asked.set(asked.get() + 1);
            answer
        };
        let notes = key("com.example.lumavane.notes");
        let first = cache.get(&notes, || ask(size(1))).unwrap();
        // The second answer would differ. It is never asked for.
        let second = cache.get(&notes, || ask(size(2))).unwrap();
        assert_eq!(asked.get(), 1);
        assert_eq!(first, second);
        // An incomplete size is an answer and is kept as one.
        let cut = key("com.example.cut");
        let incomplete = AppSize {
            bytes: 7,
            complete: false,
        };
        assert_eq!(cache.get(&cut, || ask(Some(incomplete))), Some(incomplete));
        assert_eq!(cache.get(&cut, || panic!("kept")), Some(incomplete));
        // Zero bytes is an answer too. "Not known" is none, and is asked for every time.
        let empty = key("com.example.empty");
        assert_eq!(cache.get(&empty, || ask(size(0))), size(0));
        assert_eq!(cache.get(&empty, || panic!("kept")), size(0));
        // The same identifier from another scope is another application.
        let mut other = notes.clone();
        other.scope = Scope::Machine;
        assert_eq!(cache.get(&other, || ask(None)), None);
        assert_eq!(cache.get(&other, || ask(None)), None);
        assert_eq!(asked.get(), 5);
        assert_eq!(cache.len(), 3);

        cache.clear();
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.get(&notes, || None), None);
    }

    #[test]
    fn the_oldest_size_goes_when_the_memory_is_full() {
        let cache = SizeCache::with_room_for(3);
        for n in 0..3 {
            cache.get(&key(&format!("com.example.app{n}")), || size(n));
        }
        assert_eq!(cache.len(), 3);
        // A read does not make a size newer: the order is the order of arrival.
        cache.get(&key("com.example.app0"), || panic!("kept"));
        cache.get(&key("com.example.app3"), || size(3));
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.get(&key("com.example.app0"), || None), None);
        for n in 1..=3 {
            cache.get(&key(&format!("com.example.app{n}")), || panic!("kept"));
        }
        // The real limit.
        assert_eq!(MAX_KEPT_SIZES, 4096);
        let cache = SizeCache::default();
        for n in 0..MAX_KEPT_SIZES as u64 + 5 {
            cache.get(&key(&format!("com.example.app{n}")), || size(n));
        }
        assert_eq!(cache.len(), MAX_KEPT_SIZES);
        assert_eq!(cache.get(&key("com.example.app4"), || None), None);
        cache.get(&key("com.example.app5"), || panic!("kept"));
    }

    #[test]
    fn a_second_call_for_a_size_that_is_being_measured_is_not_known_at_once() {
        let cache = Arc::new(SizeCache::default());
        let notes = key("com.example.lumavane.notes");
        let (started, has_started) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let first = {
            let (cache, notes) = (Arc::clone(&cache), notes.clone());
            std::thread::spawn(move || {
                cache.get(&notes, || {
                    started.send(()).unwrap();
                    // Hangs until the test lets go, as a walk through a huge bundle does.
                    released.recv().unwrap();
                    size(1)
                })
            })
        };
        has_started.recv().unwrap();
        assert_eq!(cache.measuring.count(), 1);
        // However often it is asked: no second measurement, no waiting, nothing kept.
        for _ in 0..3 {
            assert_eq!(cache.get(&notes, || panic!("a second measurement")), None);
        }
        assert_eq!(cache.len(), 0);
        // Another application is measured meanwhile.
        assert_eq!(cache.get(&key("com.example.other"), || size(2)), size(2));
        assert_eq!(cache.measuring.count(), 1);

        release.send(()).unwrap();
        assert_eq!(first.join().unwrap(), size(1));
        assert_eq!(cache.measuring.count(), 0);
        assert_eq!(cache.get(&notes, || panic!("kept")), size(1));
    }

    #[test]
    fn a_measurement_that_ends_without_a_size_or_panics_leaves_no_mark() {
        let cache = SizeCache::default();
        let notes = key("com.example.lumavane.notes");
        assert_eq!(cache.get(&notes, || None), None);
        assert_eq!(cache.measuring.count(), 0);
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            cache.get(&notes, || panic!("the measurement broke"))
        }));
        assert!(panicked.is_err());
        assert_eq!(cache.measuring.count(), 0);
        // The next call measures again.
        assert_eq!(cache.get(&notes, || size(1)), size(1));
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn the_sizes_of_listed_applications_are_forgotten_and_the_others_stay() {
        let cache = SizeCache::with_room_for(4);
        let keys: Vec<AppKey> = (0..4)
            .map(|n| key(&format!("com.example.app{n}")))
            .collect();
        for (n, app) in keys.iter().enumerate() {
            cache.get(app, || size(n as u64));
        }
        // The new list holds 1 and 3, and one that was never asked for.
        let never = key("com.example.never");
        cache.forget_listed([&keys[1], &keys[3], &never]);
        assert_eq!(cache.len(), 2);
        cache.get(&keys[0], || panic!("kept"));
        cache.get(&keys[2], || panic!("kept"));
        // 1 was updated since: it is asked anew and gets its new size.
        assert_eq!(cache.get(&keys[1], || size(11)), size(11));
        assert_eq!(cache.get(&keys[3], || None), None);
        assert_eq!(cache.len(), 3);
        // The order of arrival still holds: 0 is the oldest and goes first.
        cache.get(&keys[3], || size(3));
        cache.get(&never, || size(9));
        assert_eq!(cache.len(), 4);
        assert_eq!(cache.get(&keys[0], || None), None);
        cache.forget_listed([]);
        assert_eq!(cache.len(), 4);
    }

    /// Starts a measurement of `app` on a thread of its own that hangs in `ask` until the
    /// returned sender is used, and waits until it hangs there.
    fn hanging(
        cache: &Arc<SizeCache>,
        app: &AppKey,
        answer: Option<AppSize>,
    ) -> (mpsc::Sender<()>, std::thread::JoinHandle<Option<AppSize>>) {
        let (started, has_started) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let (cache, app) = (Arc::clone(cache), app.clone());
        let thread = std::thread::spawn(move || {
            cache.get(&app, || {
                started.send(()).unwrap();
                released.recv().unwrap();
                answer
            })
        });
        has_started.recv().unwrap();
        (release, thread)
    }

    #[test]
    fn a_size_measured_across_a_new_reading_of_the_list_is_not_kept() {
        let cache = Arc::new(SizeCache::default());
        let notes = key("com.example.lumavane.notes");
        let other = key("com.example.other");

        // The list is read anew while the walk runs: the application may have been updated.
        let (release, walk) = hanging(&cache, &notes, size(1));
        cache.forget_listed([&notes]);
        release.send(()).unwrap();
        // The caller that waited gets its answer. It is not kept.
        assert_eq!(walk.join().unwrap(), size(1));
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.measuring.count(), 0);
        // The next call measures anew and gets the new size, which is kept.
        assert_eq!(cache.get(&notes, || size(2)), size(2));
        assert_eq!(cache.get(&notes, || panic!("kept")), size(2));

        // The same when the new list does not name the application, or names nothing: the
        // walk began before that reading, whatever it found.
        for listed in [vec![&other], vec![]] {
            cache.clear();
            let (release, walk) = hanging(&cache, &notes, size(3));
            cache.forget_listed(listed);
            release.send(()).unwrap();
            assert_eq!(walk.join().unwrap(), size(3));
            assert_eq!(cache.len(), 0);
        }

        // The same when everything is forgotten (a new sample system).
        let (release, walk) = hanging(&cache, &notes, size(4));
        cache.clear();
        release.send(()).unwrap();
        assert_eq!(walk.join().unwrap(), size(4));
        assert_eq!(cache.len(), 0);

        // A walk that began after the list was read is kept, as before.
        cache.forget_listed([&notes]);
        let (release, walk) = hanging(&cache, &notes, size(5));
        // A size that another walk brings meanwhile is no new reading of the list.
        assert_eq!(cache.get(&other, || size(9)), size(9));
        release.send(()).unwrap();
        assert_eq!(walk.join().unwrap(), size(5));
        assert_eq!(cache.get(&notes, || panic!("kept")), size(5));
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn a_fifth_measurement_waits_until_one_of_four_ends() {
        let turns = Arc::new(Turns::new(4));
        let four: Vec<Turn<'_>> = (0..4).map(|_| turns.wait()).collect();
        assert_eq!(turns.count(), 4);
        let (got, has_got) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let fifth = {
            let turns = Arc::clone(&turns);
            std::thread::spawn(move || {
                let turn = turns.wait();
                got.send(()).unwrap();
                released.recv().unwrap();
                drop(turn);
            })
        };
        // It does not get in while the four run.
        assert!(
            has_got
                .recv_timeout(std::time::Duration::from_millis(300))
                .is_err()
        );
        assert_eq!(turns.count(), 4);
        let mut four = four;
        drop(four.pop());
        // One ended: the fifth runs, and again four run.
        has_got
            .recv_timeout(std::time::Duration::from_secs(120))
            .expect("the fifth measurement never got its turn");
        assert_eq!(turns.count(), 4);
        release.send(()).unwrap();
        fifth.join().unwrap();
        assert_eq!(turns.count(), 3);
        drop(four);
        assert_eq!(turns.count(), 0);
        // The real limits.
        assert_eq!((MAX_SIZE_MEASUREMENTS, MAX_DATA_MEASUREMENTS), (4, 2));
        // No limit of zero: somebody must be able to measure.
        drop(Turns::new(0).wait());
    }

    #[test]
    fn a_measurement_that_panics_gives_its_turn_back() {
        let turns = Turns::new(1);
        for _ in 0..3 {
            let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _turn = turns.wait();
                panic!("the measurement broke");
            }));
            assert!(panicked.is_err());
            assert_eq!(turns.count(), 0);
        }
        // The one place is free: this would wait for ever otherwise.
        let turn = turns.wait();
        assert_eq!(turns.count(), 1);
        drop(turn);
    }

    #[test]
    fn one_mark_per_application_and_it_goes_when_it_is_dropped() {
        let measuring = Measuring::default();
        let (notes, other) = (key("com.example.lumavane.notes"), key("com.example.other"));
        let first = measuring.begin(&notes).unwrap();
        assert!(measuring.begin(&notes).is_none());
        // The refused second call took nothing away.
        assert!(measuring.begin(&notes).is_none());
        let second = measuring.begin(&other).unwrap();
        assert_eq!(measuring.count(), 2);
        drop(first);
        assert!(measuring.begin(&notes).is_some());
        drop(second);
        assert_eq!(measuring.count(), 0);
    }
}
