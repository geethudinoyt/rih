//! Native desktop window, input translation, and software presentation for RIH.
//!
//! The desktop backend stays in its own crate so the default core/widget crates remain free of
//! window-system dependencies. It uses Winit for the event loop and Softbuffer to present the
//! existing deterministic software rasterizer output.

pub mod accessibility;

use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use accesskit::{Action, ActionData, ActionRequest, NodeId};
use rih_core::{
    Color, Event, KeyEvent, Modifiers, Point, PointerButton, PointerEvent, PointerKind, Size,
};
use rih_render::{DisplayList, DrawCommand, Framebuffer, Rasterizer, SemanticAction, Transform2D};
use rih_widgets::{Clipboard as ClipboardProvider, UiApp};
use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

/// Initial native window configuration. Dimensions are logical (DPI-independent) pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopOptions {
    pub title: String,
    pub width: u32,
    pub height: u32,
}

impl Default for DesktopOptions {
    fn default() -> Self {
        Self {
            title: "RIH Application".to_string(),
            width: 960,
            height: 640,
        }
    }
}

/// Errors returned while starting or running the native desktop event loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopError(String);

impl fmt::Display for DesktopError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl Error for DesktopError {}

/// Error returned when a wake is requested after the desktop event loop has closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeError {
    /// The event loop is no longer able to receive user events.
    EventLoopClosed,
}

impl fmt::Display for WakeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EventLoopClosed => formatter.write_str("desktop event loop is closed"),
        }
    }
}

impl Error for WakeError {}

/// A thread-safe handle for notifying the desktop event loop that app data is ready.
///
/// Clones share a pending-wake latch, so repeated notifications coalesce until the UI thread
/// begins handling the queued wake. Send app-owned data through a channel before calling `wake`.
#[derive(Clone)]
pub struct WakeHandle {
    state: Arc<WakeState>,
}

impl WakeHandle {
    fn from_proxy(proxy: EventLoopProxy<DesktopUserEvent>) -> Self {
        Self {
            state: Arc::new(WakeState {
                status: AtomicU8::new(WAKE_IDLE),
                notifier: Box::new(ProxyWakeNotifier(proxy)),
            }),
        }
    }

    /// Schedules one UI-thread wake, coalescing with any wake already pending.
    ///
    /// Returns [`WakeError::EventLoopClosed`] after the event loop has exited or when Winit
    /// rejects the notification. This method never panics for a closed loop.
    pub fn wake(&self) -> Result<(), WakeError> {
        self.state.request()
    }
}

/// Starts a native window and runs `app` until the user closes it.
///
/// UI coordinates and input positions are logical pixels. The display list is scaled by the
/// window's current DPI factor before the software framebuffer is presented.
pub fn run(app: UiApp, options: DesktopOptions) -> Result<(), DesktopError> {
    if options.width == 0 || options.height == 0 {
        return Err(DesktopError(
            "initial desktop window dimensions must be non-zero".to_string(),
        ));
    }

    let event_loop = EventLoop::<DesktopUserEvent>::with_user_event()
        .build()
        .map_err(|error| DesktopError(error.to_string()))?;
    let mut runner = DesktopRunner::new(app, options);
    runner.user_proxy = Some(event_loop.create_proxy());
    event_loop
        .run_app(&mut runner)
        .map_err(|error| DesktopError(error.to_string()))?;
    match runner.failure {
        Some(error) => Err(DesktopError(error)),
        None => Ok(()),
    }
}

/// Runs `app` presenting frames through wgpu (via [`rih_gpu`]) instead of the
/// software presenter. Returns an error when no adapter or RGBA8 surface format
/// is available.
pub fn run_gpu(app: UiApp, options: DesktopOptions) -> Result<(), DesktopError> {
    if options.width == 0 || options.height == 0 {
        return Err(DesktopError(
            "initial desktop window dimensions must be non-zero".to_string(),
        ));
    }
    let event_loop = EventLoop::<DesktopUserEvent>::with_user_event()
        .build()
        .map_err(|error| DesktopError(error.to_string()))?;
    let mut runner = DesktopRunner::new(app, options);
    runner.user_proxy = Some(event_loop.create_proxy());
    runner.use_gpu = true;
    event_loop
        .run_app(&mut runner)
        .map_err(|error| DesktopError(error.to_string()))?;
    match runner.failure {
        Some(error) => Err(DesktopError(error)),
        None => Ok(()),
    }
}

/// Runs `app` with a thread-safe wake handle and UI-thread wake callback.
///
/// `on_start` runs once on the UI thread after window initialization. Workers may send app-owned
/// messages and call the supplied handle; `on_wake` runs on the UI thread and must drain them.
/// Multiple pending wake calls coalesce. No async runtime or cross-thread `UiApp` access is added.
pub fn run_with_wake(
    app: UiApp,
    options: DesktopOptions,
    on_start: impl FnOnce(WakeHandle) + 'static,
    on_wake: impl FnMut(&mut UiApp) + 'static,
) -> Result<(), DesktopError> {
    run_with_wake_mode(app, options, on_start, on_wake, false)
}

/// Like [`run_with_wake`], but presents through the wgpu presenter when the
/// platform provides an adapter and an RGBA8 surface format, falling back to the
/// software presenter otherwise.
pub fn run_with_wake_gpu(
    app: UiApp,
    options: DesktopOptions,
    on_start: impl FnOnce(WakeHandle) + 'static,
    on_wake: impl FnMut(&mut UiApp) + 'static,
) -> Result<(), DesktopError> {
    run_with_wake_mode(app, options, on_start, on_wake, true)
}

fn run_with_wake_mode(
    app: UiApp,
    options: DesktopOptions,
    on_start: impl FnOnce(WakeHandle) + 'static,
    on_wake: impl FnMut(&mut UiApp) + 'static,
    gpu: bool,
) -> Result<(), DesktopError> {
    if options.width == 0 || options.height == 0 {
        return Err(DesktopError(
            "initial desktop window dimensions must be non-zero".to_string(),
        ));
    }

    let event_loop = EventLoop::<DesktopUserEvent>::with_user_event()
        .build()
        .map_err(|error| DesktopError(error.to_string()))?;
    let wake_handle = WakeHandle::from_proxy(event_loop.create_proxy());
    let mut runner = DesktopRunner::new(app, options);
    runner.user_proxy = Some(event_loop.create_proxy());
    runner.wake_state = Some(Arc::clone(&wake_handle.state));
    runner.start_wake_handle = Some(wake_handle);
    runner.on_start = Some(Box::new(on_start));
    runner.on_wake = Some(Box::new(on_wake));
    runner.use_gpu = gpu;

    let run_result = event_loop.run_app(&mut runner);
    runner.close_wake_loop();
    run_result.map_err(|error| DesktopError(error.to_string()))?;
    match runner.failure {
        Some(error) => Err(DesktopError(error)),
        None => Ok(()),
    }
}

/// Runs `app` with a periodic UI-thread callback before every rendered frame.
///
/// The event loop sleeps with Winit's `ControlFlow::WaitUntil` between frame deadlines.
/// Input- or OS-requested redraws also call `on_tick` immediately before rendering.
/// `on_tick` returns whether anything is still animating: returning `false` stops the
/// periodic ticking until the next input or wake event, so an idle window costs nothing.
/// `period_ms` must be non-zero; the existing [`run`] and [`run_with_wake`] entry points
/// are unchanged.
pub fn run_with_tick(
    app: UiApp,
    options: DesktopOptions,
    period_ms: u64,
    on_tick: impl FnMut(&mut UiApp) -> bool + 'static,
) -> Result<(), DesktopError> {
    if options.width == 0 || options.height == 0 {
        return Err(DesktopError(
            "initial desktop window dimensions must be non-zero".to_string(),
        ));
    }
    if period_ms == 0 {
        return Err(DesktopError("tick period must be non-zero".to_string()));
    }
    let period = Duration::from_millis(period_ms);
    let next_tick = Instant::now()
        .checked_add(period)
        .ok_or_else(|| DesktopError("tick period is too large".to_string()))?;
    let event_loop = EventLoop::<DesktopUserEvent>::with_user_event()
        .build()
        .map_err(|error| DesktopError(error.to_string()))?;
    let mut runner = DesktopRunner::new(app, options);
    runner.user_proxy = Some(event_loop.create_proxy());
    runner.on_tick = Some(Box::new(on_tick));
    runner.tick_period = Some(period);
    runner.next_tick = Some(next_tick);
    event_loop
        .run_app(&mut runner)
        .map_err(|error| DesktopError(error.to_string()))?;
    match runner.failure {
        Some(error) => Err(DesktopError(error)),
        None => Ok(()),
    }
}

