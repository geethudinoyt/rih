//! Zero-dependency fine-grained reactive signals.

use std::cell::RefCell;
use std::rc::Rc;

type Listener = Box<dyn Fn()>;

struct SignalInner<T> {
    value: T,
    listeners: Vec<Listener>,
}

/// A reactive value container that notifies subscribers on change.
pub struct Signal<T> {
    inner: Rc<RefCell<SignalInner<T>>>,
}

impl<T> Clone for Signal<T> {
    fn clone(&self) -> Self {
        Self {
            inner: Rc::clone(&self.inner),
        }
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Signal<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Signal")
            .field("value", &self.inner.borrow().value)
            .finish()
    }
}

impl<T> Signal<T> {
    pub fn new(value: T) -> Self {
        Self {
            inner: Rc::new(RefCell::new(SignalInner {
                value,
                listeners: Vec::new(),
            })),
        }
    }

    /// Registers a callback invoked whenever the signal is updated.
    pub fn subscribe(&self, callback: impl Fn() + 'static) {
        self.inner.borrow_mut().listeners.push(Box::new(callback));
    }

    /// Replaces the value and notifies all subscribers.
    pub fn set(&self, value: T) {
        {
            self.inner.borrow_mut().value = value;
        }
        self.notify();
    }

    /// Mutates the value in place and notifies all subscribers.
    pub fn update(&self, f: impl FnOnce(&mut T)) {
        {
            f(&mut self.inner.borrow_mut().value);
        }
        self.notify();
    }

    /// Borrows the current value without cloning.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.inner.borrow().value)
    }

    fn notify(&self) {
        let count = self.inner.borrow().listeners.len();
        for idx in 0..count {
            let inner = self.inner.borrow();
            if let Some(listener) = inner.listeners.get(idx) {
                listener();
            }
        }
    }
}

impl<T: Clone> Signal<T> {
    pub fn get(&self) -> T {
        self.inner.borrow().value.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn signal_notifies_subscribers() {
        let count = Signal::new(0_i32);
        let calls = Rc::new(Cell::new(0_u32));
        let calls_clone = Rc::clone(&calls);

        count.subscribe(move || {
            calls_clone.set(calls_clone.get() + 1);
        });

        count.set(1);
        count.update(|v| *v += 4);

        assert_eq!(count.get(), 5);
        assert_eq!(calls.get(), 2);
    }
}
