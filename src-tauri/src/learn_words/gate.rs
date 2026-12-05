//! Orders the watcher and its effects against turning learning Off.
//!
//! One lock covers the Off switch, the start of a watch and every effect of a
//! correction (counting, the suggestion, the automatic addition). Turning Off
//! takes the lock, saves the setting and moves both counters on: a watch
//! started before it stops at its next poll, one that starts after it sees
//! Off, and a correction read before it never takes effect.

use std::sync::{Mutex, MutexGuard, PoisonError};

/// What a watch holds: the watch it is, and the Off epoch it started in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Ticket {
    watch: u64,
    epoch: u64,
}

#[derive(Debug, Default)]
struct State {
    /// Moves on when a watch starts, the next dictation starts, or Off.
    watch: u64,
    /// Moves on when learning is turned Off.
    epoch: u64,
}

#[derive(Debug, Default)]
pub(super) struct Gate {
    state: Mutex<State>,
}

impl Gate {
    pub const fn new() -> Self {
        Self {
            state: Mutex::new(State { watch: 0, epoch: 0 }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts a watch unless `is_off`, read under the lock, says learning is off.
    pub fn start_watch(&self, is_off: impl FnOnce() -> bool) -> Option<Ticket> {
        let mut state = self.lock();
        if is_off() {
            return None;
        }
        state.watch += 1;
        Some(Ticket {
            watch: state.watch,
            epoch: state.epoch,
        })
    }

    /// Whether `ticket` is still the current watch.
    pub fn is_watching(&self, ticket: &Ticket) -> bool {
        let state = self.lock();
        state.watch == ticket.watch && state.epoch == ticket.epoch
    }

    /// Ends the current watch (the next dictation is starting).
    pub fn stop_watch(&self) {
        self.lock().watch += 1;
    }

    /// Runs `save`, which turns learning Off, under the lock. Only when it
    /// succeeds are the current watch and every pending effect cancelled, so a
    /// failed save leaves the previous mode working as before.
    pub fn turn_off<T, E>(&self, save: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        let mut state = self.lock();
        let saved = save()?;
        state.watch += 1;
        state.epoch += 1;
        Ok(saved)
    }

    /// Runs `effect` under the lock unless learning was turned Off since
    /// `ticket` was issued. A watch the next dictation ended still commits
    /// what the user settled before it.
    pub fn commit<R>(&self, ticket: &Ticket, effect: impl FnOnce() -> R) -> Option<R> {
        let state = self.lock();
        (state.epoch == ticket.epoch).then(effect)
    }
}