/// Creates, resizes, and presents a native window; enabled only for cross-platform CI smoke tests.
#[cfg(feature = "ci-smoke")]
#[doc(hidden)]
pub fn run_ci_smoke() -> Result<(), DesktopError> {
    run_smoke(false)
}

/// Same smoke test, presenting through the wgpu presenter.
#[cfg(feature = "ci-smoke")]
#[doc(hidden)]
pub fn run_gpu_ci_smoke() -> Result<(), DesktopError> {
    run_smoke(true)
}

#[cfg(feature = "ci-smoke")]
fn run_smoke(gpu: bool) -> Result<(), DesktopError> {
    let color = Color::from_hex(0x123456);
    let app =
        UiApp::new(rih_widgets::Container::new("native-runtime-smoke").with_background(color));
    let target_size = (640, 360);
    let event_loop = EventLoop::<DesktopUserEvent>::with_user_event()
        .build()
        .map_err(|error| DesktopError(error.to_string()))?;
    let mut runner = DesktopRunner::new(
        app,
        DesktopOptions {
            title: "RIH native runtime smoke".to_string(),
            width: 320,
            height: 200,
        },
    );
    runner.user_proxy = Some(event_loop.create_proxy());
    runner.ci_smoke_resize_proxy = Some(event_loop.create_proxy());
    runner.ci_smoke_resize_to = Some(target_size);
    runner.use_gpu = gpu;
    event_loop
        .run_app(&mut runner)
        .map_err(|error| DesktopError(error.to_string()))?;

    if let Some(error) = runner.failure {
        return Err(DesktopError(error));
    }
    runner
        .window
        .as_ref()
        .ok_or_else(|| DesktopError("native runtime smoke did not create a window".to_string()))?;
    let logical_size = physical_to_logical_size(target_size.0, target_size.1, runner.scale_factor)
        .ok_or_else(|| DesktopError("native runtime smoke got a zero-sized target".to_string()))?;
    if runner.surface_size != Some(target_size)
        || runner.exit_after_logical_size != Some(logical_size)
        || !runner.last_resize_event.is_some_and(|size| {
            (size.width - logical_size.width).abs() < 0.1
                && (size.height - logical_size.height).abs() < 0.1
        })
    {
        return Err(DesktopError(
            "native runtime smoke did not deliver and present the requested resize".to_string(),
        ));
    }
    if gpu {
        // The GPU presenter has no CPU framebuffer; a frame was presented.
        if runner.gpu.is_none() {
            return Err(DesktopError(
                "native runtime smoke did not create the GPU presenter".to_string(),
            ));
        }
        return Ok(());
    }
    let framebuffer = runner
        .framebuffer
        .as_ref()
        .ok_or_else(|| DesktopError("native runtime smoke did not present a frame".to_string()))?;
    if (framebuffer.width, framebuffer.height) != target_size
        || framebuffer.pixel(framebuffer.width / 2, framebuffer.height / 2) != color.to_rgba8()
    {
        return Err(DesktopError(
            "native runtime smoke presented unexpected framebuffer dimensions or pixels"
                .to_string(),
        ));
    }
    Ok(())
}

#[derive(Default)]
struct DesktopUserEvent {
    wake: bool,
    resize_to: Option<(u32, u32)>,
    exit_after_frame: bool,
    force_exit: bool,
    accesskit: Option<accesskit_winit::Event>,
}

impl From<accesskit_winit::Event> for DesktopUserEvent {
    fn from(event: accesskit_winit::Event) -> Self {
        Self {
            accesskit: Some(event),
            ..Self::default()
        }
    }
}

const WAKE_IDLE: u8 = 0;
const WAKE_PENDING: u8 = 1;
const WAKE_CLOSED: u8 = 2;

trait WakeNotifier: Send + Sync {
    fn notify(&self) -> Result<(), WakeError>;
}

struct ProxyWakeNotifier(EventLoopProxy<DesktopUserEvent>);

impl WakeNotifier for ProxyWakeNotifier {
    fn notify(&self) -> Result<(), WakeError> {
        self.0
            .send_event(DesktopUserEvent {
                wake: true,
                ..DesktopUserEvent::default()
            })
            .map_err(|_| WakeError::EventLoopClosed)
    }
}

struct WakeState {
    status: AtomicU8,
    notifier: Box<dyn WakeNotifier>,
}

impl WakeState {
    fn request(&self) -> Result<(), WakeError> {
        loop {
            match self.status.load(Ordering::Acquire) {
                WAKE_CLOSED => return Err(WakeError::EventLoopClosed),
                WAKE_PENDING => return Ok(()),
                WAKE_IDLE => {
                    if self
                        .status
                        .compare_exchange(
                            WAKE_IDLE,
                            WAKE_PENDING,
                            Ordering::AcqRel,
                            Ordering::Acquire,
                        )
                        .is_err()
                    {
                        continue;
                    }
                    if let Err(error) = self.notifier.notify() {
                        self.status.store(WAKE_CLOSED, Ordering::Release);
                        return Err(error);
                    }
                    return Ok(());
                }
                _ => unreachable!("invalid wake state"),
            }
        }
    }

    fn mark_handled(&self) {
        let _ = self.status.compare_exchange(
            WAKE_PENDING,
            WAKE_IDLE,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    fn close(&self) {
        self.status.store(WAKE_CLOSED, Ordering::Release);
    }
}

struct SystemClipboard(arboard::Clipboard);

impl ClipboardProvider for SystemClipboard {
    fn read_text(&mut self) -> Option<String> {
        self.0.get_text().ok()
    }

    fn write_text(&mut self, text: &str) -> bool {
        self.0.set_text(text.to_owned()).is_ok()
    }
}

/// Called once on the UI thread after the window exists, with a handle workers can
/// use to wake the loop.
type StartCallback = Box<dyn FnOnce(WakeHandle)>;

/// Called on the UI thread for each wake; expected to drain app-owned messages.
type WakeCallback = Box<dyn FnMut(&mut UiApp)>;

/// Called on the UI thread immediately before a requested frame is rendered.
/// Returning `false` stops periodic ticking until the next input or wake event.
type TickCallback = Box<dyn FnMut(&mut UiApp) -> bool>;

/// wgpu swapchain presentation for the desktop window.
struct GpuPresenter {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    renderer: rih_gpu::GpuContext,
}

/// Creates the wgpu surface/device pair for `window`, preferring an RGBA8
/// swapchain because the GPU render pipelines target that format.
fn create_gpu_presenter(window: Arc<Window>) -> Result<GpuPresenter, String> {
    let instance = wgpu::Instance::default();
    let surface = instance
        .create_surface(Arc::clone(&window))
        .map_err(|error| error.to_string())?;
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::default(),
        compatible_surface: Some(&surface),
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .map_err(|error| error.to_string())?;
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .map_err(|error| error.to_string())?;
    let size = window.inner_size();
    let capabilities = surface.get_capabilities(&adapter);
    let format = capabilities
        .formats
        .iter()
        .copied()
        .find(|format| *format == wgpu::TextureFormat::Rgba8Unorm)
        .ok_or_else(|| "surface does not support Rgba8Unorm".to_string())?;
    let config = wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format,
        color_space: wgpu::SurfaceColorSpace::Auto,
        width: size.width.max(1),
        height: size.height.max(1),
        present_mode: wgpu::PresentMode::Fifo,
        alpha_mode: capabilities.alpha_modes[0],
        view_formats: vec![],
        desired_maximum_frame_latency: 2,
    };
    surface.configure(&device, &config);
    let renderer = rih_gpu::GpuContext::from_parts(device.clone(), queue.clone());
    Ok(GpuPresenter {
        surface,
        device,
        queue,
        config,
        renderer,
    })
}

/// Draws one frame through the GPU and presents it.
fn present_gpu(gpu: &mut GpuPresenter, list: &DisplayList, size: (u32, u32)) -> Result<(), String> {
    if size.0 == 0 || size.1 == 0 {
        return Ok(());
    }
    if gpu.config.width != size.0 || gpu.config.height != size.1 {
        gpu.config.width = size.0;
        gpu.config.height = size.1;
        gpu.surface.configure(&gpu.device, &gpu.config);
    }
    let frame = match gpu.surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(frame)
        | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
        wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
            gpu.surface.configure(&gpu.device, &gpu.config);
            return Ok(());
        }
        // Timeout, occluded or out of memory: skip this frame.
        _ => return Ok(()),
    };
    let view = frame
        .texture
        .create_view(&wgpu::TextureViewDescriptor::default());
    gpu.renderer
        .render_to_view(
            list,
            &view,
            gpu.config.width,
            gpu.config.height,
            Color::BLACK,
        )
        .ok_or_else(|| "gpu renderer produced no frame".to_string())?;
    gpu.queue.present(frame);
    Ok(())
}

