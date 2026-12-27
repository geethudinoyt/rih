//! Zero-dependency fine-grained reactive signals.

use std::cell::RefCell;
use std::rc::Rc;

type Listener = Rc<dyn Fn()>;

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
    /// Creates a new signal.
    ///
    /// ```
    /// use rih_core::Signal;
    ///
    /// let signal = Signal::new(42_i32);
    /// assert_eq!(signal.get(), 42);
    /// signal.set(7);
    /// assert_eq!(signal.get(), 7);
    /// ```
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
        self.inner.borrow_mut().listeners.push(Rc::new(callback));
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
        // Invoke a stable snapshot without holding the RefCell borrow. Listeners may subscribe or
        // update this signal while handling a notification; those updates start a nested notify.
        let listeners = self.inner.borrow().listeners.clone();
        for listener in listeners {
            listener();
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

    #[test]
    fn subscriber_can_subscribe_and_update_during_notification() {
        let signal = Signal::new(0_i32);
        let did_reenter = Rc::new(Cell::new(false));
        let calls = Rc::new(Cell::new(0_u32));
        let nested_signal = signal.clone();
        let did_reenter_in_listener = Rc::clone(&did_reenter);
        let calls_in_listener = Rc::clone(&calls);
        signal.subscribe(move || {
            calls_in_listener.set(calls_in_listener.get() + 1);
            if !did_reenter_in_listener.replace(true) {
                nested_signal.subscribe(|| {});
                nested_signal.set(2);
            }
        });

        signal.set(1);

        assert_eq!(signal.get(), 2);
        assert_eq!(calls.get(), 2);
    }
}
