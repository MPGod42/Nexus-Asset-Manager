use std::mem;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde::Serialize;
use tauri::WebviewWindow;

use nexus_vk::{
    load, mesh_stats, LightingPreset, MeshData, MeshStats, OffscreenRenderer, OrbitCamera,
    RgbaImage, ShadingMode, VkViewport,
};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::MapWindowPoints;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, SetFocus,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetAncestor, GetClientRect, GetParent,
    GetWindow, IsWindowVisible, LoadCursorW, PostMessageW, RegisterClassExW, SetParent, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, CS_HREDRAW, CS_OWNDC, CS_VREDRAW, GA_ROOT,
    GWLP_USERDATA, GW_CHILD, HMENU, HWND_TOP, IDC_ARROW, SWP_NOACTIVATE, SWP_NOCOPYBITS,
    SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOW, WM_CONTEXTMENU, WM_DESTROY, WM_ERASEBKGND,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SIZE, WM_TIMER, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
    WS_EX_NOACTIVATE,
};

const CLASS: PCWSTR = w!("NexusVkViewport");
const TIMER_ID: usize = 1;
const WM_VK_PRESENT: u32 = 0x8001;
const WM_VK_INIT: u32 = 0x8002;
const SWAPCHAIN_SETTLE_MS: u64 = 32;
/// Keep the live VkDevice across brief hide/HMR remounts; free it if unused.
const LIVE_IDLE_MS: u64 = 10_000;
/// Shared thumbnail device. Recreating it per asset is what spammed Gpu::new.
const OFFSCREEN_IDLE_MS: u64 = 30_000;

static STATE: Lazy<Mutex<Overlay>> = Lazy::new(|| Mutex::new(Overlay::default()));
static OFFSCREEN: Lazy<Mutex<Option<OffscreenRenderer>>> = Lazy::new(|| Mutex::new(None));
/// 0 = live preview is attached (do not idle-drop the overlay device).
static DETACHED_SINCE_MS: AtomicU64 = AtomicU64::new(0);
static OFFSCREEN_LAST_MS: AtomicU64 = AtomicU64::new(0);
static OFFSCREEN_IDLE_WATCH: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct Overlay {
    hwnd: isize,
    parent: isize,
    renderer: Option<VkViewport>,
    mesh: Option<MeshData>,
    stats: MeshStats,
    cam: OrbitCamera,
    shading: ShadingMode,
    lighting: LightingPreset,
    show_grid: bool,
    auto_rotate: bool,
    dragging: bool,
    panning: bool,
    last_x: i32,
    last_y: i32,
    visible: bool,
    mesh_dirty: bool,
    /// Renderer is on a worker for upload/init — UI must not create a second device.
    renderer_borrowed: bool,
    placed: Option<(i32, i32, i32, i32)>,
    want_w: i32,
    want_h: i32,
    swapchain_dirty: bool,
    size_changed_ms: u64,
}

impl Overlay {
    fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut _)
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ViewportStatsDto {
    pub triangles: u32,
    pub vertices: u32,
    pub mesh_count: u32,
    pub bounds_x: f32,
    pub bounds_y: f32,
    pub bounds_z: f32,
    pub radius: f32,
    pub label: String,
    pub error: Option<String>,
}

impl From<MeshStats> for ViewportStatsDto {
    fn from(s: MeshStats) -> Self {
        Self {
            triangles: s.triangles,
            vertices: s.vertices,
            mesh_count: s.mesh_count,
            bounds_x: s.bounds_x,
            bounds_y: s.bounds_y,
            bounds_z: s.bounds_z,
            radius: s.radius,
            label: s.label,
            error: s.error,
        }
    }
}

fn on_main<T: Send + 'static>(
    window: &WebviewWindow,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    window
        .run_on_main_thread(move || {
            let _ = tx.send(f());
        })
        .map_err(|e| e.to_string())?;
    rx.recv().map_err(|e| e.to_string())
}

fn parent_hwnd(window: &WebviewWindow) -> Result<isize, String> {
    match window.window_handle().map_err(|e| e.to_string())?.as_raw() {
        RawWindowHandle::Win32(h) => Ok(h.hwnd.get()),
        _ => Err("Main window is not Win32".into()),
    }
}