struct DesktopRunner {
    app: UiApp,
    options: DesktopOptions,
    window: Option<Arc<Window>>,
    context: Option<Context<Arc<Window>>>,
    surface: Option<Surface<Arc<Window>, Arc<Window>>>,
    rasterizer: Rasterizer,
    framebuffer: Option<Framebuffer>,
    surface_size: Option<(u32, u32)>,
    scale_factor: f64,
    last_resize_event: Option<Size>,
    pending_resize: Option<(u32, u32)>,
    exit_after_size: Option<(u32, u32)>,
    exit_after_logical_size: Option<Size>,
    exit_after_frame: bool,
    modifiers: ModifiersState,
    ime_composing: bool,
    ime_allowed: bool,
    window_focused: bool,
    cursor_position: Option<PhysicalPosition<f64>>,
    cursor: rih_core::Cursor,
    wake_state: Option<Arc<WakeState>>,
    start_wake_handle: Option<WakeHandle>,
    on_start: Option<StartCallback>,
    on_wake: Option<WakeCallback>,
    on_tick: Option<TickCallback>,
    tick_period: Option<Duration>,
    next_tick: Option<Instant>,
    accesskit_adapter: Option<accesskit_winit::Adapter>,
    accesskit_ids: HashMap<NodeId, String>,
    last_semantic: Option<rih_render::SemanticNode>,
    user_proxy: Option<EventLoopProxy<DesktopUserEvent>>,
    gpu: Option<GpuPresenter>,
    use_gpu: bool,
    #[cfg(feature = "ci-smoke")]
    ci_smoke_resize_proxy: Option<EventLoopProxy<DesktopUserEvent>>,
    #[cfg(feature = "ci-smoke")]
    ci_smoke_resize_to: Option<(u32, u32)>,
    failure: Option<String>,
}

impl DesktopRunner {
    fn new(app: UiApp, options: DesktopOptions) -> Self {
        Self {
            app,
            options,
            window: None,
            context: None,
            surface: None,
            rasterizer: Rasterizer::new(),
            framebuffer: None,
            surface_size: None,
            scale_factor: 1.0,
            last_resize_event: None,
            pending_resize: None,
            exit_after_size: None,
            exit_after_logical_size: None,
            exit_after_frame: false,
            modifiers: ModifiersState::empty(),
            ime_composing: false,
            ime_allowed: false,
            window_focused: false,
            cursor_position: None,
            cursor: rih_core::Cursor::Default,
            wake_state: None,
            start_wake_handle: None,
            on_start: None,
            on_wake: None,
            on_tick: None,
            tick_period: None,
            next_tick: None,
            accesskit_adapter: None,
            accesskit_ids: HashMap::new(),
            last_semantic: None,
            user_proxy: None,
            gpu: None,
            use_gpu: false,
            #[cfg(feature = "ci-smoke")]
            ci_smoke_resize_proxy: None,
            #[cfg(feature = "ci-smoke")]
            ci_smoke_resize_to: None,
            failure: None,
        }
    }

    fn initialize(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let attributes = Window::default_attributes()
            .with_title(self.options.title.clone())
            .with_inner_size(LogicalSize::new(self.options.width, self.options.height))
            // AccessKit must attach before the window is shown.
            .with_visible(false);
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .map_err(|error| error.to_string())?,
        );
        let context = Context::new(Arc::clone(&window)).map_err(|error| error.to_string())?;
        let surface =
            Surface::new(&context, Arc::clone(&window)).map_err(|error| error.to_string())?;

        if let Some(proxy) = self.user_proxy.clone() {
            self.accesskit_adapter = Some(accesskit_winit::Adapter::with_event_loop_proxy(
                event_loop, &window, proxy,
            ));
        }
        window.set_visible(true);
        if self.use_gpu {
            match create_gpu_presenter(Arc::clone(&window)) {
                Ok(presenter) => self.gpu = Some(presenter),
                Err(error) => {
                    // An app should still open when the platform cannot do wgpu.
                    eprintln!("wgpu presenter unavailable, using software presentation: {error}");
                    self.use_gpu = false;
                }
            }
        }

