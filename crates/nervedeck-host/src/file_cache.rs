//! A list kept in a JSON file and in memory (plans/DECK_CLEANUP_PLAN.md, phase 1).
//!
//! The paired phones and the hardware devices' settings are small lists the deck path asks about on
//! every device command, every connect and every profile save. They were read from disk and parsed
//! each time. Now the file is read once, on first use; every write goes through the module that owns
//! the file, which saves the file and then replaces the list here (write-through), so the list in
//! memory is what the file holds. Editing the file by hand while NerveDeck runs is not picked up.
//!
//! The lock is a leaf: nothing is called while it is held except the `load` closure on the first
//! use (a file read) and the caller's own closure, which must not take another lock.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

pub struct ListCache<T> {
    list: Mutex<Option<Vec<T>>>,
    /// Held from reading the list until its change is written.
    changing: Mutex<()>,
    reads: AtomicU64,
}

impl<T: Clone> ListCache<T> {
    pub const fn new() -> Self {
        Self { list: Mutex::new(None), changing: Mutex::new(()), reads: AtomicU64::new(0) }
    }

    /// Run `f` on the list. `load` reads the file; it runs on the first use only.
    pub fn with<R>(&self, load: impl FnOnce() -> Vec<T>, f: impl FnOnce(&[T]) -> R) -> R {
        let mut guard = self.list.lock().unwrap_or_else(|e| e.into_inner());
        let list = guard.get_or_insert_with(|| {
            self.reads.fetch_add(1, Ordering::Relaxed);
            load()
        });
        f(list)
    }

    /// A copy of the list.
    pub fn get(&self, load: impl FnOnce() -> Vec<T>) -> Vec<T> {
        self.with(load, <[T]>::to_vec)
    }

    /// Change the list and `write` the file. Nobody else changes it between the two, so of two changes made at the
    /// same moment (two plugins that start together) neither is lost. `f` gives None when there is nothing to write.
    pub fn change<R>(&self, load: impl FnOnce() -> Vec<T>, write: impl FnOnce(&[T]), f: impl FnOnce(&mut Vec<T>) -> Option<R>) -> Option<R> {
        let _alone = self.changing();
        let mut list = self.get(load);
        let done = f(&mut list)?;
        write(&list);
        self.set(list);
        Some(done)
    }

    /// Nobody else changes the list while this is held. For a change that is more than [`Self::change`].
    pub fn changing(&self) -> MutexGuard<'_, ()> {
        self.changing.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Replace the list: the file now holds exactly this.
    pub fn set(&self, list: Vec<T>) {
        *self.list.lock().unwrap_or_else(|e| e.into_inner()) = Some(list);
    }

    /// How many times the file was read (tests: it is once, however often the list is asked for).
    #[cfg(test)]
    pub fn reads(&self) -> u64 {
        self.reads.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_read_once_however_often_the_list_is_asked_for() {
        let cache: ListCache<String> = ListCache::new();
        let load = || vec!["a".to_owned(), "b".to_owned()];
        for _ in 0..1000 {
            assert_eq!(cache.with(load, |l| l.len()), 2);
        }
        assert_eq!(cache.get(|| unreachable!("already loaded")), ["a", "b"]);
        assert_eq!(cache.reads(), 1);
    }

    #[test]
    fn a_write_replaces_the_list_without_reading_the_file_again() {
        let cache: ListCache<u32> = ListCache::new();
        assert_eq!(cache.get(|| vec![1]), [1]);
        cache.set(vec![2, 3]);
        assert_eq!(cache.get(|| unreachable!("a write is the list now")), [2, 3]);
        assert_eq!(cache.reads(), 1);
    }

    #[test]
    fn a_write_before_the_first_read_is_the_list_too() {
        let cache: ListCache<u32> = ListCache::new();
        cache.set(vec![9]);
        assert_eq!(cache.get(|| unreachable!("set first")), [9]);
        assert_eq!(cache.reads(), 0);
    }

    #[test]
    fn a_copy_is_a_copy() {
        let cache: ListCache<String> = ListCache::new();
        let mut mine = cache.get(|| vec!["x".to_owned()]);
        mine.push("y".to_owned());
        assert_eq!(cache.get(|| unreachable!()), ["x"], "changing the copy does not change the list");
    }

    /// Two plugins that attach their devices together: one device was missing afterwards.
    #[test]
    fn changes_made_at_the_same_moment_are_all_kept() {
        let cache: ListCache<u64> = ListCache::new();
        let file = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for t in 0..8 {
                let (cache, file) = (&cache, &file);
                s.spawn(move || {
                    for i in 0..20 {
                        let write = |list: &[u64]| {
                            std::thread::sleep(std::time::Duration::from_micros(50));
                            *file.lock().unwrap() = list.to_vec();
                        };
                        cache.change(Vec::new, write, |list| Some(list.push(t * 100 + i)));
                    }
                });
            }
        });
        assert_eq!(cache.get(Vec::new).len(), 160);
        assert_eq!(*file.lock().unwrap(), cache.get(Vec::new), "the file holds the same");
        assert_eq!(cache.change(Vec::new, |_| panic!("nothing to write"), |_| None::<()>), None);
    }

    #[test]
    fn many_threads_read_and_write_without_losing_the_last_write() {
        let cache: std::sync::Arc<ListCache<u64>> = std::sync::Arc::new(ListCache::new());
        let mut hs = Vec::new();
        for t in 0..8u64 {
            let c = cache.clone();
            hs.push(std::thread::spawn(move || {
                for i in 0..200 {
                    c.get(Vec::new);
                    if i % 50 == 0 {
                        c.set(vec![t]);
                    }
                }
            }));
        }
        for h in hs {
            h.join().unwrap();
        }
        let last = cache.get(|| unreachable!());
        assert_eq!(last.len(), 1, "a whole list, never a mix");
    }
}
