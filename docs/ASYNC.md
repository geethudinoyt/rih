# Async work and UI wakeups

`run_with_wake` adds a thread-safe `WakeHandle`, not an executor or thread-safe `UiApp`.
`on_start` and `on_wake` run on the event-loop/UI thread; workers send app-owned data via a `Send`
channel. Never pass `&mut UiApp` to workers; keep callbacks brief. Handle clones may cross threads.
**Drain rule:** publish messages before `wake()`. Wakes coalesce, so `on_wake` drains until empty.
Wakes during callbacks schedule another; shutdown returns `WakeError::EventLoopClosed`.

## Standard threads
```rust,ignore
let (tx, rx) = std::sync::mpsc::channel::<String>();
run_with_wake(app, DesktopOptions::default(), move |wake| {
    let tx = tx.clone();
    std::thread::spawn(move || {
        tx.send("ready".to_owned()).unwrap();
        let _ = wake.wake();
    });
}, move |app| {
    while let Ok(value) = rx.try_recv() { app.set_value("status", &value); }
})?;
```
## Tokio (application-owned; no RIH dependency)

Use a multi-thread runtime kept alive during the blocking window loop; a current-thread runtime
would be blocked by it.
```rust,ignore
let (tx, rx) = std::sync::mpsc::channel::<String>();
let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
let runtime_handle = runtime.handle().clone();
run_with_wake(app, DesktopOptions::default(), move |wake| {
    let tx = tx.clone();
    runtime_handle.spawn(async move {
        tx.send("ready".to_owned()).unwrap();
        let _ = wake.wake();
    });
}, move |app| {
    while let Ok(value) = rx.try_recv() { app.set_value("status", &value); }
})?;
drop(runtime);
```