        self.scale_factor = finite_scale(window.scale_factor());
        self.window = Some(Arc::clone(&window));
        self.context = Some(context);
        self.surface = Some(surface);
        if let Ok(clipboard) = arboard::Clipboard::new() {
            self.app.set_clipboard_if_absent(SystemClipboard(clipboard));
        }
        if let Some((width, height)) = self.pending_resize.take() {
            self.exit_after_logical_size =
                physical_to_logical_size(width, height, self.scale_factor);
            let _ = window.request_inner_size(PhysicalSize::new(width, height));
        }
        window.request_redraw();
        Ok(())
    }

    fn handle_input(&mut self, event: Event) {
        self.rearm_tick();
        self.app.dispatch_event(&event);
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// Restarts periodic ticking after it stopped, so input can begin a new animation.
    fn rearm_tick(&mut self) {
        if self.next_tick.is_none() {
            if let Some(period) = self.tick_period {
                self.next_tick = Instant::now().checked_add(period);
            }
        }
    }

    /// Applies the hovered widget's cursor intent to the window when it changes.
    fn apply_cursor(&mut self, window: &Window) {
        let Some(position) = self.cursor_logical_position() else {
            return;
        };
        let wanted = self.app.cursor_at(position);
        if wanted != self.cursor {
            self.cursor = wanted;
            window.set_cursor(cursor_icon(wanted));
        }
    }

    fn present_frame(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = self.window.as_ref().cloned() else {
            return;
        };
        if self.surface.is_none() {
            return;
        }

        let physical_size = window.inner_size();
        if physical_size.width == 0 || physical_size.height == 0 {
            return;
        }
        let Some(width) = NonZeroU32::new(physical_size.width) else {
            return;
        };
        let Some(height) = NonZeroU32::new(physical_size.height) else {
            return;
        };
        let dimensions = (physical_size.width, physical_size.height);
        if self.surface_size != Some(dimensions) {
            let resize_result = self
                .surface
                .as_mut()
                .expect("surface was checked above")
                .resize(width, height);
            if let Err(error) = resize_result {
                self.fail(
                    event_loop,
                    format!("failed to resize desktop surface: {error}"),
                );
                return;
            }
            self.surface_size = Some(dimensions);
        }

        let Some(logical_size) =
            physical_to_logical_size(physical_size.width, physical_size.height, self.scale_factor)
        else {
            return;
        };
        let scale = finite_scale(self.scale_factor);
        let frame = self.app.render_frame(logical_size);
        let ime_area = self.app.ime_cursor_area();
        let ime_allowed = self.window_focused && ime_area.is_some();
        if self.ime_allowed != ime_allowed {
            window.set_ime_allowed(ime_allowed);
            self.ime_allowed = ime_allowed;
        }
        if ime_allowed {
            if let Some(area) = ime_area {
                window.set_ime_cursor_area(
                    LogicalPosition::new(f64::from(area.origin.x), f64::from(area.origin.y)),
                    LogicalSize::new(f64::from(area.size.width), f64::from(area.size.height)),
                );
            }
        }
        let mut scaled_list = DisplayList::new();
        scaled_list.push(DrawCommand::PushLayer {
            opacity: 1.0,
            transform: Transform2D::scale(scale as f32, scale as f32),
        });
        for command in frame.display_list.commands() {
            scaled_list.push(command.clone());
        }
        scaled_list.push(DrawCommand::PopLayer);

        let present_result = if let Some(gpu) = &mut self.gpu {
            present_gpu(
                gpu,
                &scaled_list,
                (physical_size.width, physical_size.height),
            )
        } else {
            let resize_framebuffer = self.framebuffer.as_ref().is_none_or(|framebuffer| {
                framebuffer.width != physical_size.width
                    || framebuffer.height != physical_size.height
            });
            if resize_framebuffer {
                match Framebuffer::try_new(physical_size.width, physical_size.height) {
                    Ok(framebuffer) => self.framebuffer = Some(framebuffer),
                    Err(error) => {
                        self.fail(
                            event_loop,
                            format!("failed to allocate desktop framebuffer: {error}"),
                        );
                        return;
                    }
                }
            }
            let framebuffer = self
                .framebuffer
                .as_mut()
                .expect("framebuffer was allocated above");
            framebuffer.clear(Color::BLACK);
            self.rasterizer.rasterize(&scaled_list, framebuffer);

            match self
                .surface
                .as_mut()
                .expect("surface was checked above")
                .buffer_mut()
            {
                Ok(mut buffer) => {
                    if buffer.len() != framebuffer.pixels.len() / 4 {
                        Err("desktop surface and framebuffer pixel counts do not match".to_string())
                    } else {
                        for (destination, rgba) in
                            buffer.iter_mut().zip(framebuffer.pixels.as_chunks::<4>().0)
                        {
                            let [red, green, blue, _alpha] = [rgba[0], rgba[1], rgba[2], rgba[3]];
                            *destination =
                                (u32::from(red) << 16) | (u32::from(green) << 8) | u32::from(blue);
                        }
                        window.pre_present_notify();
                        buffer.present().map_err(|error| error.to_string())
                    }
                }
                Err(error) => Err(format!("failed to acquire desktop buffer: {error}")),
            }
        };
        if let Err(error) = present_result {
            self.fail(
                event_loop,
                format!("failed to present desktop frame: {error}"),
            );
        } else {
            #[cfg(feature = "ci-smoke")]
            if let Some(target_size) = self.ci_smoke_resize_to.take() {
                let event = DesktopUserEvent {
                    resize_to: Some(target_size),
                    exit_after_frame: true,
                    ..DesktopUserEvent::default()
                };
                let sent = self
                    .ci_smoke_resize_proxy
                    .as_ref()
                    .is_some_and(|proxy| proxy.send_event(event).is_ok());
                if !sent {
                    self.fail(
                        event_loop,
                        "native runtime smoke could not request the test resize".to_string(),
                    );
                    return;
                }
            }
            if self.exit_after_frame && self.resize_ready() {
                event_loop.exit();
            }
            self.last_semantic = Some(frame.semantic_root);
            self.publish_accessibility();
        }
    }

    /// Sends the current semantic tree to assistive technology, but only when one is
    /// active: AccessKit calls the updater closure on demand.
    fn publish_accessibility(&mut self) {
        let Some(adapter) = &mut self.accesskit_adapter else {
            return;
        };
        let Some(root) = &self.last_semantic else {
            return;
        };
        let title = &self.options.title;
        let mut widget_ids = None;
        adapter.update_if_active(|| {
            let mapped = accessibility::map_tree(root, title);
            widget_ids = Some(mapped.widget_ids);
            mapped.update
        });
        if let Some(ids) = widget_ids {
            self.accesskit_ids = ids;
        }
    }

    fn handle_accesskit_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        event: accesskit_winit::Event,
    ) {
        match event.window_event {
            accesskit_winit::WindowEvent::InitialTreeRequested => {
                if self.last_semantic.is_none() {
                    // Render once so there is a tree to hand over.
                    self.present_frame(event_loop);
                } else {
                    self.publish_accessibility();
                }
            }
            accesskit_winit::WindowEvent::ActionRequested(request) => {
                self.handle_accesskit_action(request);
            }
            accesskit_winit::WindowEvent::AccessibilityDeactivated => {}
        }
    }

    /// Routes a screen-reader action back into the widget tree.
    fn handle_accesskit_action(&mut self, request: ActionRequest) {
        let Some(widget_id) = self.accesskit_ids.get(&request.target_node).cloned() else {
            return;
        };
        let handled = match request.action {
            Action::Click => self.app.perform_action(&widget_id, SemanticAction::Click),
            Action::Focus => self.app.perform_action(&widget_id, SemanticAction::Focus),
            Action::ScrollDown => self.app.perform_action(&widget_id, SemanticAction::Scroll),
            Action::SetValue => match request.data {
                Some(ActionData::Value(value)) => self.app.set_value(&widget_id, &value),
                _ => false,
            },
            _ => false,
        };
        if handled {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, message: String) {
        self.failure = Some(message);
        event_loop.exit();
    }

    fn close_wake_loop(&self) {
        if let Some(state) = &self.wake_state {
            state.close();
        }
    }

    fn resize_ready(&self) -> bool {
        let Some(physical) = self.exit_after_size else {
            return true;
        };
        let Some(logical) = self.exit_after_logical_size else {
            return false;
        };
        self.surface_size == Some(physical)
            && self.last_resize_event.is_some_and(|size| {
                (size.width - logical.width).abs() < 0.1
                    && (size.height - logical.height).abs() < 0.1
            })
    }

    fn update_scale_factor(&mut self, scale_factor: f64) {
        self.scale_factor = finite_scale(scale_factor);
    }

    fn handle_physical_resize(&mut self, physical_size: PhysicalSize<u32>) {
        if let Some(size) =
            physical_to_logical_size(physical_size.width, physical_size.height, self.scale_factor)
        {
            self.handle_input(Event::Resized(size));
            self.last_resize_event = Some(size);
        }
    }

    fn logical_position(&self, position: PhysicalPosition<f64>) -> Point {
        physical_to_logical_position(position, self.scale_factor)
    }

    fn cursor_logical_position(&self) -> Option<Point> {
        self.cursor_position
            .map(|position| self.logical_position(position))
    }

    fn modifiers(&self) -> Modifiers {
        Modifiers {
            shift: self.modifiers.shift_key(),
            ctrl: self.modifiers.control_key(),
            alt: self.modifiers.alt_key(),
            meta: self.modifiers.super_key(),
        }
    }
}