fn register_class() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_OWNDC,
            lpfnWndProc: Some(wndproc),
            hInstance: inst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);
    });
}

fn state_try() -> Option<std::sync::MutexGuard<'static, Overlay>> {
    STATE.try_lock().ok()
}

fn vk_log(message: &str) {
    nexus_vk::log::write(message);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let _ = windows::Win32::Graphics::Gdi::ValidateRect(hwnd, None);
            // Never present from WM_PAINT: present/InvalidateRect re-enter this WndProc.
            let _ = PostMessageW(hwnd, WM_VK_PRESENT, WPARAM(0), LPARAM(0));
            LRESULT(0)
        }
        WM_VK_PRESENT => {
            present_now();
            LRESULT(0)
        }
        WM_VK_INIT => {
            init_renderer_on_ui();
            LRESULT(0)
        }
        WM_SIZE => {
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let w = rc.right - rc.left;
            let h = rc.bottom - rc.top;
            if let Some(mut st) = state_try() {
                st.want_w = w;
                st.want_h = h;
                st.swapchain_dirty = true;
                st.size_changed_ms = now_ms();
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_LBUTTONDOWN => {
            let _ = SetFocus(hwnd);
            if let Some(mut st) = state_try() {
                st.dragging = true;
                st.last_x = loword(lparam);
                st.last_y = hiword(lparam);
            }
            let _ = SetCapture(hwnd);
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            let _ = SetFocus(hwnd);
            if let Some(mut st) = state_try() {
                st.panning = true;
                st.last_x = loword(lparam);
                st.last_y = hiword(lparam);
            }
            let _ = SetCapture(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let mut moved = false;
            if let Some(mut st) = state_try() {
                if st.dragging || st.panning {
                    let x = loword(lparam);
                    let y = hiword(lparam);
                    let dx = x - st.last_x;
                    let dy = y - st.last_y;
                    if dx != 0 || dy != 0 {
                        st.last_x = x;
                        st.last_y = y;
                        if st.panning {
                            st.cam.pan(dx as f32, dy as f32);
                        } else {
                            st.cam.orbit(dx as f32, dy as f32);
                        }
                        moved = true;
                    }
                }
            }
            if moved {
                let _ = PostMessageW(hwnd, WM_VK_PRESENT, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(mut st) = state_try() {
                st.dragging = false;
            }
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            if let Some(mut st) = state_try() {
                st.panning = false;
            }
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        // Right-drag is a viewport gesture, not a request for the app context menu.
        WM_CONTEXTMENU => LRESULT(0),
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as i32;
            if let Some(mut st) = state_try() {
                st.cam.apply_zoom(delta);
            }
            let _ = PostMessageW(hwnd, WM_VK_PRESENT, WPARAM(0), LPARAM(0));
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_ID {
                let mut need_init = false;
                let mut present = false;
                let mut raise = None;
                if let Some(mut st) = state_try() {
                    if st.auto_rotate && st.visible {
                        st.cam.yaw += 0.012;
                    }
                    if st.visible && st.hwnd != 0 {
                        raise = Some((st.hwnd, st.parent));
                    }
                    if st.visible && st.hwnd != 0 && st.renderer.is_none() && !st.renderer_borrowed
                    {
                        need_init = true;
                    } else if st.visible && st.renderer.is_some() {
                        // Keep presenting while the overlay is showing. The first
                        // WM_VK_PRESENT after attach is easy to lose (thumbnail still
                        // holds GPU_WORK, swapchain settle, try_lock) and nothing else
                        // retried it unless auto-rotate was on — so the first mesh
                        // stayed blank until the next load posted another present.
                        present = true;
                    }
                }
                if let Some((child, parent)) = raise {
                    ensure_above_siblings(HWND(child as *mut _), host_hwnd(parent));
                }
                if need_init {
                    schedule_renderer_init(hwnd.0 as isize);
                } else if present {
                    let _ = PostMessageW(hwnd, WM_VK_PRESENT, WPARAM(0), LPARAM(0));
                }
                maybe_idle_drop_gpus();
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let renderer = if let Some(mut st) = state_try() {
                st.hwnd = 0;
                st.renderer.take()
            } else {
                None
            };
            if renderer.is_some() {
                std::thread::spawn(move || drop(renderer));
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn loword(lp: LPARAM) -> i32 {
    (lp.0 as i16) as i32
}
fn hiword(lp: LPARAM) -> i32 {
    ((lp.0 >> 16) as i16) as i32
}

fn present_now() {
    let Some(_gpu) = crate::jobs::try_gpu() else {
        return;
    };
    let Ok(mut st) = STATE.try_lock() else {
        return;
    };
    if !st.visible || st.hwnd == 0 {
        return;
    }
    unsafe {
        if !IsWindowVisible(st.hwnd()).as_bool() {
            return;
        }
    }
    if st.renderer.as_ref().map(|r| r.is_lost()).unwrap_or(false) {
        vk_log("dropping lost Vulkan device (will recreate on the window thread)");
        let dead = st.renderer.take();
        let hwnd = st.hwnd;
        drop(st);
        drop(_gpu);
        note_lost_device();
        std::thread::spawn(move || drop(dead));
        schedule_renderer_init(hwnd);
        return;
    }
    if st.renderer.is_none() {
        let hwnd = st.hwnd;
        drop(st);
        drop(_gpu);
        schedule_renderer_init(hwnd);
        return;
    }
    {
        let w = st.want_w;
        let h = st.want_h;
        let matches = st
            .renderer
            .as_ref()
            .map(|r| r.matches_extent(w, h))
            .unwrap_or(false);
        if !matches && w >= 8 && h >= 8 {
            // Debounce only while the HWND is still being dragged. After init
            // the swapchain can be stuck at the CreateWindow 8×8 with dirty
            // already cleared — that must resize on the next present.
            if st.swapchain_dirty
                && now_ms().saturating_sub(st.size_changed_ms) < SWAPCHAIN_SETTLE_MS
            {
                return;
            }
            if let Some(r) = st.renderer.as_mut() {
                r.resize(w, h, false);
            }
        }
        st.swapchain_dirty = false;
    }
    if st.mesh_dirty {
        let mesh = st.mesh.take();
        if let Some(r) = st.renderer.as_mut() {
            r.set_mesh_ref(mesh.as_ref());
        }
        st.mesh = mesh;
        st.mesh_dirty = false;
    }
    let shading = st.shading;
    let lighting = st.lighting;
    let show_grid = st.show_grid;
    let cam = st.cam;
    if let Some(r) = &mut st.renderer {
        if r.is_valid() {
            r.set_shading(shading);
            r.set_lighting(lighting);
            r.set_show_grid(show_grid);
            r.render(cam);
        }
    }
}

static RENDERER_INITING: AtomicBool = AtomicBool::new(false);
static MESH_GEN: AtomicU64 = AtomicU64::new(0);
static CLOCK: Lazy<Instant> = Lazy::new(Instant::now);
static NEXT_INIT_MS: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    CLOCK.elapsed().as_millis() as u64
}

fn note_lost_device() {
    NEXT_INIT_MS.store(now_ms().saturating_add(750), Ordering::SeqCst);
}

fn overlay_owner(webview: isize) -> HWND {
    unsafe {
        let root = GetAncestor(HWND(webview as *mut _), GA_ROOT);
        if root.0.is_null() {
            HWND(webview as *mut _)
        } else {
            root
        }
    }
}

fn host_hwnd(webview: isize) -> HWND {
    overlay_owner(webview)
}

/// Map webview-client pixels (from the HTML canvas rect) into the app window's
/// client space so a WS_CHILD sibling of WebView2 sits on that slot.
fn map_client_to_host(webview: isize, x: i32, y: i32) -> POINT {
    let mut pt = POINT { x, y };
    let from = HWND(webview as *mut _);
    let to = host_hwnd(webview);
    if from != to {
        unsafe {
            let _ = MapWindowPoints(from, to, std::slice::from_mut(&mut pt));
        }
    }
    pt
}

fn place_child(hwnd: HWND, webview: isize, x: i32, y: i32, w: i32, h: i32) {
    let pt = map_client_to_host(webview, x, y);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND_TOP,
            pt.x,
            pt.y,
            w,
            h,
            SWP_NOACTIVATE | SWP_NOCOPYBITS,
        );
    }
}

fn ensure_above_siblings(hwnd: HWND, host: HWND) {
    unsafe {
        let top = GetWindow(host, GW_CHILD).unwrap_or_default();
        if top != hwnd {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

fn schedule_renderer_init(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    if now_ms() < NEXT_INIT_MS.load(Ordering::SeqCst) {
        return;
    }
    unsafe {
        let _ = PostMessageW(HWND(hwnd as *mut _), WM_VK_INIT, WPARAM(0), LPARAM(0));
    }
}

/// Create the overlay VkDevice/swapchain on the window thread. Creating them on a
/// worker and presenting from WndProc loses the device on Windows drivers.
fn init_renderer_on_ui() {
    if RENDERER_INITING.swap(true, Ordering::SeqCst) {
        return;
    }
    let (hwnd, visible, has_renderer) = {
        let Ok(st) = STATE.try_lock() else {
            RENDERER_INITING.store(false, Ordering::SeqCst);
            return;
        };
        (st.hwnd, st.visible, st.renderer.is_some())
    };
    if hwnd == 0 || !visible || has_renderer || !crate::jobs::is_preview_active() {
        RENDERER_INITING.store(false, Ordering::SeqCst);
        return;
    }
    if now_ms() < NEXT_INIT_MS.load(Ordering::SeqCst) {
        RENDERER_INITING.store(false, Ordering::SeqCst);
        return;
    }
    unsafe {
        if !IsWindowVisible(HWND(hwnd as *mut _)).as_bool() {
            RENDERER_INITING.store(false, Ordering::SeqCst);
            return;
        }
    }
    let Some(_gpu) = crate::jobs::try_gpu() else {
        RENDERER_INITING.store(false, Ordering::SeqCst);
        return;
    };
    vk_log(&format!("vulkan init starting hwnd={hwnd} (window thread)"));
    let mut rc = RECT::default();
    unsafe {
        let _ = GetClientRect(HWND(hwnd as *mut _), &mut rc);
    }
    let w = (rc.right - rc.left).max(8);
    let h = (rc.bottom - rc.top).max(8);
    let created = VkViewport::try_create(hwnd, w, h);
    let Some(mut r) = created else {
        vk_log("vulkan init FAILED");
        note_lost_device();
        RENDERER_INITING.store(false, Ordering::SeqCst);
        return;
    };
    vk_log(&format!("vulkan init ok {w}x{h}"));
    if let Ok(mut st) = STATE.try_lock() {
        if st.hwnd == hwnd && st.renderer.is_none() && st.visible {
            r.set_shading(st.shading);
            r.set_lighting(st.lighting);
            r.set_show_grid(st.show_grid);
            let mesh = st.mesh.take();
            r.set_mesh_ref(mesh.as_ref());
            st.mesh = mesh;
            st.mesh_dirty = false;
            st.want_w = w;
            st.want_h = h;
            // Surface current_extent can still be the CreateWindow 8×8 at first
            // show. Leave dirty so the timer resizes once DWM reports the real size.
            st.swapchain_dirty = !r.matches_extent(w, h);
            if st.swapchain_dirty {
                st.size_changed_ms = now_ms();
            }
            st.renderer = Some(r);
            unsafe {
                let _ = PostMessageW(st.hwnd(), WM_VK_PRESENT, WPARAM(0), LPARAM(0));
            }
        }
    }
    RENDERER_INITING.store(false, Ordering::SeqCst);
}

fn ensure_hwnd(parent: isize) -> Result<isize, String> {
    register_class();
    let existing = {
        let mut st = STATE.lock().map_err(|e| e.to_string())?;
        if st.hwnd != 0 {
            st.parent = parent;
            Some(st.hwnd)
        } else {
            None
        }
    };
    if let Some(hwnd) = existing {
        unsafe {
            let win = HWND(hwnd as *mut _);
            let host = host_hwnd(parent);
            if GetParent(win).unwrap_or_default() != host {
                let _ = SetParent(win, host);
            }
        }
        return Ok(hwnd);
    }
    // CreateWindow/SetTimer send WM_SIZE/WM_PAINT synchronously. Must not hold STATE.
    let hwnd = unsafe {
        let inst = GetModuleHandleW(None).map_err(|e| e.message())?;
        // Child of the app window, sibling of WebView2 — not a WebView2 descendant.
        // A Vulkan swapchain on a WebView2 child HWND loses the device on present
        // (D3D12 compositor vs vkQueuePresentKHR). A sibling child is clipped to
        // the client area and moves with the window (a WS_POPUP overlay does not).
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE,
            CLASS,
            w!(""),
            WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
            0,
            0,
            8,
            8,
            host_hwnd(parent),
            HMENU::default(),
            inst,
            None,
        )
        .map_err(|e| e.message())?;
        if hwnd.is_invalid() || hwnd.0.is_null() {
            return Err("CreateWindowExW failed".into());
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 1);
        let _ = SetTimer(hwnd, TIMER_ID, 16, None);
        hwnd
    };
    let id = hwnd.0 as isize;
    let mut st = STATE.lock().map_err(|e| e.to_string())?;
    st.hwnd = id;
    st.parent = parent;
    vk_log(&format!("viewport child hwnd created {id}"));
    Ok(id)
}

pub fn attach(window: WebviewWindow) -> Result<bool, String> {
    crate::jobs::set_preview_active(true);
    DETACHED_SINCE_MS.store(0, Ordering::SeqCst);
    // Live preview and thumbnail work each own a VkDevice. Drop the idle
    // offscreen one so we don't keep two instances around.
    drop_offscreen_async("live viewport attached");
    let parent = parent_hwnd(&window)?;
    let hwnd = on_main(&window, move || ensure_hwnd(parent))?;
    let hwnd = hwnd?;
    let has_renderer = STATE
        .lock()
        .map(|st| st.renderer.is_some())
        .unwrap_or(false);
    if has_renderer {
        vk_log("reusing live Vulkan device after attach");
    }
    schedule_renderer_init(hwnd);
    Ok(true)
}

pub fn detach(window: WebviewWindow) -> Result<bool, String> {
    crate::jobs::set_preview_active(false);
    DETACHED_SINCE_MS.store(now_ms().max(1), Ordering::SeqCst);
    let hwnd = on_main(&window, || {
        let mut st = match STATE.lock() {
            Ok(s) => s,
            Err(e) => e.into_inner(),
        };
        st.visible = false;
        st.placed = None;
        // Free the mesh, keep the VkDevice so a quick re-attach (inspector
        // remount, HMR, switching assets) does not call Gpu::new again.
        if let Some(r) = st.renderer.as_mut() {
            r.set_mesh(None);
        }
        st.mesh = None;
        st.mesh_dirty = false;
        st.hwnd
    })?;
    if hwnd != 0 {
        unsafe {
            let _ = ShowWindow(HWND(hwnd as *mut _), SW_HIDE);
        }
    }
    vk_log(&format!(
        "live viewport hidden; Vulkan device kept for {LIVE_IDLE_MS}ms idle"
    ));
    Ok(true)
}

pub fn set_bounds(window: WebviewWindow, x: i32, y: i32, w: i32, h: i32) -> Result<bool, String> {
    let parent = parent_hwnd(&window)?;
    on_main(&window, move || {
        let hwnd = ensure_hwnd(parent)?;
        let visible = w >= 8 && h >= 8;
        let mut skip_place = false;
        let mut need_init = false;
        let mut need_show = false;
        {
            let mut st = STATE.lock().map_err(|e| e.to_string())?;
            let was_visible = st.visible;
            st.visible = visible;
            if visible && st.placed == Some((x, y, w, h)) {
                skip_place = true;
                need_show = !was_visible;
                need_init = !was_visible || st.renderer.is_none();
                st.want_w = w;
                st.want_h = h;
            } else if visible {
                st.placed = Some((x, y, w, h));
                st.want_w = w;
                st.want_h = h;
                need_init = !was_visible || st.renderer.is_none();
                need_show = true;
            }
            // Keep last placement while hidden. Zero-sizing the HWND (old path)
            // left the swapchain at the CreateWindow 8×8, and the first real
            // show often never resized it — until the next mesh forced a place.
        }
        // x/y are webview client coords; map into the app window so this WS_CHILD
        // sibling sits on the HTML canvas slot. SetWindowPos must stay cheap so
        // the view tracks the inspector while the user drags a splitter.
        let win = HWND(hwnd as *mut _);
        if visible {
            if !skip_place {
                place_child(win, parent, x, y, w, h);
            } else {
                ensure_above_siblings(win, host_hwnd(parent));
            }
            unsafe {
                if need_show || !skip_place {
                    let _ = ShowWindow(win, SW_SHOW);
                }
                if need_init || need_show {
                    let _ = PostMessageW(win, WM_VK_INIT, WPARAM(0), LPARAM(0));
                    let _ = PostMessageW(win, WM_VK_PRESENT, WPARAM(0), LPARAM(0));
                }
            }
        } else {
            unsafe {
                let _ = ShowWindow(win, SW_HIDE);
            }
        }
        Ok(true)
    })?
}

/// Re-apply the last HTML-slot rect after the app window is moved or resized.
/// Child windows track the parent automatically; this catches z-order/parent
/// desyncs (WebView2 raising itself) and leftover screen-space placement.
pub fn reapply_placement() {
    let (hwnd, parent, placed, visible) = {
        let Some(st) = state_try() else {
            return;
        };
        (st.hwnd, st.parent, st.placed, st.visible)
    };
    if !visible || hwnd == 0 {
        return;
    }
    let Some((x, y, w, h)) = placed else {
        return;
    };
    place_child(HWND(hwnd as *mut _), parent, x, y, w, h);
}

pub async fn load_path(_window: WebviewWindow, path: String) -> Result<ViewportStatsDto, String> {
    crate::jobs::set_preview_active(true);
    let gen = MESH_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    tokio::task::spawn_blocking(move || {
        let mesh = load(&path);
        let stats = mesh_stats(&mesh);
        let dto = ViewportStatsDto::from(stats.clone());
        if !mesh.has_geometry() {
            let err = mesh
                .error
                .clone()
                .unwrap_or_else(|| "No mesh data in file".into());
            apply_mesh_off_ui(None, stats, gen);
            return Err(err);
        }
        apply_mesh_off_ui(Some(mesh), stats, gen);
        Ok(dto)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn apply_mesh_off_ui(mesh: Option<MeshData>, stats: MeshStats, gen: u64) {
    let hwnd = {
        let mut st = match STATE.lock() {
            Ok(s) => s,
            Err(e) => e.into_inner(),
        };
        if gen != MESH_GEN.load(Ordering::SeqCst) {
            None
        } else {
            st.stats = stats;
            st.cam.reset();
            st.mesh = mesh;
            st.mesh_dirty = true;
            Some(st.hwnd)
        }
    };
    let Some(hwnd) = hwnd else {
        return;
    };
    if hwnd != 0 {
        unsafe {
            let _ = PostMessageW(HWND(hwnd as *mut _), WM_VK_PRESENT, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn set_shading(window: WebviewWindow, mode: String) -> Result<bool, String> {
    on_main(&window, move || {
        let mut st = STATE.lock().map_err(|e| e.to_string())?;
        st.shading = ShadingMode::from_name(&mode);
        let shading = st.shading;
        if let Some(r) = &mut st.renderer {
            r.set_shading(shading);
        }
        if st.hwnd != 0 {
            unsafe {
                let _ = PostMessageW(st.hwnd(), WM_VK_PRESENT, WPARAM(0), LPARAM(0));
            }
        }
        Ok(true)
    })?
}

pub fn set_lighting(window: WebviewWindow, preset: String) -> Result<bool, String> {
    on_main(&window, move || {
        let mut st = STATE.lock().map_err(|e| e.to_string())?;
        st.lighting = LightingPreset::from_name(&preset);
        let lighting = st.lighting;
        if let Some(r) = &mut st.renderer {
            r.set_lighting(lighting);
        }
        if st.hwnd != 0 {
            unsafe {
                let _ = PostMessageW(st.hwnd(), WM_VK_PRESENT, WPARAM(0), LPARAM(0));
            }
        }
        Ok(true)
    })?
}

pub fn set_grid(window: WebviewWindow, show: bool) -> Result<bool, String> {
    on_main(&window, move || {
        let mut st = STATE.lock().map_err(|e| e.to_string())?;
        st.show_grid = show;
        if let Some(r) = &mut st.renderer {
            r.set_show_grid(show);
        }
        if st.hwnd != 0 {
            unsafe {
                let _ = PostMessageW(st.hwnd(), WM_VK_PRESENT, WPARAM(0), LPARAM(0));
            }
        }
        Ok(true)
    })?
}

pub fn set_auto_rotate(window: WebviewWindow, enabled: bool) -> Result<bool, String> {
    on_main(&window, move || {
        let mut st = STATE.lock().map_err(|e| e.to_string())?;
        st.auto_rotate = enabled;
        Ok(true)
    })?
}

pub fn reset_camera(window: WebviewWindow) -> Result<bool, String> {
    on_main(&window, || {
        let mut st = STATE.lock().map_err(|e| e.to_string())?;
        st.cam.reset();
        if st.hwnd != 0 {
            unsafe {
                let _ = PostMessageW(st.hwnd(), WM_VK_PRESENT, WPARAM(0), LPARAM(0));
            }
        }
        Ok(true)
    })?
}

pub fn snapshot_png_data_url() -> Result<String, String> {
    let (mesh, cam) = {
        let st = STATE.lock().map_err(|e| e.to_string())?;
        let mesh = st
            .mesh
            .clone()
            .ok_or_else(|| "No mesh loaded".to_string())?;
        (mesh, st.cam)
    };
    with_offscreen(|renderer| {
        renderer.set_mesh(mesh)?;
        let rgba = renderer.render_rgba(560, 560, cam)?;
        RgbaImage {
            width: 560,
            height: 560,
            rgba,
        }
        .to_data_url_png()
    })
}

pub fn destroy() {
    DETACHED_SINCE_MS.store(0, Ordering::SeqCst);
    if let Ok(mut st) = STATE.lock() {
        st.renderer = None;
        st.mesh = None;
        if st.hwnd != 0 {
            let hwnd = st.hwnd();
            st.hwnd = 0;
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
    drop_offscreen_async("app shutdown");
}

pub fn encode_webp(img: &RgbaImage, quality: f32) -> Result<Vec<u8>, String> {
    let encoder = webp::Encoder::from_rgba(&img.rgba, img.width, img.height);
    Ok(encoder.encode(quality).to_vec())
}

fn is_device_lost(err: &str) -> bool {
    let s = err.to_ascii_lowercase();
    s.contains("device lost")
        || s.contains("error_device_lost")
        || s.contains("surface lost")
        || s.contains("out of device memory")
        || s.contains("vk_error_device")
}

fn take_offscreen() -> Option<OffscreenRenderer> {
    OFFSCREEN_LAST_MS.store(0, Ordering::SeqCst);
    match OFFSCREEN.lock() {
        Ok(mut slot) => slot.take(),
        Err(poisoned) => poisoned.into_inner().take(),
    }
}

fn drop_offscreen_async(reason: &str) {
    let reason = reason.to_string();
    std::thread::spawn(move || {
        let dead = take_offscreen();
        if dead.is_some() {
            vk_log(&format!("dropping offscreen GPU ({reason})"));
        }
        drop(dead);
    });
}

fn watch_offscreen_idle() {
    if OFFSCREEN_IDLE_WATCH.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_millis(1000));
        let last = OFFSCREEN_LAST_MS.load(Ordering::SeqCst);
        if last == 0 {
            OFFSCREEN_IDLE_WATCH.store(false, Ordering::SeqCst);
            return;
        }
        if now_ms().saturating_sub(last) < OFFSCREEN_IDLE_MS {
            continue;
        }
        let Ok(mut slot) = OFFSCREEN.try_lock() else {
            continue;
        };
        if let Some(dead) = slot.take() {
            OFFSCREEN_LAST_MS.store(0, Ordering::SeqCst);
            vk_log("dropping idle offscreen GPU");
            drop(slot);
            drop(dead);
        }
        OFFSCREEN_IDLE_WATCH.store(false, Ordering::SeqCst);
        return;
    });
}

fn maybe_idle_drop_gpus() {
    let now = now_ms();
    let detached = DETACHED_SINCE_MS.load(Ordering::SeqCst);
    if detached != 0
        && now.saturating_sub(detached) >= LIVE_IDLE_MS
        && !crate::jobs::is_preview_active()
    {
        if let Some(mut st) = state_try() {
            if let Some(dead) = st.renderer.take() {
                vk_log("dropping live Vulkan device after idle");
                drop(st);
                std::thread::spawn(move || drop(dead));
            }
        }
    }
    let last = OFFSCREEN_LAST_MS.load(Ordering::SeqCst);
    if last != 0 && now.saturating_sub(last) >= OFFSCREEN_IDLE_MS {
        if let Ok(mut slot) = OFFSCREEN.try_lock() {
            if let Some(dead) = slot.take() {
                OFFSCREEN_LAST_MS.store(0, Ordering::SeqCst);
                vk_log("dropping idle offscreen GPU");
                std::thread::spawn(move || drop(dead));
            }
        }
    }
}

fn with_offscreen<T>(
    f: impl FnOnce(&mut OffscreenRenderer) -> Result<T, String>,
) -> Result<T, String> {
    crate::jobs::with_gpu(|| {
        OFFSCREEN_LAST_MS.store(now_ms().max(1), Ordering::SeqCst);
        let mut slot = OFFSCREEN.lock().map_err(|e| e.to_string())?;
        if slot.is_none() {
            vk_log("creating shared offscreen GPU");
            *slot = Some(OffscreenRenderer::new()?);
        }
        let result = match f(slot.as_mut().unwrap()) {
            Ok(v) => Ok(v),
            Err(e) => {
                // Mesh load failures and "deferred: live viewport" used to
                // destroy the whole VkDevice, so the next thumbnail called
                // Gpu::new again. Only tear down on a real device loss.
                if is_device_lost(&e) {
                    vk_log(&format!("dropping offscreen GPU after device error: {e}"));
                    *slot = None;
                    OFFSCREEN_LAST_MS.store(0, Ordering::SeqCst);
                }
                Err(e)
            }
        };
        drop(slot);
        watch_offscreen_idle();
        result
    })
}

pub fn generate_model_thumbnail(
    path: &str,
    width: u32,
    height: u32,
) -> Result<(Vec<u8>, MeshStats), String> {
    if crate::jobs::is_preview_active() {
        return Err("deferred: live viewport has GPU priority".into());
    }
    with_offscreen(|renderer| {
        if crate::jobs::is_preview_active() {
            return Err("deferred: live viewport has GPU priority".into());
        }
        let mesh = load(path);
        if !mesh.has_geometry() {
            return Err(mesh.error.unwrap_or_else(|| "No mesh data in file".into()));
        }
        let stats = mesh_stats(&mesh);
        renderer.set_mesh(mesh)?;
        let rgba = renderer.render_rgba(width, height, OrbitCamera::default())?;
        let img = RgbaImage {
            width: width.max(8),
            height: height.max(8),
            rgba,
        };
        Ok((encode_webp(&img, 85.0)?, stats))
    })
}

pub fn generate_model_angles(path: &str, size: u32) -> Result<(Vec<String>, MeshStats), String> {
    if crate::jobs::is_preview_active() {
        return Err("deferred: live viewport has GPU priority".into());
    }
    with_offscreen(|renderer| generate_model_angles_inner(renderer, path, size))
}

fn generate_model_angles_inner(
    renderer: &mut OffscreenRenderer,
    path: &str,
    size: u32,
) -> Result<(Vec<String>, MeshStats), String> {
    let mesh = load(path);
    if !mesh.has_geometry() {
        return Err(mesh.error.unwrap_or_else(|| "No mesh data in file".into()));
    }
    let stats = mesh_stats(&mesh);
    renderer.set_mesh(mesh)?;
    let yaws = [
        0.65,
        0.65 + std::f32::consts::TAU / 3.0,
        0.65 + 2.0 * std::f32::consts::TAU / 3.0,
    ];
    let mut urls = Vec::new();
    for yaw in yaws {
        let rgba = renderer.render_rgba(
            size,
            size,
            OrbitCamera {
                yaw,
                pitch: 0.45,
                zoom: 1.0,
                ..OrbitCamera::default()
            },
        )?;
        let img = RgbaImage {
            width: size.max(8),
            height: size.max(8),
            rgba,
        };
        let bytes = encode_webp(&img, 90.0)?;
        use base64::Engine;
        urls.push(format!(
            "data:image/webp;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ));
    }
    Ok((urls, stats))
}
