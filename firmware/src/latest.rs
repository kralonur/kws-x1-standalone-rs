//! The newest value of something, shared between tasks and interrupts.
//! Readers poll it, so unlike `embassy_sync::watch::Watch` nothing can wait.

use core::cell::{Cell, RefCell};
use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex};

/// Without a value it is all zeros, so its static takes no flash.
pub struct Latest<T>(Mutex<CriticalSectionRawMutex, RefCell<State<T>>>);

struct State<T> {
    /// Counts the values sent; 0 before the first.
    count: u32,
    /// `Cell` hides the bit patterns `T` never uses. `None` would otherwise
    /// be one of them, and the whole static a nonzero image in flash.
    value: Option<Cell<T>>,
}

impl<T> Latest<T> {
    pub const fn new() -> Self {
        Self(Mutex::new(RefCell::new(State {
            count: 0,
            value: None,
        })))
    }

    fn lock<R>(&self, access: impl FnOnce(&mut State<T>) -> R) -> R {
        self.0.lock(|state| access(&mut state.borrow_mut()))
    }

    pub fn send(&self, value: T) {
        self.lock(|state| state.send(value));
    }

    /// Send `value` unless it is the value already there.
    pub fn send_changed(&self, value: T)
    where
        T: PartialEq,
    {
        self.lock(|state| {
            if state
                .value
                .as_mut()
                .is_none_or(|old| *old.get_mut() != value)
            {
                state.send(value);
            }
        });
    }

    /// Read the value in place. Interrupts are masked meanwhile: keep it short.
    pub fn with<R>(&self, read: impl FnOnce(&T) -> R) -> Option<R> {
        self.lock(|state| state.value.as_mut().map(|value| read(value.get_mut())))
    }

    pub fn get(&self) -> Option<T>
    where
        T: Copy,
    {
        self.with(|value| *value)
    }

    pub fn updates(&self) -> Updates<'_, T> {
        Updates {
            latest: self,
            seen: 0,
        }
    }
}

impl<T> State<T> {
    fn send(&mut self, value: T) {
        self.count = self.count.wrapping_add(1);
        self.value = Some(Cell::new(value));
    }
}

/// One reader's place in the values sent.
pub struct Updates<'a, T> {
    latest: &'a Latest<T>,
    seen: u32,
}

impl<T: Copy> Updates<'_, T> {
    /// The newest value, if it was sent after the last one returned here.
    pub fn next(&mut self) -> Option<T> {
        self.latest.lock(|state| {
            if state.count == self.seen {
                return None;
            }
            self.seen = state.count;
            state.value.as_ref().map(Cell::get)
        })
    }
}