impl ApplicationHandler<DesktopUserEvent> for DesktopRunner {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            if let Err(error) = self.initialize(event_loop) {
                self.fail(
                    event_loop,
                    format!("failed to initialize desktop window: {error}"),
                );
                return;
            }
        }
        if let Some(on_start) = self.on_start.take() {
            if let Some(wake_handle) = self.start_wake_handle.take() {
                on_start(wake_handle);
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: DesktopUserEvent) {
        if event.wake {
            if let Some(state) = &self.wake_state {
                state.mark_handled();
            }
            self.rearm_tick();
            if let Some(on_wake) = &mut self.on_wake {
                on_wake(&mut self.app);
            }
        }
        if event.force_exit {
            event_loop.exit();
            return;
        }
        if let Some(accesskit_event) = event.accesskit {
            self.handle_accesskit_event(event_loop, accesskit_event);
        }
        if let Some((width, height)) = event.resize_to {
            self.exit_after_size = Some((width, height));
            if let Some(window) = &self.window {
                self.exit_after_logical_size =
                    physical_to_logical_size(width, height, self.scale_factor);
                let _ = window.request_inner_size(PhysicalSize::new(width, height));
            } else {
                self.pending_resize = Some((width, height));
            }
        }
        self.exit_after_frame |= event.exit_after_frame;
        if self.exit_after_frame && self.resize_ready() {
            event_loop.exit();
        } else if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(period), Some(deadline)) = (self.tick_period, self.next_tick) else {
            return;
        };
        let now = Instant::now();
        let next = if now >= deadline {
            let next = next_tick_deadline(now, deadline, period);
            self.next_tick = Some(next);
            if let Some(window) = &self.window {
                window.request_redraw();
            }
            next
        } else {
            deadline
        };
        event_loop.set_control_flow(ControlFlow::WaitUntil(next));
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.close_wake_loop();
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(window) = self.window.as_ref().cloned() else {
            return;
        };
        if window.id() != window_id {
            return;
        }
        if let Some(adapter) = &mut self.accesskit_adapter {
            adapter.process_event(&window, &event);
        }

        match event {
            WindowEvent::CloseRequested => {
                self.handle_input(Event::CloseRequested);
                event_loop.exit();
            }
            WindowEvent::Resized(physical_size) => {
                self.handle_physical_resize(physical_size);
                window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                // Winit may still expose the old physical size while delivering this event.
                // Use the new factor now and let its subsequent Resized event publish the viewport.
                self.update_scale_factor(scale_factor);
                window.request_redraw();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_position = Some(position);
                self.handle_input(Event::PointerMove(PointerEvent {
                    id: 0,
                    kind: PointerKind::Mouse,
                    position: self.logical_position(position),
                    button: None,
                    modifiers: self.modifiers(),
                }));
                self.apply_cursor(&window);
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor_position = None;
                self.cursor = rih_core::Cursor::Default;
                self.handle_input(Event::PointerLeave {
                    id: 0,
                    kind: PointerKind::Mouse,
                });
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if let (Some(button), Some(position)) =
                    (map_mouse_button(button), self.cursor_logical_position())
                {
                    let event = PointerEvent {
                        id: 0,
                        kind: PointerKind::Mouse,
                        position,
                        button: Some(button),
                        modifiers: self.modifiers(),
                    };
                    self.handle_input(match state {
                        ElementState::Pressed => Event::PointerDown(event),
                        ElementState::Released => Event::PointerUp(event),
                    });
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (delta_x, delta_y) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x, y),
                    MouseScrollDelta::PixelDelta(position) => {
                        physical_to_logical_scroll_delta(position, self.scale_factor)
                    }
                };
                // winit reports positive deltas when the content should move down/right;
                // `Event::Scroll` uses the browser convention where positive deltas move
                // toward the end of the content, so flip the sign at this boundary.
                self.handle_input(Event::Scroll {
                    delta_x: -delta_x,
                    delta_y: -delta_y,
                });
            }
            WindowEvent::Touch(touch) => {
                let pointer = PointerEvent {
                    id: touch.id,
                    kind: PointerKind::Touch,
                    position: self.logical_position(touch.location),
                    button: Some(PointerButton::Primary),
                    modifiers: self.modifiers(),
                };
                self.handle_input(match touch.phase {
                    TouchPhase::Started => Event::PointerDown(pointer),
                    TouchPhase::Moved => Event::PointerMove(pointer),
                    TouchPhase::Ended => Event::PointerUp(pointer),
                    TouchPhase::Cancelled => Event::PointerCancel(pointer),
                });
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let key = logical_key_name(&event.logical_key);
                let pressed = event.state == ElementState::Pressed;
                let modifiers = self.modifiers();
                let text = event.text.as_deref().map(str::to_owned);
                self.handle_input(Event::Key(KeyEvent {
                    key,
                    pressed,
                    repeat: event.repeat,
                    modifiers,
                }));
                if should_forward_key_text(
                    pressed,
                    modifiers,
                    self.ime_composing,
                    text.as_deref().is_some_and(|text| !text.is_empty()),
                ) {
                    if let Some(text) = text {
                        self.handle_input(Event::TextInput(text));
                    }
                }
            }
            WindowEvent::Ime(Ime::Enabled) => {
                self.ime_composing = false;
                self.handle_input(Event::ImePreedit(String::new()));
            }
            WindowEvent::Ime(Ime::Preedit(text, _)) => {
                self.ime_composing = ime_preedit_is_active(&text);
                self.handle_input(Event::ImePreedit(text));
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                self.ime_composing = false;
                self.handle_input(Event::TextInput(text));
            }
            WindowEvent::Ime(Ime::Disabled) => {
                self.ime_composing = false;
                self.handle_input(Event::ImePreedit(String::new()));
            }
            WindowEvent::Focused(focused) => {
                self.window_focused = focused;
                if !focused {
                    self.ime_composing = false;
                }
                self.handle_input(Event::FocusChanged(focused));
            }
            WindowEvent::RedrawRequested => {
                let mut keep_ticking = true;
                if let Some(on_tick) = &mut self.on_tick {
                    keep_ticking = on_tick(&mut self.app);
                }
                if !keep_ticking {
                    self.next_tick = None;
                }
                self.present_frame(event_loop);
            }
            _ => {}
        }
    }
}

fn map_mouse_button(button: MouseButton) -> Option<PointerButton> {
    match button {
        MouseButton::Left => Some(PointerButton::Primary),
        MouseButton::Right => Some(PointerButton::Secondary),
        MouseButton::Middle => Some(PointerButton::Middle),
        MouseButton::Back | MouseButton::Forward | MouseButton::Other(_) => None,
    }
}

fn cursor_icon(cursor: rih_core::Cursor) -> winit::window::CursorIcon {
    match cursor {
        rih_core::Cursor::Default => winit::window::CursorIcon::Default,
        rih_core::Cursor::Pointer => winit::window::CursorIcon::Pointer,
        rih_core::Cursor::Text => winit::window::CursorIcon::Text,
        rih_core::Cursor::ResizeHorizontal => winit::window::CursorIcon::EwResize,
        rih_core::Cursor::Grab => winit::window::CursorIcon::Grab,
    }
}

fn ime_preedit_is_active(text: &str) -> bool {
    !text.is_empty()
}

fn should_forward_key_text(
    pressed: bool,
    modifiers: Modifiers,
    ime_composing: bool,
    has_text: bool,
) -> bool {
    pressed && has_text && !ime_composing && !modifiers.ctrl && !modifiers.alt && !modifiers.meta
}

fn logical_key_name(key: &Key) -> String {
    match key {
        Key::Character(character) => character.to_string(),
        Key::Named(NamedKey::Enter) => "Enter".to_string(),
        Key::Named(NamedKey::Space) => "Space".to_string(),
        Key::Named(NamedKey::Tab) => "Tab".to_string(),
        Key::Named(NamedKey::Escape) => "Escape".to_string(),
        Key::Named(NamedKey::Backspace) => "Backspace".to_string(),
        Key::Named(NamedKey::Delete) => "Delete".to_string(),
        Key::Named(NamedKey::ArrowLeft) => "ArrowLeft".to_string(),
        Key::Named(NamedKey::ArrowRight) => "ArrowRight".to_string(),
        Key::Named(NamedKey::ArrowUp) => "ArrowUp".to_string(),
        Key::Named(NamedKey::ArrowDown) => "ArrowDown".to_string(),
        Key::Named(NamedKey::PageUp) => "PageUp".to_string(),
        Key::Named(NamedKey::PageDown) => "PageDown".to_string(),
        Key::Named(NamedKey::Home) => "Home".to_string(),
        Key::Named(NamedKey::End) => "End".to_string(),
        _ => format!("{key:?}"),
    }
}

fn physical_to_logical_position(position: PhysicalPosition<f64>, scale: f64) -> Point {
    let scale = finite_scale(scale);
    Point::new((position.x / scale) as f32, (position.y / scale) as f32)
}

fn physical_to_logical_scroll_delta(delta: PhysicalPosition<f64>, scale: f64) -> (f32, f32) {
    let scale = finite_scale(scale);
    ((delta.x / scale) as f32, (delta.y / scale) as f32)
}

fn physical_to_logical_size(width: u32, height: u32, scale: f64) -> Option<Size> {
    if width == 0 || height == 0 {
        return None;
    }
    let scale = finite_scale(scale);
    Some(Size::new(
        (f64::from(width) / scale) as f32,
        (f64::from(height) / scale) as f32,
    ))
}

fn finite_scale(scale: f64) -> f64 {
    let smallest_useful_scale = f64::from(u32::MAX) / f64::from(f32::MAX);
    if scale.is_finite() && scale >= smallest_useful_scale && scale <= f32::MAX as f64 {
        scale
    } else {
        1.0
    }
}

fn next_tick_deadline(now: Instant, previous: Instant, period: Duration) -> Instant {
    if period.is_zero() {
        return now;
    }
    let overdue = now.saturating_duration_since(previous);
    let intervals = overdue.as_nanos() / period.as_nanos() + 1;
    let advance_nanos = period.as_nanos().saturating_mul(intervals);
    let seconds = advance_nanos / 1_000_000_000;
    let nanos = (advance_nanos % 1_000_000_000) as u32;
    let advance = u64::try_from(seconds)
        .ok()
        .map(|seconds| Duration::new(seconds, nanos));
    advance
        .and_then(|duration| previous.checked_add(duration))
        .or_else(|| now.checked_add(period))
        .unwrap_or(now)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::sync::{Arc, Mutex};

    use super::*;
    use rih_core::{Rect, Size};
    use rih_layout::LayoutStyle;
    use rih_render::{DisplayList, SemanticNode, SemanticRole};
    use rih_widgets::{Container, Widget};

    #[cfg(target_os = "linux")]
    use rih_widgets::TextField;

    #[test]
    fn tick_deadline_advances_from_the_scheduled_time_without_catch_up_bursts() {
        let start = Instant::now();
        let period = Duration::from_millis(10);

        assert_eq!(next_tick_deadline(start, start, period), start + period);
        assert_eq!(
            next_tick_deadline(start + Duration::from_millis(35), start, period),
            start + Duration::from_millis(40)
        );
        assert_eq!(
            next_tick_deadline(start + Duration::from_millis(20), start, period),
            start + Duration::from_millis(30)
        );
    }

    struct TestWakeNotifier {
        attempts: Arc<AtomicUsize>,
        closed: Arc<AtomicBool>,
    }

    impl WakeNotifier for TestWakeNotifier {
        fn notify(&self) -> Result<(), WakeError> {
            self.attempts.fetch_add(1, Ordering::SeqCst);
            if self.closed.load(Ordering::SeqCst) {
                Err(WakeError::EventLoopClosed)
            } else {
                Ok(())
            }
        }
    }

    fn test_wake_handle() -> (WakeHandle, Arc<AtomicUsize>, Arc<AtomicBool>) {
        let attempts = Arc::new(AtomicUsize::new(0));
        let closed = Arc::new(AtomicBool::new(false));
        let state = WakeState {
            status: AtomicU8::new(WAKE_IDLE),
            notifier: Box::new(TestWakeNotifier {
                attempts: Arc::clone(&attempts),
                closed: Arc::clone(&closed),
            }),
        };
        (
            WakeHandle {
                state: Arc::new(state),
            },
            attempts,
            closed,
        )
    }

    struct ResizeProbe {
        observed_sizes: Arc<Mutex<Vec<Size>>>,
        observed_focus_loss: Arc<Mutex<bool>>,
        observed_focus_gain: Arc<Mutex<bool>>,
    }

    #[test]
    fn wake_handle_clones_share_one_pending_notification() {
        let (wake, attempts, _) = test_wake_handle();
        let clone = wake.clone();
        let worker_clone = clone.clone();

        std::thread::spawn(move || worker_clone.wake())
            .join()
            .unwrap()
            .unwrap();
        wake.wake().unwrap();

        assert!(Arc::ptr_eq(&wake.state, &clone.state));
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn wake_after_event_loop_close_returns_error_without_panicking() {
        let (wake, attempts, _) = test_wake_handle();
        wake.state.close();

        assert_eq!(wake.wake(), Err(WakeError::EventLoopClosed));
        assert_eq!(attempts.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn rejected_proxy_notification_returns_closed_error() {
        let (wake, attempts, closed) = test_wake_handle();
        closed.store(true, Ordering::SeqCst);

        assert_eq!(wake.wake(), Err(WakeError::EventLoopClosed));
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
        assert_eq!(wake.wake(), Err(WakeError::EventLoopClosed));
    }

    #[test]
    fn multiple_pending_wakes_coalesce_until_the_ui_handles_one() {
        let (wake, attempts, _) = test_wake_handle();

        for _ in 0..20 {
            wake.wake().unwrap();
        }
        assert_eq!(attempts.load(Ordering::SeqCst), 1);

        wake.state.mark_handled();
        wake.wake().unwrap();
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
    }

    #[cfg(target_os = "linux")]
    fn smoke_scale_factor() -> f64 {
        std::env::var("WINIT_X11_SCALE_FACTOR")
            .ok()
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|scale| scale.is_finite() && *scale > 0.0)
            .unwrap_or(1.0)
    }

    #[cfg(target_os = "linux")]
    fn drive_native_input(window_title: &str, text: &str) -> Result<(), String> {
        use std::process::Command;
        use std::time::Duration;

        let mut window_id = None;
        for _ in 0..30 {
            let result = Command::new("xdotool")
                .args(["search", "--name", window_title])
                .output()
                .map_err(|error| format!("could not run xdotool search: {error}"))?;
            if result.status.success() {
                window_id = String::from_utf8_lossy(&result.stdout)
                    .lines()
                    .next()
                    .map(str::to_owned);
                if window_id.is_some() {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let window_id =
            window_id.ok_or_else(|| "xdotool could not find the RIH window".to_string())?;
        let focus = Command::new("xdotool")
            .args(["windowfocus", "--sync", &window_id])
            .status()
            .map_err(|error| format!("could not run xdotool windowfocus: {error}"))?;
        if !focus.success() {
            return Err("xdotool could not focus the RIH window".to_string());
        }

        // Allow the first redraw to complete before sending Tab and a printable key.
        std::thread::sleep(Duration::from_millis(200));
        for args in [
            vec!["key", "--clearmodifiers", "Tab"],
            vec!["type", "--clearmodifiers", text],
            vec!["key", "--clearmodifiers", "ctrl+a"],
            vec!["key", "--clearmodifiers", "ctrl+c"],
            vec!["key", "--clearmodifiers", "ctrl+x"],
            vec!["key", "--clearmodifiers", "ctrl+v"],
        ] {
            let status = Command::new("xdotool")
                .args(args)
                .status()
                .map_err(|error| format!("could not run xdotool input: {error}"))?;
            if !status.success() {
                return Err("xdotool failed to send keyboard or clipboard input".to_string());
            }
        }
        let scale = smoke_scale_factor();
        let pointer_x = (260.0 * scale).round().to_string();
        let pointer_y = (20.0 * scale).round().to_string();
        let move_pointer = Command::new("xdotool")
            .args([
                "mousemove",
                "--sync",
                "--window",
                &window_id,
                &pointer_x,
                &pointer_y,
            ])
            .status()
            .map_err(|error| format!("could not move the native pointer: {error}"))?;
        if !move_pointer.success() {
            return Err("xdotool failed to move the native pointer".to_string());
        }
        let click = Command::new("xdotool")
            .args(["click", "1"])
            .status()
            .map_err(|error| format!("could not click the native window: {error}"))?;
        if !click.success() {
            return Err("xdotool failed to click the native window".to_string());
        }
        let root_window = Command::new("xwininfo")
            .args(["-root", "-int"])
            .output()
            .map_err(|error| format!("could not inspect the X11 root window: {error}"))?;
        if !root_window.status.success() {
            return Err("xwininfo failed to inspect the X11 root window".to_string());
        }
        let root_id = String::from_utf8_lossy(&root_window.stdout)
            .lines()
            .find_map(|line| line.strip_prefix("xwininfo: Window id:"))
            .and_then(|line| line.split_whitespace().next())
            .map(str::to_owned)
            .ok_or_else(|| "xwininfo did not report the X11 root window ID".to_string())?;
        let focus_root = Command::new("xdotool")
            .args(["windowfocus", "--sync", &root_id])
            .status()
            .map_err(|error| format!("could not send focus to the X11 root window: {error}"))?;
        if !focus_root.success() {
            return Err("xdotool could not focus the X11 root window".to_string());
        }
        std::thread::sleep(Duration::from_millis(100));
        let regain_focus = Command::new("xdotool")
            .args(["windowfocus", "--sync", &window_id])
            .status()
            .map_err(|error| format!("could not restore focus to the RIH window: {error}"))?;
        if !regain_focus.success() {
            return Err("xdotool could not restore focus to the RIH window".to_string());
        }
        std::thread::sleep(Duration::from_millis(100));
        Ok(())
    }

    impl Widget for ResizeProbe {
        fn id(&self) -> &str {
            "resize-probe"
        }

        fn layout_style(&self) -> LayoutStyle {
            LayoutStyle::default()
        }

        fn paint(&self, _bounds: Rect, _list: &mut DisplayList) {}

        fn on_event(&mut self, event: &Event, _bounds: Rect) -> bool {
            match event {
                Event::Resized(size) => {
                    self.observed_sizes.lock().unwrap().push(*size);
                    true
                }
                Event::FocusChanged(false) => {
                    *self.observed_focus_loss.lock().unwrap() = true;
                    true
                }
                Event::FocusChanged(true) => {
                    if *self.observed_focus_loss.lock().unwrap() {
                        *self.observed_focus_gain.lock().unwrap() = true;
                    }
                    true
                }
                _ => false,
            }
        }

        fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
            SemanticNode::new(self.id(), SemanticRole::Container, bounds)
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an X11 display; CI executes this under Xvfb"]
    fn native_window_smoke_exercises_keyboard_pointer_focus_resize_and_presents() {
        use rih_widgets::Button;
        use std::time::Duration;
        use winit::platform::x11::EventLoopBuilderExtX11;

        let mut builder = EventLoop::<DesktopUserEvent>::with_user_event();
        builder.with_any_thread(true).with_x11();
        let event_loop = builder
            .build()
            .expect("Xvfb should provide an X11 event loop");
        let proxy = event_loop.create_proxy();
        let scale = smoke_scale_factor();
        let resize_to = (
            (480.0 * scale).round() as u32,
            (300.0 * scale).round() as u32,
        );
        let logical_resize = physical_to_logical_size(resize_to.0, resize_to.1, scale).unwrap();
        let observed_sizes = Arc::new(Mutex::new(Vec::new()));
        let observed_focus_loss = Arc::new(Mutex::new(false));
        let observed_focus_gain = Arc::new(Mutex::new(false));
        let input_value = Arc::new(Mutex::new(String::new()));
        let input_value_for_callback = Arc::clone(&input_value);
        let button_clicked = Arc::new(Mutex::new(false));
        let button_clicked_for_callback = Arc::clone(&button_clicked);
        let root = Container::new("smoke-root")
            .with_background(Color::from_hex(0x123456))
            .with_child(
                TextField::new("input", "")
                    .with_accessible_label("Smoke input")
                    .on_change(move |value| {
                        *input_value_for_callback.lock().unwrap() = value.to_string();
                    }),
            )
            .with_child(Button::new("action", "Click").on_click(move || {
                *button_clicked_for_callback.lock().unwrap() = true;
            }))
            .with_child(ResizeProbe {
                observed_sizes: Arc::clone(&observed_sizes),
                observed_focus_loss: Arc::clone(&observed_focus_loss),
                observed_focus_gain: Arc::clone(&observed_focus_gain),
            });
        let mut runner = DesktopRunner::new(
            UiApp::new(root),
            DesktopOptions {
                title: "RIH native smoke test".to_string(),
                width: 320,
                height: 200,
            },
        );
        let (finished_sender, finished_receiver) = std::sync::mpsc::channel();
        let (input_result_sender, input_result_receiver) = std::sync::mpsc::channel();
        let exit_thread = std::thread::spawn(move || {
            let input_result = drive_native_input("RIH native smoke test", "x");
            let _ = input_result_sender.send(input_result);
            let _ = proxy.send_event(DesktopUserEvent {
                resize_to: Some(resize_to),
                exit_after_frame: true,
                ..DesktopUserEvent::default()
            });
            if finished_receiver
                .recv_timeout(Duration::from_secs(5))
                .is_err()
            {
                let _ = proxy.send_event(DesktopUserEvent {
                    force_exit: true,
                    ..DesktopUserEvent::default()
                });
            }
        });

        event_loop
            .run_app(&mut runner)
            .expect("native event loop should exit cleanly");
        let _ = finished_sender.send(());
        exit_thread
            .join()
            .expect("smoke-test exit thread should finish");
        input_result_receiver
            .recv()
            .expect("keyboard driver did not report its result")
            .expect("xdotool should deliver keyboard input to the native window");
        assert_eq!(*input_value.lock().unwrap(), "x");
        assert!(
            *button_clicked.lock().unwrap(),
            "native pointer click did not activate the Button"
        );
        assert!(
            *observed_focus_loss.lock().unwrap(),
            "native focus loss was not dispatched to the widget tree"
        );
        assert!(
            *observed_focus_gain.lock().unwrap(),
            "native focus regain was not dispatched to the widget tree"
        );

        assert!(
            runner.failure.is_none(),
            "desktop runner reported a failure"
        );
        let window = runner
            .window
            .as_ref()
            .expect("native window was not created");
        assert!((window.scale_factor() - scale).abs() < 0.01);
        let framebuffer = runner
            .framebuffer
            .as_ref()
            .expect("native window never presented a framebuffer");
        assert_eq!((framebuffer.width, framebuffer.height), resize_to);
        assert_eq!(
            framebuffer.pixel(resize_to.0 / 2, resize_to.1 / 2),
            Color::from_hex(0x123456).to_rgba8(),
            "presented framebuffer did not contain the RIH scene background"
        );
        assert_eq!(runner.surface_size, Some(resize_to));
        assert_eq!(
            runner.exit_after_logical_size,
            Some(logical_resize),
            "physical target dimensions were not converted back to logical dimensions"
        );
        assert!(
            observed_sizes
                .lock()
                .unwrap()
                .iter()
                .any(|size| (size.width - logical_resize.width).abs() < 0.1
                    && (size.height - logical_resize.height).abs() < 0.1),
            "resized window dimensions were not dispatched to the widget tree"
        );
    }

    #[test]
    fn ignores_zero_sized_resize_but_delivers_the_next_valid_viewport() {
        let observed_sizes = Arc::new(Mutex::new(Vec::new()));
        let observed_focus_loss = Arc::new(Mutex::new(false));
        let observed_focus_gain = Arc::new(Mutex::new(false));
        let mut runner = DesktopRunner::new(
            UiApp::new(ResizeProbe {
                observed_sizes: Arc::clone(&observed_sizes),
                observed_focus_loss,
                observed_focus_gain,
            }),
            DesktopOptions::default(),
        );

        runner.app.render_frame(Size::new(960.0, 640.0));
        runner.scale_factor = 1.5;
        runner.handle_physical_resize(PhysicalSize::new(0, 900));
        runner.handle_physical_resize(PhysicalSize::new(1200, 0));
        assert!(observed_sizes.lock().unwrap().is_empty());
        assert_eq!(runner.last_resize_event, None);

        runner.handle_physical_resize(PhysicalSize::new(1200, 900));
        assert_eq!(*observed_sizes.lock().unwrap(), [Size::new(800.0, 600.0)]);
        assert_eq!(runner.last_resize_event, Some(Size::new(800.0, 600.0)));
    }

    #[test]
    fn delivers_rapid_resize_events_in_order_using_the_active_scale() {
        let observed_sizes = Arc::new(Mutex::new(Vec::new()));
        let observed_focus_loss = Arc::new(Mutex::new(false));
        let observed_focus_gain = Arc::new(Mutex::new(false));
        let mut runner = DesktopRunner::new(
            UiApp::new(ResizeProbe {
                observed_sizes: Arc::clone(&observed_sizes),
                observed_focus_loss,
                observed_focus_gain,
            }),
            DesktopOptions::default(),
        );

        runner.app.render_frame(Size::new(960.0, 640.0));
        runner.scale_factor = 1.5;
        runner.handle_physical_resize(PhysicalSize::new(1200, 900));
        runner.handle_physical_resize(PhysicalSize::new(1500, 1050));

        assert_eq!(
            *observed_sizes.lock().unwrap(),
            [Size::new(800.0, 600.0), Size::new(1000.0, 700.0)]
        );
        assert_eq!(runner.last_resize_event, Some(Size::new(1000.0, 700.0)));
    }

    #[test]
    fn rejects_zero_sized_windows_before_creating_an_event_loop() {
        let result = run(
            UiApp::new(Container::new("root")),
            DesktopOptions {
                width: 0,
                ..DesktopOptions::default()
            },
        );
        assert!(matches!(result, Err(DesktopError(_))));
    }

    #[test]
    fn cursor_intents_map_to_platform_icons() {
        assert_eq!(
            cursor_icon(rih_core::Cursor::Default),
            winit::window::CursorIcon::Default
        );
        assert_eq!(
            cursor_icon(rih_core::Cursor::Pointer),
            winit::window::CursorIcon::Pointer
        );
        assert_eq!(
            cursor_icon(rih_core::Cursor::Text),
            winit::window::CursorIcon::Text
        );
        assert_eq!(
            cursor_icon(rih_core::Cursor::ResizeHorizontal),
            winit::window::CursorIcon::EwResize
        );
        assert_eq!(
            cursor_icon(rih_core::Cursor::Grab),
            winit::window::CursorIcon::Grab
        );
    }
    #[test]
    fn maps_mouse_buttons_to_core_buttons() {
        assert_eq!(
            map_mouse_button(MouseButton::Left),
            Some(PointerButton::Primary)
        );
        assert_eq!(
            map_mouse_button(MouseButton::Right),
            Some(PointerButton::Secondary)
        );
        assert_eq!(
            map_mouse_button(MouseButton::Middle),
            Some(PointerButton::Middle)
        );
        assert_eq!(map_mouse_button(MouseButton::Other(8)), None);
    }

    #[test]
    fn maps_common_logical_keys_for_widget_shortcuts() {
        assert_eq!(logical_key_name(&Key::Named(NamedKey::Enter)), "Enter");
        assert_eq!(logical_key_name(&Key::Named(NamedKey::Space)), "Space");
        assert_eq!(logical_key_name(&Key::Named(NamedKey::Tab)), "Tab");
        assert_eq!(logical_key_name(&Key::Character("a".into())), "a");
    }

    #[test]
    fn only_forwards_unmodified_text_outside_ime_composition() {
        let plain = Modifiers::default();
        assert!(should_forward_key_text(true, plain, false, true));
        assert!(!should_forward_key_text(false, plain, false, true));
        assert!(!should_forward_key_text(true, plain, false, false));
        assert!(!should_forward_key_text(true, plain, true, true));
        assert!(!should_forward_key_text(
            true,
            Modifiers {
                ctrl: true,
                ..plain
            },
            false,
            true,
        ));
        assert!(!should_forward_key_text(
            true,
            Modifiers { alt: true, ..plain },
            false,
            true,
        ));
    }

    #[test]
    fn empty_ime_preedit_ends_composition_and_reenables_key_text() {
        let plain = Modifiers::default();
        assert!(ime_preedit_is_active("नम"));
        assert!(!ime_preedit_is_active(""));
        assert!(should_forward_key_text(
            true,
            plain,
            ime_preedit_is_active(""),
            true,
        ));
    }

    #[test]
    fn active_scale_factor_keeps_resize_pointer_and_scroll_units_consistent() {
        let observed_sizes = Arc::new(Mutex::new(Vec::new()));
        let observed_focus_loss = Arc::new(Mutex::new(false));
        let observed_focus_gain = Arc::new(Mutex::new(false));
        let root = ResizeProbe {
            observed_sizes: Arc::clone(&observed_sizes),
            observed_focus_loss,
            observed_focus_gain,
        };
        let mut runner = DesktopRunner::new(UiApp::new(root), DesktopOptions::default());
        runner.app.render_frame(Size::new(800.0, 600.0));

        let physical_position = PhysicalPosition::new(150.0, 75.0);
        runner.update_scale_factor(1.0);
        assert_eq!(
            runner.logical_position(physical_position),
            Point::new(150.0, 75.0)
        );
        assert_eq!(
            physical_to_logical_scroll_delta(physical_position, runner.scale_factor),
            (150.0, 75.0)
        );
        runner.handle_physical_resize(PhysicalSize::new(800, 600));
        runner.cursor_position = Some(physical_position);

        runner.update_scale_factor(1.5);
        assert_eq!(
            runner.logical_position(physical_position),
            Point::new(100.0, 50.0)
        );
        assert_eq!(
            runner.cursor_logical_position(),
            Some(Point::new(100.0, 50.0)),
            "mouse press coordinates must use the latest DPI factor"
        );
        assert_eq!(
            physical_to_logical_scroll_delta(physical_position, runner.scale_factor),
            (100.0, 50.0)
        );
        runner.handle_physical_resize(PhysicalSize::new(1200, 900));

        assert_eq!(
            *observed_sizes.lock().unwrap(),
            vec![Size::new(800.0, 600.0), Size::new(800.0, 600.0)],
            "a monitor scale transition should keep the logical viewport stable"
        );
        assert_eq!(runner.last_resize_event, Some(Size::new(800.0, 600.0)));
        assert_eq!(runner.scale_factor, 1.5);
    }

    #[test]
    fn physical_pixel_scroll_deltas_convert_to_logical_units() {
        let physical_delta = PhysicalPosition::new(150.0, -75.0);
        assert_eq!(
            physical_to_logical_scroll_delta(physical_delta, 1.0),
            (150.0, -75.0)
        );
        assert_eq!(
            physical_to_logical_scroll_delta(physical_delta, 1.5),
            (100.0, -50.0)
        );
        assert_eq!(
            physical_to_logical_scroll_delta(physical_delta, 0.0),
            (150.0, -75.0)
        );
    }

    #[test]
    fn invalid_dpi_factors_fall_back_safely() {
        assert_eq!(finite_scale(0.0), 1.0);
        assert_eq!(finite_scale(f64::NAN), 1.0);
        assert_eq!(finite_scale(f64::MAX), 1.0);
        assert_eq!(finite_scale(f64::MIN_POSITIVE), 1.0);
        assert_eq!(finite_scale(2.0), 2.0);
    }

    #[test]
    fn physical_input_and_viewport_dimensions_convert_at_common_dpi_scales() {
        let cases: [(f64, f32, f32); 4] = [
            (1.0, 100.0, 60.0),
            (1.25, 80.0, 48.0),
            (1.5, 66.666_664, 40.0),
            (2.0, 50.0, 30.0),
        ];
        for (scale, expected_x, expected_y) in cases {
            let position = physical_to_logical_position(PhysicalPosition::new(100.0, 60.0), scale);
            assert!((position.x - expected_x).abs() < f32::EPSILON);
            assert!((position.y - expected_y).abs() < f32::EPSILON);
            let size = physical_to_logical_size(100, 60, scale).unwrap();
            assert!((size.width - expected_x).abs() < f32::EPSILON);
            assert!((size.height - expected_y).abs() < f32::EPSILON);
        }

        let invalid_scale_position =
            physical_to_logical_position(PhysicalPosition::new(10.0, 20.0), 0.0);
        assert_eq!(invalid_scale_position, Point::new(10.0, 20.0));
        assert!(physical_to_logical_size(0, 60, 1.5).is_none());
        assert!(physical_to_logical_size(100, 0, 1.5).is_none());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "writes to the Windows system clipboard; run explicitly with --ignored"]
    fn system_clipboard_round_trips_text() {
        let mut clipboard = arboard::Clipboard::new().expect("open the Windows clipboard");
        let previous = clipboard.get_text().ok();
        let probe = format!("rih clipboard probe {}", std::process::id());
        clipboard
            .set_text(probe.clone())
            .expect("write to the Windows clipboard");
        assert_eq!(
            clipboard
                .get_text()
                .expect("read from the Windows clipboard"),
            probe
        );
        if let Some(previous) = previous {
            let _ = clipboard.set_text(previous);
        }
    }
}
