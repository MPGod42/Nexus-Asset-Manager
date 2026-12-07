use std::mem;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::Instant;

use once_cell::sync::OnceCell;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
    FillRect, GetDC, GetStockObject, GetTextExtentPoint32W, InvalidateRect, LineTo, MoveToEx,
    Rectangle, ReleaseDC, SelectObject, SetBkMode, SetTextColor, StretchDIBits, TextOutW,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DIB_RGB_COLORS, DT_CENTER, DT_LEFT, DT_TOP, DT_VCENTER, DT_WORDBREAK, FW_BOLD,
    FW_NORMAL, HBRUSH, HDC, HFONT, NULL_BRUSH, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, SRCCOPY,
    TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, GetFocus, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE,
    TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowLongPtrW, KillTimer,
    LoadCursorW, MoveWindow, PostMessageW, RegisterClassExW, SendMessageW, SetCursor, SetParent,
    SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, CREATESTRUCTW, CS_HREDRAW, CS_OWNDC,
    CS_VREDRAW, GWLP_ID, GWLP_USERDATA, HMENU, HWND_MESSAGE, HWND_TOP, IDC_ARROW, IDC_HAND,
    SWP_NOACTIVATE, SW_SHOW, WINDOW_EX_STYLE, WM_APP, WM_CONTEXTMENU, WM_CREATE, WM_DESTROY,
    WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT,
    WM_PRINTCLIENT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SIZE, WM_TIMER, WNDCLASSEXW,
    WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_VISIBLE,
};

use crate::log;
use crate::settings::{self, ShadingMode};
use crate::webview_commands::{parse_web_message, PreviewMessage};
use crate::webview_host::{
    clear_pending_for, invalidate_environment, WebViewHost, WM_WEBVIEW_FAILED, WM_WEBVIEW_MESSAGE,
    WM_WEBVIEW_READY,
};
use nexus_vk::{
    camera_matrices, load, load_from_bytes, LightingPreset, MeshData, OffscreenRenderer,
    OrbitCamera, VkViewport,
};

pub const TOOLBAR_H: i32 = 32;
const WM_RUN: u32 = WM_APP + 1;
const WM_PRESENT: u32 = WM_APP + 2;
const TIMER_PRESENT: usize = 1;

const BG: COLORREF = COLORREF(0x0014120F); // RGB 0x0F,0x14,0x20 as COLORREF (0x00BBGGRR)
const TOOLBAR_BG: COLORREF = COLORREF(0x001D120D);
const HUD_BG: COLORREF = COLORREF(0x00170F0B);
const ACCENT: COLORREF = COLORREF(0x00F6823B);
const TEXT_MAIN: COLORREF = COLORREF(0x00F9F5F1);
const TEXT_MUTED: COLORREF = COLORREF(0x00B8A394);
const TEXT_DIM: COLORREF = COLORREF(0x008B7464);
const BORDER: COLORREF = COLORREF(0x004F372A);
const HOVER: COLORREF = COLORREF(0x00473126);

static DLL_INSTANCE: AtomicIsize = AtomicIsize::new(0);
static CLASSES: OnceCell<()> = OnceCell::new();

const HOST_CLASS: PCWSTR = w!("Nexus3DPreviewHandler.Host");
const VIEW_CLASS: PCWSTR = w!("Nexus3DPreviewHandler.Viewport");
const OVERLAY_CLASS: PCWSTR = w!("Nexus3DPreviewHandler.Overlay");
const BAR_CLASS: PCWSTR = w!("Nexus3DPreviewHandler.Toolbar");
const HUD_CLASS: PCWSTR = w!("Nexus3DPreviewHandler.Hud");
const BTN_CLASS: PCWSTR = w!("Nexus3DPreviewHandler.Btn");
const MARSHAL_CLASS: PCWSTR = w!("Nexus3DPreviewHandler.Marshal");

pub fn set_dll_instance(inst: isize) {
    DLL_INSTANCE.store(inst, Ordering::SeqCst);
}

pub fn dll_instance() -> windows::Win32::Foundation::HINSTANCE {
    let v = DLL_INSTANCE.load(Ordering::SeqCst);
    if v == 0 {
        unsafe { GetModuleHandleW(None).unwrap_or_default().into() }
    } else {
        windows::Win32::Foundation::HINSTANCE(v as *mut _)
    }
}

fn hwnd_ok(h: HWND) -> bool {
    !h.is_invalid() && !h.0.is_null()
}

fn vk_shading(mode: ShadingMode) -> nexus_vk::ShadingMode {
    match mode {
        ShadingMode::Shaded => nexus_vk::ShadingMode::Shaded,
        ShadingMode::Wireframe => nexus_vk::ShadingMode::Wireframe,
        ShadingMode::Normals => nexus_vk::ShadingMode::Normals,
        ShadingMode::Clay => nexus_vk::ShadingMode::Clay,
    }
}

unsafe fn create_child(
    class: PCWSTR,
    style: windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    parent: HWND,
    menu: HMENU,
    inst: windows::Win32::Foundation::HINSTANCE,
    lp: *const core::ffi::c_void,
) -> HWND {
    CreateWindowExW(
        WINDOW_EX_STYLE(0),
        class,
        w!(""),
        style,
        x,
        y,
        w,
        h,
        parent,
        menu,
        inst,
        Some(lp),
    )
    .unwrap_or_default()
}

#[derive(Clone, Debug, Default)]
pub struct PreviewLoadMetrics {
    pub boot: bool,
    pub ready: bool,
    pub ui: bool,
    pub ready_ms: Option<u128>,
    pub ui_ms: Option<u128>,
}

pub struct PreviewUi {
    pub host: HWND,
    viewport: HWND,
    overlay: HWND,
    toolbar: HWND,
    hud: HWND,
    buttons: [HWND; 4],
    vk: Option<VkViewport>,
    renderer: Option<OffscreenRenderer>,
    mesh: Option<MeshData>,
    cam: OrbitCamera,
    dragging: bool,
    panning: bool,
    last_x: i32,
    last_y: i32,
    shading: ShadingMode,
    lighting: LightingPreset,
    show_grid: bool,
    auto_rotate: bool,
    gpu_ready: bool,
    gpu_tried: bool,
    blit_only: bool,
    gpu_error: Option<String>,
    frame: Option<(i32, i32, Vec<u8>)>,
    present_queued: bool,
    font: HFONT,
    font_bold: HFONT,
    btn_hover: [bool; 4],
    text_content: Option<String>,
    content_name: Option<String>,
    webview: Option<WebViewHost>,
    webview_pending: bool,
    pending_path: Option<String>,
    showing_model: bool,
    load_started: Option<Instant>,
    metrics: PreviewLoadMetrics,
    ui_ready: AtomicBool,
    last_preview_error: Option<String>,
}

impl PreviewUi {
    pub fn create(parent: HWND, area: RECT) -> Option<Box<PreviewUi>> {
        register_classes();
        let inst = dll_instance();
        let mut ui = Box::new(PreviewUi {
            host: HWND::default(),
            viewport: HWND::default(),
            overlay: HWND::default(),
            toolbar: HWND::default(),
            hud: HWND::default(),
            buttons: [HWND::default(); 4],
            vk: None,
            renderer: None,
            mesh: None,
            cam: OrbitCamera::default(),
            dragging: false,
            panning: false,
            last_x: 0,
            last_y: 0,
            shading: settings::shading(),
            lighting: LightingPreset::Studio,
            show_grid: true,
            auto_rotate: false,
            gpu_ready: false,
            gpu_tried: false,
            blit_only: false,
            gpu_error: None,
            frame: None,
            present_queued: false,
            font: HFONT::default(),
            font_bold: HFONT::default(),
            btn_hover: [false; 4],
            text_content: None,
            content_name: None,
            webview: None,
            webview_pending: false,
            pending_path: None,
            showing_model: false,
            load_started: None,
            metrics: PreviewLoadMetrics::default(),
            ui_ready: AtomicBool::new(false),
            last_preview_error: None,
        });
        unsafe {
            ui.font = CreateFontW(
                -11,
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET.0 as u32,
                OUT_DEFAULT_PRECIS.0 as u32,
                CLIP_DEFAULT_PRECIS.0 as u32,
                CLEARTYPE_QUALITY.0 as u32,
                DEFAULT_PITCH.0 as u32,
                w!("Segoe UI"),
            );
            ui.font_bold = CreateFontW(
                -11,
                0,
                0,
                0,
                FW_BOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET.0 as u32,
                OUT_DEFAULT_PRECIS.0 as u32,
                CLIP_DEFAULT_PRECIS.0 as u32,
                CLEARTYPE_QUALITY.0 as u32,
                DEFAULT_PITCH.0 as u32,
                w!("Consolas"),
            );
        }
        let w = (area.right - area.left).max(0);
        let h = (area.bottom - area.top).max(0);
        let parent = if hwnd_ok(parent) {
            parent
        } else {
            HWND::default()
        };
        let host = unsafe {
            create_child(
                HOST_CLASS,
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                area.left,
                area.top,
                w,
                h,
                parent,
                HMENU::default(),
                inst,
                ui.as_mut() as *mut PreviewUi as *const _,
            )
        };
        if !hwnd_ok(host) {
            return None;
        }
        ui.host = host;
        unsafe {
            SetWindowLongPtrW(host, GWLP_USERDATA, ui.as_mut() as *mut PreviewUi as isize);
        }
        ui.create_children();
        ui.layout();
        let _ = unsafe { ShowWindow(host, SW_SHOW) };
        Some(ui)
    }

    fn create_children(&mut self) {
        let inst = dll_instance();
        let self_ptr = self as *mut PreviewUi as *const _;
        unsafe {
            self.toolbar = create_child(
                BAR_CLASS,
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN,
                0,
                0,
                10,
                TOOLBAR_H,
                self.host,
                HMENU::default(),
                inst,
                self_ptr,
            );
            SetWindowLongPtrW(self.toolbar, GWLP_USERDATA, self as *mut PreviewUi as isize);
            let labels = [w!("Shaded"), w!("Wire"), w!("Normals"), w!("Clay")];
            let mut x = 6i32;
            for i in 0..4 {
                let width = measure_button_width(labels[i]) + 18;
                self.buttons[i] = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    BTN_CLASS,
                    labels[i],
                    WS_CHILD | WS_VISIBLE,
                    x,
                    4,
                    width,
                    24,
                    self.toolbar,
                    HMENU((i as isize + 1) as *mut _),
                    inst,
                    Some(self_ptr),
                )
                .unwrap_or_default();
                SetWindowLongPtrW(
                    self.buttons[i],
                    GWLP_USERDATA,
                    self as *mut PreviewUi as isize,
                );
                x += width + 4;
            }
            self.viewport = create_child(
                VIEW_CLASS,
                WS_CHILD | WS_CLIPSIBLINGS,
                0,
                TOOLBAR_H,
                10,
                10,
                self.host,
                HMENU::default(),
                inst,
                self_ptr,
            );
            SetWindowLongPtrW(
                self.viewport,
                GWLP_USERDATA,
                self as *mut PreviewUi as isize,
            );
            self.overlay = create_child(
                OVERLAY_CLASS,
                WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
                0,
                0,
                10,
                10,
                self.host,
                HMENU::default(),
                inst,
                self_ptr,
            );
            SetWindowLongPtrW(self.overlay, GWLP_USERDATA, self as *mut PreviewUi as isize);
            let _ = SetTimer(self.host, TIMER_PRESENT, 16, None);
            self.hud = create_child(
                HUD_CLASS,
                WS_CHILD,
                8,
                40,
                220,
                92,
                self.host,
                HMENU::default(),
                inst,
                self_ptr,
            );
            SetWindowLongPtrW(self.hud, GWLP_USERDATA, self as *mut PreviewUi as isize);
        }
    }

    pub fn set_parent_and_rect(&mut self, parent: HWND, area: RECT) {
        if hwnd_ok(parent) {
            let _ = unsafe { SetParent(self.host, parent) };
        }
        self.set_rect(area);
    }

    pub fn set_rect(&mut self, area: RECT) {
        let w = (area.right - area.left).max(0);
        let h = (area.bottom - area.top).max(0);
        let _ = unsafe { MoveWindow(self.host, area.left, area.top, w, h, true) };
        self.layout();
        self.schedule_present();
    }

    fn layout(&mut self) {
        if !hwnd_ok(self.host) {
            return;
        }
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.host, &mut rc);
        }
        let w = (rc.right - rc.left).max(0);
        let h = (rc.bottom - rc.top).max(0);
        let top =
            if self.webview.is_some() || self.text_content.is_some() || self.content_name.is_some()
            {
                0
            } else {
                TOOLBAR_H
            };
        unsafe {
            let simple = self.webview.is_some()
                || self.text_content.is_some()
                || self.content_name.is_some();
            let _ = ShowWindow(
                self.toolbar,
                if simple {
                    windows::Win32::UI::WindowsAndMessaging::SW_HIDE
                } else {
                    SW_SHOW
                },
            );
            if hwnd_ok(self.viewport) {
                let _ = MoveWindow(self.viewport, 0, top, w, (h - top).max(0), true);
                if self.showing_model {
                    let _ = ShowWindow(self.viewport, SW_SHOW);
                }
            }
            if hwnd_ok(self.overlay) {
                let _ = MoveWindow(self.overlay, 0, 0, w, h, true);
                if self.showing_model {
                    // The 3D swapchain is on `viewport`. WebView2 must be a
                    // child of that HWND so its transparent regions show the
                    // scene; a sibling overlay would occlude it.
                    let _ = ShowWindow(
                        self.overlay,
                        windows::Win32::UI::WindowsAndMessaging::SW_HIDE,
                    );
                } else if self.webview.is_some() {
                    let _ = ShowWindow(self.overlay, SW_SHOW);
                    let _ = SetWindowPos(
                        self.overlay,
                        HWND_TOP,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE
                            | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE
                            | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE,
                    );
                } else {
                    let _ = ShowWindow(
                        self.overlay,
                        windows::Win32::UI::WindowsAndMessaging::SW_HIDE,
                    );
                }
            }
            if let Some(webview) = &self.webview {
                let (pw, ph) = self.webview_parent_size();
                let _ = webview.set_bounds(pw, ph);
            }
            let _ = MoveWindow(self.toolbar, 0, 0, w, top, true);
            let mut x = 6i32;
            for btn in &self.buttons {
                if hwnd_ok(*btn) {
                    let mut brc = RECT::default();
                    let _ = GetClientRect(*btn, &mut brc);
                    let bw = (brc.right - brc.left).max(40);
                    let _ = MoveWindow(*btn, x, 4, bw, 24, true);
                    x += bw + 4;
                }
            }
        }
        self.layout_hud(w, h, top);
        if hwnd_ok(self.hud) {
            unsafe {
                let _ = SetWindowPos(
                    self.hud,
                    HWND_TOP,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE,
                );
                let _ = SetWindowPos(
                    self.toolbar,
                    HWND_TOP,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE,
                );
            }
        }
    }

    fn layout_hud(&mut self, w: i32, h: i32, top: i32) {
        let visible = self.webview.is_none()
            && self
                .mesh
                .as_ref()
                .map(|m| m.has_geometry())
                .unwrap_or(false);
        if !hwnd_ok(self.hud) {
            return;
        }
        unsafe {
            let _ = ShowWindow(
                self.hud,
                if visible {
                    SW_SHOW
                } else {
                    windows::Win32::UI::WindowsAndMessaging::SW_HIDE
                },
            );
        }
        if !visible {
            return;
        }
        let hud_w = ((w - 16).max(8)).min(260).max(200);
        let hud_h = 16 + 19 * 4;
        let y = (h - hud_h - 8).max(top + 8);
        let _ = unsafe { MoveWindow(self.hud, 8, y, hud_w, hud_h, true) };
    }

    pub fn load_path(&mut self, path: Option<&str>) {
        let mesh = path.filter(|p| !p.trim().is_empty()).map(load);
        self.apply_mesh(mesh);
    }

    pub fn load_asset_path(&mut self, path: Option<&str>) {
        self.clear_content();
        self.metrics = PreviewLoadMetrics::default();
        self.last_preview_error = None;
        self.ui_ready.store(false, Ordering::SeqCst);
        self.load_started = Some(Instant::now());
        let Some(path) = path.filter(|p| !p.trim().is_empty()) else {
            self.load_path(None);
            return;
        };
        self.pending_path = Some(path.to_string());
        let ext = std::path::Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_model = is_model_extension(&ext);
        self.showing_model = is_model;
        if !is_model {
            self.vk = None;
            self.renderer = None;
            self.gpu_tried = false;
            self.blit_only = false;
            self.mesh = None;
            if hwnd_ok(self.viewport) {
                unsafe {
                    let _ = ShowWindow(
                        self.viewport,
                        windows::Win32::UI::WindowsAndMessaging::SW_HIDE,
                    );
                }
            }
        }
        if is_model {
            self.load_path(Some(path));
            if hwnd_ok(self.viewport) {
                unsafe {
                    let _ = ShowWindow(self.viewport, SW_SHOW);
                }
            }
        } else if is_text_extension(&ext) {
            let data = read_file_prefix(path, 128 * 1024);
            self.load_text(&data, path);
        } else if is_image_extension(&ext) {
            self.load_text(b"Loading image preview...", path);
        } else if is_video_extension(&ext) || is_audio_extension(&ext) {
            self.load_text(b"Loading media preview...", path);
        } else {
            self.load_text(b"Loading preview...", path);
        }
        self.attach_or_start_webview(path);
    }

    fn attach_or_start_webview(&mut self, path: &str) {
        let parent = self.webview_parent_hwnd();
        let (width, height) = self.webview_parent_size();
        if let Some(webview) = self.webview.as_mut() {
            if webview.is_dead() {
                log::write("Active Explorer WebView2 is dead; dropping for recreation");
                let _ = self.webview.take();
                invalidate_environment("active webview dead");
            } else if webview.reparent(parent, width, height).is_err() {
                log::write("Explorer WebView2 reparent failed; dropping controller");
                let _ = self.webview.take();
                invalidate_environment("reparent failed");
            } else if let Err(err) = webview.navigate(path) {
                log::write(&format!(
                    "Explorer WebView2 navigation failed: {err}; dropping controller"
                ));
                let _ = self.webview.take();
                invalidate_environment("navigate failed");
            } else {
                self.layout();
                return;
            }
        }
        match WebViewHost::take_or_start(parent, width, height, path, self.host.0 as isize) {
            Some(webview) => {
                self.webview = Some(webview);
                self.webview_pending = false;
                self.layout();
            }
            None => {
                self.webview_pending = true;
            }
        }
    }

    fn handle_webview_failed(&mut self) {
        let had_live = self.webview.take().is_some();
        self.webview_pending = false;
        if had_live {
            invalidate_environment("ProcessFailed on active host");
        }
        if let Some(path) = self.pending_path.clone() {
            let ext = std::path::Path::new(&path)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if is_model_extension(&ext) {
                // Native Vulkan viewport + toolbar remain usable even without WebView2.
                self.layout();
                self.schedule_present();
                return;
            }
            if is_image_extension(&ext)
                && std::fs::metadata(&path)
                    .map(|m| m.len() <= 64 * 1024 * 1024)
                    .unwrap_or(false)
            {
                self.load_image(&path);
                return;
            }
            if !is_text_extension(&ext) {
                self.load_text(
                    b"WebView2 preview host recovered from an error.\r\nSelect another file or re-select this item to retry.",
                    &path,
                );
                return;
            }
        }
        self.layout();
        unsafe {
            let _ = InvalidateRect(self.host, None, true);
        }
    }

    fn take_ready_webview(&mut self) {
        let Some(mut webview) = WebViewHost::take_ready() else {
            return;
        };
        let parent = self.webview_parent_hwnd();
        let (width, height) = self.webview_parent_size();
        if webview.reparent(parent, width, height).is_err() {
            webview.park();
            return;
        }
        if let Some(path) = self.pending_path.clone() {
            let _ = webview.navigate(&path);
        }
        self.webview = Some(webview);
        self.webview_pending = false;
        self.layout();
    }

    fn webview_parent_hwnd(&self) -> isize {
        // Models: parent to the Vulkan HWND so DefaultBackgroundColor A=0
        // composites onto the swapchain. Other types: sibling overlay so a
        // swapchain never paints over documents/media.
        if self.showing_model && hwnd_ok(self.viewport) {
            self.viewport.0 as isize
        } else if hwnd_ok(self.overlay) {
            self.overlay.0 as isize
        } else {
            self.host.0 as isize
        }
    }

    fn webview_parent_size(&self) -> (i32, i32) {
        let hwnd = if self.showing_model && hwnd_ok(self.viewport) {
            self.viewport
        } else if hwnd_ok(self.overlay) {
            self.overlay
        } else {
            self.host
        };
        if !hwnd_ok(hwnd) {
            return (8, 8);
        }
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut rc);
        }
        ((rc.right - rc.left).max(8), (rc.bottom - rc.top).max(8))
    }

    pub fn load_metrics(&self) -> PreviewLoadMetrics {
        self.metrics.clone()
    }

    pub fn is_explorer_ui_ready(&self) -> bool {
        self.ui_ready.load(Ordering::SeqCst)
    }

    pub fn last_preview_error(&self) -> Option<&str> {
        self.last_preview_error.as_deref()
    }

    pub fn current_shading(&self) -> ShadingMode {
        self.shading
    }

    pub fn execute_preview_script(&self, javascript: &str) {
        if let Some(webview) = self.webview.as_ref() {
            let _ = webview.execute_script(javascript);
        }
    }

    pub fn pump_webview_messages(&mut self) {
        self.process_webview_messages();
    }

    pub fn load_bytes(&mut self, data: &[u8], name: &str) {
        self.apply_mesh(Some(load_from_bytes(data, name)));
    }

    pub fn load_asset_bytes(&mut self, data: &[u8], name: &str) {
        self.clear_content();
        let ext = std::path::Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if is_text_extension(&ext) {
            self.load_text(data, name);
        } else if is_image_extension(&ext) {
            self.load_image_bytes(data, name);
        } else if is_model_extension(&ext) {
            self.load_bytes(data, name);
        } else {
            self.load_text(
                b"This file type is not supported by the Explorer handler.",
                name,
            );
        }
    }

    fn clear_content(&mut self) {
        self.text_content = None;
        self.content_name = None;
        self.frame = None;
        self.gpu_error = None;
    }

    fn load_text(&mut self, data: &[u8], name: &str) {
        self.text_content = Some(decode_text(data));
        self.content_name = Some(name.to_string());
        self.mesh = None;
        self.layout();
        unsafe {
            let _ = InvalidateRect(self.viewport, None, true);
        }
    }

    fn load_image(&mut self, path: &str) {
        match image::ImageReader::open(path)
            .and_then(|reader| reader.decode().map_err(std::io::Error::other))
        {
            Ok(img) => self.set_image(img, path),
            Err(err) => self.load_text(format!("Unable to decode image: {err}").as_bytes(), path),
        }
    }

    fn load_image_bytes(&mut self, data: &[u8], name: &str) {
        match image::load_from_memory(data) {
            Ok(img) => self.set_image(img, name),
            Err(err) => self.load_text(format!("Unable to decode image: {err}").as_bytes(), name),
        }
    }

    fn set_image(&mut self, img: image::DynamicImage, name: &str) {
        let img = img.thumbnail(2048, 2048).to_rgba8();
        let (w, h) = img.dimensions();
        let mut pixels = img.into_raw();
        for px in pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        self.text_content = None;
        self.content_name = Some(name.to_string());
        self.mesh = None;
        self.frame = Some((w as i32, h as i32, pixels));
        self.layout();
        unsafe {
            let _ = InvalidateRect(self.viewport, None, true);
        }
    }

    fn apply_mesh(&mut self, mesh: Option<MeshData>) {
        self.mesh = mesh;
        self.cam.reset();
        if let Some(mesh) = &self.mesh {
            log::write(&format!(
                "preview mesh {} verts={} tris={} err={:?}",
                mesh.label,
                mesh.vertex_count(),
                mesh.triangle_count(),
                mesh.error
            ));
        } else {
            log::write("preview mesh missing");
        }
        if let Some(r) = &mut self.vk {
            r.set_mesh_ref(self.mesh.as_ref());
        }
        if let Some(r) = &mut self.renderer {
            if let Err(ex) = r.set_mesh_ref(self.mesh.as_ref()) {
                log::write(&format!("mesh upload failed: {ex}"));
                self.gpu_error = Some(ex);
            }
        }
        self.layout();
        unsafe {
            let _ = InvalidateRect(self.hud, None, true);
        }
        self.post_mesh_stats();
        self.schedule_present();
    }

    fn post_mesh_stats(&self) {
        let Some(mesh) = self.mesh.as_ref() else {
            return;
        };
        let Some(webview) = self.webview.as_ref() else {
            return;
        };
        let payload = serde_json::json!({
            "type": "nexus-3d",
            "command": "stats",
            "value": {
                "triangles": mesh.triangle_count(),
                "vertices": mesh.vertex_count(),
                "meshCount": 1usize.max(mesh.mesh_count.max(0) as usize),
                "bounds": {
                    "width": (mesh.bounds_x() * 100.0).round() / 100.0,
                    "height": (mesh.bounds_y() * 100.0).round() / 100.0,
                    "depth": (mesh.bounds_z() * 100.0).round() / 100.0
                }
            }
        });
        let _ = webview.post_json(&payload);
    }

    pub fn set_gpu_ready(&mut self) {
        self.gpu_ready = true;
        self.layout();
        unsafe {
            let _ = InvalidateRect(self.host, None, false);
            let _ = InvalidateRect(self.hud, None, true);
        }
        self.schedule_present();
    }

    pub fn schedule_present(&mut self) {
        if self.present_queued || !hwnd_ok(self.host) {
            return;
        }
        self.present_queued = true;
        unsafe {
            let _ = PostMessageW(self.host, WM_PRESENT, WPARAM(0), LPARAM(0));
        }
    }

    pub fn force_present(&mut self) {
        self.present_queued = false;
        self.present_now();
    }

    pub fn present_now(&mut self) {
        let has_mesh = self
            .mesh
            .as_ref()
            .map(|m| m.has_geometry())
            .unwrap_or(false);
        if self.webview.is_some() && !has_mesh {
            return;
        }
        self.try_init_gpu();
        let (w, h) = self.scene_size();
        if self.vk.as_ref().map(|r| r.is_lost()).unwrap_or(false) {
            log::write("swapchain lost; falling back to blit");
            self.vk = None;
            self.blit_only = true;
            if hwnd_ok(self.viewport) {
                unsafe {
                    let _ = ShowWindow(
                        self.viewport,
                        windows::Win32::UI::WindowsAndMessaging::SW_HIDE,
                    );
                }
            }
            self.gpu_tried = false;
            self.try_init_gpu();
        }
        if let Some(r) = &mut self.vk {
            if w >= 8 && h >= 8 && !r.matches_extent(w, h) {
                r.resize(w, h, false);
            }
            r.set_shading(vk_shading(self.shading));
            r.set_lighting(self.lighting);
            r.set_show_grid(self.show_grid);
            if self.auto_rotate {
                self.cam.orbit(0.8, 0.0);
            }
            r.render(self.cam);
            return;
        }
        if let Some(r) = &mut self.renderer {
            if w >= 8 && h >= 8 {
                r.set_shading(vk_shading(self.shading));
                r.set_lighting(self.lighting);
                r.set_show_grid(self.show_grid);
                if self.auto_rotate {
                    self.cam.orbit(0.8, 0.0);
                }
                let mut pixels = self.frame.take().map(|(_, _, p)| p).unwrap_or_default();
                match r.render_bgra_into(w as u32, h as u32, self.cam, &mut pixels) {
                    Ok(()) => {
                        self.frame = Some((w, h, pixels));
                        self.gpu_error = None;
                    }
                    Err(ex) => {
                        log::write(&format!("preview render failed: {ex}"));
                        self.gpu_error = Some(ex);
                        if !pixels.is_empty() {
                            self.frame = Some((w, h, pixels));
                        }
                    }
                }
            }
        }
        unsafe {
            self.blit_scene();
        }
    }

    unsafe fn blit_scene(&self) {
        if !hwnd_ok(self.host) {
            return;
        }
        let Some((fw, fh, pixels)) = self.frame.as_ref() else {
            let _ = InvalidateRect(self.host, None, false);
            return;
        };
        let (sw, sh) = self.scene_size();
        if sw < 1 || sh < 1 {
            return;
        }
        let hdc = GetDC(self.host);
        if hdc.is_invalid() {
            let _ = InvalidateRect(self.host, None, false);
            return;
        }
        let top =
            if self.webview.is_some() || self.text_content.is_some() || self.content_name.is_some()
            {
                0
            } else {
                TOOLBAR_H
            };
        blit_bgra(hdc, pixels, *fw, *fh, 0, top, sw, sh);
        let _ = ReleaseDC(self.host, hdc);
    }

    fn scene_size(&self) -> (i32, i32) {
        if !hwnd_ok(self.host) {
            return (0, 0);
        }
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.host, &mut rc);
        }
        let top =
            if self.webview.is_some() || self.text_content.is_some() || self.content_name.is_some()
            {
                0
            } else {
                TOOLBAR_H
            };
        (
            (rc.right - rc.left).max(0),
            (rc.bottom - rc.top - top).max(0),
        )
    }

    fn try_init_gpu(&mut self) {
        if self.vk.is_some() || self.renderer.is_some() || !self.gpu_ready {
            return;
        }
        if !self
            .mesh
            .as_ref()
            .map(|m| m.has_geometry())
            .unwrap_or(false)
        {
            return;
        }
        let (w, h) = self.scene_size();
        if w < 8 || h < 8 {
            return;
        }
        if self.gpu_tried {
            return;
        }
        self.gpu_tried = true;
        if !self.blit_only && hwnd_ok(self.viewport) {
            if let Some(mut r) = VkViewport::try_create(self.viewport.0 as isize, w, h) {
                r.set_shading(vk_shading(self.shading));
                r.set_lighting(self.lighting);
                r.set_show_grid(self.show_grid);
                r.set_mesh_ref(self.mesh.as_ref());
                unsafe {
                    let _ = ShowWindow(self.viewport, SW_SHOW);
                    if hwnd_ok(self.hud) {
                        let _ = SetWindowPos(
                            self.hud,
                            HWND_TOP,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOACTIVATE
                                | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE
                                | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE,
                        );
                    }
                    if hwnd_ok(self.toolbar) {
                        let _ = SetWindowPos(
                            self.toolbar,
                            HWND_TOP,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOACTIVATE
                                | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE
                                | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE,
                        );
                    }
                }
                log::write("swapchain preview GPU ready");
                self.vk = Some(r);
                self.gpu_error = None;
                return;
            }
            log::write("swapchain preview failed; falling back to blit");
            self.blit_only = true;
            unsafe {
                let _ = ShowWindow(
                    self.viewport,
                    windows::Win32::UI::WindowsAndMessaging::SW_HIDE,
                );
            }
        }
        match OffscreenRenderer::new() {
            Ok(mut r) => {
                r.set_shading(vk_shading(self.shading));
                r.set_lighting(self.lighting);
                r.set_show_grid(self.show_grid);
                if let Err(ex) = r.set_mesh_ref(self.mesh.as_ref()) {
                    log::write(&format!("mesh upload failed: {ex}"));
                    self.gpu_error = Some(ex);
                }
                log::write("offscreen preview GPU ready");
                self.renderer = Some(r);
            }
            Err(ex) => {
                log::write(&format!("offscreen GPU init failed: {ex}"));
                self.gpu_error = Some(ex);
            }
        }
    }

    pub fn set_shading(&mut self, mode: ShadingMode) {
        self.shading = mode;
        settings::set_shading(mode);
        if let Some(r) = &mut self.vk {
            r.set_shading(vk_shading(mode));
        }
        if let Some(r) = &mut self.renderer {
            r.set_shading(vk_shading(mode));
        }
        for btn in &self.buttons {
            unsafe {
                let _ = InvalidateRect(*btn, None, true);
            }
        }
        self.schedule_present();
    }

    fn process_webview_messages(&mut self) {
        let Some(webview) = &mut self.webview else {
            return;
        };
        let messages = webview.drain_messages();
        for message in messages {
            let Some(parsed) = parse_web_message(&message) else {
                continue;
            };
            match parsed {
                PreviewMessage::Boot => {
                    self.metrics.boot = true;
                }
                PreviewMessage::Ready => {
                    if let Some(webview) = &mut self.webview {
                        webview.mark_page_ready();
                    }
                    if !self.metrics.ready {
                        self.metrics.ready = true;
                        self.metrics.ready_ms = self.load_started.map(|t| t.elapsed().as_millis());
                        log::write(&format!(
                            "Explorer WebView2 preview page ready in {} ms",
                            self.metrics.ready_ms.unwrap_or(0)
                        ));
                    }
                    self.post_mesh_stats();
                }
                PreviewMessage::Ui { category } => {
                    if category.as_deref() == Some("warmup") {
                        continue;
                    }
                    if !self.metrics.ui {
                        self.metrics.ui = true;
                        self.metrics.ui_ms = self.load_started.map(|t| t.elapsed().as_millis());
                        self.ui_ready.store(true, Ordering::SeqCst);
                        log::write(&format!(
                            "Explorer preview UI ready in {} ms",
                            self.metrics.ui_ms.unwrap_or(0)
                        ));
                    }
                    self.post_mesh_stats();
                }
                PreviewMessage::Load => {}
                PreviewMessage::Error(msg) => {
                    log::write(&format!("Explorer preview frontend error: {msg}"));
                    self.last_preview_error = Some(msg);
                }
                PreviewMessage::Shading(mode) => {
                    log::write("Explorer WebView2 3D command: shading");
                    self.set_shading(mode);
                }
                PreviewMessage::Lighting(preset) => {
                    log::write("Explorer WebView2 3D command: lighting");
                    self.lighting = preset;
                    if let Some(renderer) = &mut self.vk {
                        renderer.set_lighting(self.lighting);
                    }
                    if let Some(renderer) = &mut self.renderer {
                        renderer.set_lighting(self.lighting);
                    }
                    self.schedule_present();
                }
                PreviewMessage::Grid(show) => {
                    log::write("Explorer WebView2 3D command: grid");
                    self.show_grid = show;
                    if let Some(renderer) = &mut self.vk {
                        renderer.set_show_grid(show);
                    }
                    if let Some(renderer) = &mut self.renderer {
                        renderer.set_show_grid(show);
                    }
                    self.schedule_present();
                }
                PreviewMessage::AutoRotate(value) => {
                    log::write("Explorer WebView2 3D command: autoRotate");
                    self.auto_rotate = value;
                    self.schedule_present();
                }
                PreviewMessage::Orbit { x, y } => {
                    self.cam.orbit(x, y);
                    self.schedule_present();
                }
                PreviewMessage::Pan { x, y } => {
                    self.cam.pan(x, y);
                    self.schedule_present();
                }
                PreviewMessage::Zoom(delta) => {
                    self.cam.apply_zoom(delta);
                    self.schedule_present();
                }
                PreviewMessage::ResetCamera => {
                    log::write("Explorer WebView2 3D command: resetCamera");
                    self.cam.reset();
                    self.schedule_present();
                }
            }
        }
    }

    pub fn host_hwnd(&self) -> HWND {
        self.host
    }

    pub fn dispose_renderer(&mut self) {
        self.vk = None;
        self.renderer = None;
    }

    pub fn destroy(&mut self) {
        self.dispose_renderer();
        if hwnd_ok(self.host) {
            clear_pending_for(self.host.0 as isize);
        }
        if let Some(webview) = self.webview.take() {
            webview.park();
        }
        self.webview_pending = false;
        if hwnd_ok(self.host) {
            unsafe {
                let _ = KillTimer(self.host, TIMER_PRESENT);
            }
        }
        if hwnd_ok(self.host) {
            let host = self.host;
            self.host = HWND::default();
            unsafe {
                SetWindowLongPtrW(host, GWLP_USERDATA, 0);
                let _ = DestroyWindow(host);
            }
        }
        unsafe {
            if !self.font.is_invalid() {
                let _ = DeleteObject(self.font);
                self.font = HFONT::default();
            }
            if !self.font_bold.is_invalid() {
                let _ = DeleteObject(self.font_bold);
                self.font_bold = HFONT::default();
            }
        }
    }
}

impl Drop for PreviewUi {
    fn drop(&mut self) {
        self.destroy();
    }
}

fn from_userdata(hwnd: HWND) -> *mut PreviewUi {
    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PreviewUi }
}

unsafe extern "system" fn host_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return LRESULT(0);
    }
    let ui = from_userdata(hwnd);
    match msg {
        WM_SIZE => {
            if !ui.is_null() {
                (*ui).layout();
                (*ui).schedule_present();
            }
            LRESULT(0)
        }
        WM_PRESENT => {
            if !ui.is_null() {
                (*ui).force_present();
            }
            LRESULT(0)
        }
        WM_WEBVIEW_READY => {
            if !ui.is_null() {
                (*ui).take_ready_webview();
            }
            LRESULT(0)
        }
        WM_WEBVIEW_FAILED => {
            if !ui.is_null() {
                (*ui).handle_webview_failed();
            }
            LRESULT(0)
        }
        WM_WEBVIEW_MESSAGE => {
            if !ui.is_null() {
                (*ui).process_webview_messages();
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if !ui.is_null() {
                if (*ui).webview_pending {
                    (*ui).take_ready_webview();
                }
                (*ui).process_webview_messages();
                (*ui).force_present();
                let sized = (*ui)
                    .frame
                    .as_ref()
                    .map(|(w, h, _)| *w >= 64 && *h >= 64)
                    .unwrap_or(false);
                let mesh_ok = (*ui)
                    .mesh
                    .as_ref()
                    .map(|m| m.has_geometry())
                    .unwrap_or(false);
                if (sized || mesh_ok) && (*ui).webview.is_none() {
                    let _ = KillTimer(hwnd, TIMER_PRESENT);
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            paint_host(hwnd, ui);
            LRESULT(0)
        }
        WM_PRINTCLIENT => {
            paint_host_dc(hwnd, HDC(wparam.0 as *mut _), ui);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_LBUTTONDOWN => {
            let y = hiword(lparam);
            if y >= TOOLBAR_H {
                let _ = SetFocus(hwnd);
                if !ui.is_null() {
                    (*ui).dragging = true;
                    (*ui).last_x = loword(lparam);
                    (*ui).last_y = y;
                    let _ = SetCapture(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            let y = hiword(lparam);
            if y >= TOOLBAR_H {
                let _ = SetFocus(hwnd);
                if !ui.is_null() {
                    (*ui).panning = true;
                    (*ui).last_x = loword(lparam);
                    (*ui).last_y = y;
                    let _ = SetCapture(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if !ui.is_null() && ((*ui).dragging || (*ui).panning) {
                let x = loword(lparam);
                let y = hiword(lparam);
                let dx = x - (*ui).last_x;
                let dy = y - (*ui).last_y;
                if dx != 0 || dy != 0 {
                    (*ui).last_x = x;
                    (*ui).last_y = y;
                    if (*ui).panning {
                        (*ui).cam.pan(dx as f32, dy as f32);
                    } else {
                        (*ui).cam.orbit(dx as f32, dy as f32);
                    }
                    (*ui).schedule_present();
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if !ui.is_null() {
                (*ui).dragging = false;
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                (*ui).schedule_present();
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            if !ui.is_null() {
                (*ui).panning = false;
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                (*ui).schedule_present();
            }
            LRESULT(0)
        }
        WM_CONTEXTMENU => LRESULT(0),
        WM_MOUSEWHEEL => {
            if !ui.is_null() {
                let delta = ((wparam.0 >> 16) as i16) as i32;
                (*ui).cam.apply_zoom(delta);
                (*ui).schedule_present();
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn bar_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return LRESULT(0);
    }
    match msg {
        WM_ERASEBKGND => {
            fill_hwnd(hwnd, wparam, TOOLBAR_BG);
            LRESULT(1)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            fill_dc(hwnd, hdc, TOOLBAR_BG);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn btn_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return LRESULT(0);
    }
    let ui = from_userdata(hwnd);
    let id = GetWindowLongPtrW(hwnd, GWLP_ID) as i32 - 1;
    match msg {
        WM_PAINT => {
            paint_button(hwnd, ui, id);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEMOVE => {
            if !ui.is_null() && id >= 0 && id < 4 {
                if !(*ui).btn_hover[id as usize] {
                    (*ui).btn_hover[id as usize] = true;
                    let _ = InvalidateRect(hwnd, None, true);
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if !ui.is_null() && id >= 0 && id < 4 {
                (*ui).btn_hover[id as usize] = false;
                let _ = InvalidateRect(hwnd, None, true);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if !ui.is_null() {
                let mode = match id {
                    0 => ShadingMode::Shaded,
                    1 => ShadingMode::Wireframe,
                    2 => ShadingMode::Normals,
                    3 => ShadingMode::Clay,
                    _ => ShadingMode::Shaded,
                };
                (*ui).set_shading(mode);
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let _ = SetCursor(LoadCursorW(None, IDC_HAND).unwrap_or_default());
            LRESULT(1)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn paint_button(hwnd: HWND, ui: *mut PreviewUi, id: i32) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let selected = if ui.is_null() {
        false
    } else {
        let mode = (*ui).shading;
        match id {
            0 => mode == ShadingMode::Shaded,
            1 => mode == ShadingMode::Wireframe,
            2 => mode == ShadingMode::Normals,
            3 => mode == ShadingMode::Clay,
            _ => false,
        }
    };
    let hover = !ui.is_null() && id >= 0 && id < 4 && (*ui).btn_hover[id as usize];
    let bg = if selected {
        ACCENT
    } else if hover {
        HOVER
    } else {
        TOOLBAR_BG
    };
    let brush = CreateSolidBrush(bg);
    FillRect(hdc, &rc, brush);
    let _ = DeleteObject(brush);
    SetBkMode(hdc, TRANSPARENT);
    SetTextColor(
        hdc,
        if selected {
            COLORREF(0x00FFFFFF)
        } else {
            TEXT_MUTED
        },
    );
    if !ui.is_null() && !(*ui).font.is_invalid() {
        SelectObject(hdc, (*ui).font);
    }
    let labels = ["Shaded", "Wire", "Normals", "Clay"];
    if let Some(label) = labels.get(id as usize) {
        let mut wide: Vec<u16> = label.encode_utf16().collect();
        DrawTextW(
            hdc,
            &mut wide,
            &mut rc,
            DT_CENTER | DT_VCENTER | windows::Win32::Graphics::Gdi::DT_SINGLELINE,
        );
    }
    let _ = EndPaint(hwnd, &ps);
}

unsafe extern "system" fn overlay_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return LRESULT(0);
    }
    let ui = from_userdata(hwnd);
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let _ = SetFocus(hwnd);
            if !ui.is_null() {
                (*ui).dragging = true;
                (*ui).last_x = loword(lparam);
                (*ui).last_y = hiword(lparam);
                let _ = SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            let _ = SetFocus(hwnd);
            if !ui.is_null() {
                (*ui).panning = true;
                (*ui).last_x = loword(lparam);
                (*ui).last_y = hiword(lparam);
                let _ = SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if !ui.is_null() && ((*ui).dragging || (*ui).panning) {
                let x = loword(lparam);
                let y = hiword(lparam);
                let dx = x - (*ui).last_x;
                let dy = y - (*ui).last_y;
                if dx != 0 || dy != 0 {
                    (*ui).last_x = x;
                    (*ui).last_y = y;
                    if (*ui).panning {
                        (*ui).cam.pan(dx as f32, dy as f32);
                    } else {
                        (*ui).cam.orbit(dx as f32, dy as f32);
                    }
                    (*ui).schedule_present();
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if !ui.is_null() {
                (*ui).dragging = false;
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                (*ui).schedule_present();
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            if !ui.is_null() {
                (*ui).panning = false;
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                (*ui).schedule_present();
            }
            LRESULT(0)
        }
        WM_CONTEXTMENU => LRESULT(0),
        WM_MOUSEWHEEL => {
            if !ui.is_null() {
                let delta = ((wparam.0 >> 16) as i16) as i32;
                (*ui).cam.apply_zoom(delta);
                (*ui).schedule_present();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn view_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return LRESULT(0);
    }
    let ui = from_userdata(hwnd);
    match msg {
        WM_PRESENT => {
            if !ui.is_null() {
                (*ui).force_present();
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if !ui.is_null() {
                (*ui).force_present();
                let sized = (*ui)
                    .frame
                    .as_ref()
                    .map(|(w, h, _)| *w >= 64 && *h >= 64)
                    .unwrap_or(false);
                if sized || (*ui).renderer.is_none() {
                    let _ = KillTimer(hwnd, TIMER_PRESENT);
                }
            }
            LRESULT(0)
        }
        WM_SIZE => {
            if !ui.is_null() {
                (*ui).present_now();
            }
            LRESULT(0)
        }
        WM_PAINT => {
            if !ui.is_null() && (*ui).vk.is_some() {
                let mut ps = PAINTSTRUCT::default();
                let _ = BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
                (*ui).schedule_present();
            } else {
                paint_viewport(hwnd, ui);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => {
            if ui.is_null() || ((*ui).vk.is_none() && (*ui).frame.is_none()) {
                fill_hwnd(hwnd, wparam, BG);
            }
            LRESULT(1)
        }
        WM_LBUTTONDOWN => {
            let _ = SetFocus(hwnd);
            if !ui.is_null() {
                (*ui).dragging = true;
                (*ui).last_x = loword(lparam);
                (*ui).last_y = hiword(lparam);
                let _ = SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            let _ = SetFocus(hwnd);
            if !ui.is_null() {
                (*ui).panning = true;
                (*ui).last_x = loword(lparam);
                (*ui).last_y = hiword(lparam);
                let _ = SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if !ui.is_null() && ((*ui).dragging || (*ui).panning) {
                let x = loword(lparam);
                let y = hiword(lparam);
                let dx = x - (*ui).last_x;
                let dy = y - (*ui).last_y;
                if dx != 0 || dy != 0 {
                    (*ui).last_x = x;
                    (*ui).last_y = y;
                    if (*ui).panning {
                        (*ui).cam.pan(dx as f32, dy as f32);
                    } else {
                        (*ui).cam.orbit(dx as f32, dy as f32);
                    }
                    (*ui).schedule_present();
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if !ui.is_null() {
                (*ui).dragging = false;
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                (*ui).schedule_present();
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            if !ui.is_null() {
                (*ui).panning = false;
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                (*ui).schedule_present();
            }
            LRESULT(0)
        }
        WM_CONTEXTMENU => LRESULT(0),
        WM_MOUSEWHEEL => {
            if !ui.is_null() {
                let delta = ((wparam.0 >> 16) as i16) as i32;
                (*ui).cam.apply_zoom(delta);
                (*ui).schedule_present();
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            if !ui.is_null() {
                (*ui).dispose_renderer();
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn paint_host(hwnd: HWND, ui: *mut PreviewUi) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    paint_host_dc(hwnd, hdc, ui);
    let _ = EndPaint(hwnd, &ps);
}

unsafe fn paint_host_dc(hwnd: HWND, hdc: HDC, ui: *mut PreviewUi) {
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let scene = RECT {
        left: 0,
        top: TOOLBAR_H,
        right: rc.right,
        bottom: rc.bottom,
    };
    if ui.is_null() {
        let brush = CreateSolidBrush(BG);
        FillRect(hdc, &scene, brush);
        let _ = DeleteObject(brush);
        return;
    }
    let sw = (scene.right - scene.left).max(0);
    let sh = (scene.bottom - scene.top).max(0);
    let mut drew = false;
    if let Some((fw, fh, pixels)) = (*ui).frame.as_ref() {
        drew = blit_bgra(hdc, pixels, *fw, *fh, scene.left, scene.top, sw, sh);
    }
    if !drew {
        let brush = CreateSolidBrush(BG);
        FillRect(hdc, &scene, brush);
        let _ = DeleteObject(brush);
        drew = paint_mesh_gdi(hdc, ui, scene);
    }
    if !drew {
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, TEXT_MUTED);
        if !(*ui).font.is_invalid() {
            SelectObject(hdc, (*ui).font);
        }
        let label = (*ui)
            .mesh
            .as_ref()
            .map(|m| m.label.clone())
            .unwrap_or_default();
        let error = (*ui)
            .gpu_error
            .clone()
            .or_else(|| (*ui).mesh.as_ref().and_then(|m| m.error.clone()))
            .unwrap_or_else(|| "GPU preview unavailable".into());
        let body = if label.is_empty() {
            error
        } else {
            format!("{label}\r\n{error}")
        };
        let mut wide: Vec<u16> = body.encode_utf16().collect();
        let mut text_rc = scene;
        DrawTextW(
            hdc,
            &mut wide,
            &mut text_rc,
            DT_CENTER | DT_VCENTER | DT_WORDBREAK,
        );
    }
}

unsafe fn paint_mesh_gdi(hdc: HDC, ui: *mut PreviewUi, scene: RECT) -> bool {
    let Some(mesh) = (*ui).mesh.as_ref() else {
        return false;
    };
    if !mesh.has_geometry() {
        return false;
    }
    let w = (scene.right - scene.left).max(1);
    let h = (scene.bottom - scene.top).max(1);
    let aspect = w as f32 / h as f32;
    let (wvp, _) = camera_matrices((*ui).cam, mesh.radius, aspect);
    let verts: Vec<[f32; 3]> = if !mesh.gpu_vertices.is_empty() {
        mesh.gpu_vertices.iter().map(|v| v.pos).collect()
    } else {
        mesh.positions
            .chunks_exact(3)
            .map(|c| {
                [
                    c[0] - mesh.center_x,
                    c[1] - mesh.center_y,
                    c[2] - mesh.center_z,
                ]
            })
            .collect()
    };
    if verts.is_empty() {
        return false;
    }
    let idx: Vec<u32> = if !mesh.gpu_indices.is_empty() {
        mesh.gpu_indices.clone()
    } else if !mesh.indices.is_empty() {
        mesh.indices.iter().map(|i| *i as u32).collect()
    } else {
        (0..verts.len() as u32).collect()
    };
    let pen = CreatePen(PS_SOLID, 1, ACCENT);
    let old = SelectObject(hdc, pen);
    let mut drawn = 0u32;
    const MAX_EDGES: u32 = 12_000;
    let mut i = 0usize;
    while i + 2 < idx.len() && drawn < MAX_EDGES {
        let a = idx[i] as usize;
        let b = idx[i + 1] as usize;
        let c = idx[i + 2] as usize;
        i += 3;
        if a >= verts.len() || b >= verts.len() || c >= verts.len() {
            continue;
        }
        let Some(pa) = project_gdi(&wvp.m, verts[a], w, h, scene.left, scene.top) else {
            continue;
        };
        let Some(pb) = project_gdi(&wvp.m, verts[b], w, h, scene.left, scene.top) else {
            continue;
        };
        let Some(pc) = project_gdi(&wvp.m, verts[c], w, h, scene.left, scene.top) else {
            continue;
        };
        let _ = MoveToEx(hdc, pa.0, pa.1, None);
        let _ = LineTo(hdc, pb.0, pb.1);
        let _ = LineTo(hdc, pc.0, pc.1);
        let _ = LineTo(hdc, pa.0, pa.1);
        drawn += 3;
    }
    SelectObject(hdc, old);
    let _ = DeleteObject(pen);
    drawn > 0
}

fn project_gdi(m: &[f32; 16], p: [f32; 3], w: i32, h: i32, ox: i32, oy: i32) -> Option<(i32, i32)> {
    let x = p[0];
    let y = p[1];
    let z = p[2];
    let clip_x = m[0] * x + m[4] * y + m[8] * z + m[12];
    let clip_y = m[1] * x + m[5] * y + m[9] * z + m[13];
    let clip_w = m[3] * x + m[7] * y + m[11] * z + m[15];
    if clip_w.abs() < 1e-5 {
        return None;
    }
    let ndc_x = clip_x / clip_w;
    let ndc_y = clip_y / clip_w;
    if !ndc_x.is_finite() || !ndc_y.is_finite() {
        return None;
    }
    let sx = ox as f32 + (ndc_x * 0.5 + 0.5) * w as f32;
    let sy = oy as f32 + (1.0 - (ndc_y * 0.5 + 0.5)) * h as f32;
    Some((sx as i32, sy as i32))
}

unsafe fn paint_viewport(hwnd: HWND, ui: *mut PreviewUi) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let cw = rc.right - rc.left;
    let ch = rc.bottom - rc.top;
    let blitted = if !ui.is_null() {
        if let Some((w, h, pixels)) = (*ui).frame.as_ref() {
            blit_bgra(hdc, pixels, *w, *h, 0, 0, cw, ch)
        } else {
            false
        }
    } else {
        false
    };
    if !blitted && !ui.is_null() {
        if let Some(text) = (*ui).text_content.as_ref() {
            fill_dc(hwnd, hdc, BG);
            SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, TEXT_MAIN);
            if !(*ui).font_bold.is_invalid() {
                SelectObject(hdc, (*ui).font_bold);
            }
            let mut wide: Vec<u16> = text.encode_utf16().collect();
            let _ = DrawTextW(hdc, &mut wide, &mut rc, DT_LEFT | DT_TOP | DT_WORDBREAK);
            let _ = EndPaint(hwnd, &ps);
            return;
        }
    }
    if !blitted {
        fill_dc(hwnd, hdc, BG);
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, TEXT_MUTED);
        let label = if ui.is_null() {
            String::new()
        } else {
            (*ui)
                .mesh
                .as_ref()
                .map(|m| m.label.clone())
                .unwrap_or_default()
        };
        let error = if ui.is_null() {
            "GPU preview unavailable".to_string()
        } else if let Some(err) = (*ui).gpu_error.as_ref() {
            err.clone()
        } else {
            (*ui)
                .mesh
                .as_ref()
                .and_then(|m| m.error.clone())
                .unwrap_or_else(|| "GPU preview unavailable".into())
        };
        let show_text = ui.is_null()
            || (*ui).renderer.is_none()
            || (*ui)
                .mesh
                .as_ref()
                .map(|m| !m.has_geometry())
                .unwrap_or(true);
        if show_text {
            let body = if label.is_empty() {
                error
            } else {
                format!("{label}\r\n{error}")
            };
            let mut wide: Vec<u16> = body.encode_utf16().collect();
            DrawTextW(
                hdc,
                &mut wide,
                &mut rc,
                DT_CENTER | DT_VCENTER | DT_WORDBREAK,
            );
        }
    }
    let _ = EndPaint(hwnd, &ps);
}

fn is_text_extension(ext: &str) -> bool {
    matches!(
        ext,
        "txt"
            | "md"
            | "json"
            | "yaml"
            | "yml"
            | "xml"
            | "csv"
            | "tsv"
            | "js"
            | "ts"
            | "tsx"
            | "jsx"
            | "py"
            | "c"
            | "cpp"
            | "h"
            | "hpp"
            | "cs"
            | "rs"
            | "go"
            | "html"
            | "css"
            | "scss"
            | "glsl"
            | "hlsl"
            | "shader"
            | "env"
            | "ini"
            | "toml"
            | "log"
            | "sql"
            | "bat"
            | "sh"
            | "ps1"
    )
}

fn is_image_extension(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "jpe" | "jfif" | "webp" | "bmp" | "tga"
    )
}

fn is_video_extension(ext: &str) -> bool {
    matches!(
        ext,
        "mp4" | "webm" | "mov" | "mkv" | "avi" | "wmv" | "m4v" | "flv" | "ogv"
    )
}

fn is_model_extension(ext: &str) -> bool {
    matches!(ext, "glb" | "gltf" | "obj" | "fbx" | "usdz" | "ply" | "stl")
}

fn is_audio_extension(ext: &str) -> bool {
    matches!(
        ext,
        "mp3"
            | "wav"
            | "wave"
            | "ogg"
            | "oga"
            | "opus"
            | "flac"
            | "aac"
            | "m4a"
            | "aiff"
            | "aif"
            | "wma"
    )
}

fn read_file_prefix(path: &str, max_bytes: usize) -> Vec<u8> {
    use std::io::Read;
    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let mut buf = Vec::with_capacity(max_bytes.min(64 * 1024));
    let _ = file.take(max_bytes as u64).read_to_end(&mut buf);
    buf
}

fn decode_text(data: &[u8]) -> String {
    if data.len() >= 2 && data[0] == 0xff && data[1] == 0xfe {
        let units: Vec<u16> = data[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if data.len() >= 2 && data[0] == 0xfe && data[1] == 0xff {
        let units: Vec<u16> = data[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    let text = String::from_utf8_lossy(data).into_owned();
    if text.len() > 120_000 {
        format!(
            "{}\r\n\r\n[Preview truncated]",
            &text[..text.floor_char_boundary(120_000)]
        )
    } else {
        text
    }
}

unsafe fn blit_bgra(
    hdc: HDC,
    pixels: &[u8],
    src_w: i32,
    src_h: i32,
    dst_x: i32,
    dst_y: i32,
    dst_w: i32,
    dst_h: i32,
) -> bool {
    if src_w <= 0 || src_h <= 0 || dst_w <= 0 || dst_h <= 0 {
        return false;
    }
    if pixels.len() < (src_w * src_h * 4) as usize {
        return false;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: src_w,
            biHeight: -src_h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: (src_w * src_h * 4) as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    StretchDIBits(
        hdc,
        dst_x,
        dst_y,
        dst_w,
        dst_h,
        0,
        0,
        src_w,
        src_h,
        Some(pixels.as_ptr() as *const _),
        &info,
        DIB_RGB_COLORS,
        SRCCOPY,
    ) != 0
}

unsafe extern "system" fn hud_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return LRESULT(0);
    }
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint_hud(hwnd, from_userdata(hwnd));
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn paint_hud(hwnd: HWND, ui: *mut PreviewUi) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let brush = CreateSolidBrush(HUD_BG);
    FillRect(hdc, &rc, brush);
    let _ = DeleteObject(brush);
    let pen = CreatePen(PS_SOLID, 1, BORDER);
    let old_pen = SelectObject(hdc, pen);
    let null_brush = GetStockObject(NULL_BRUSH);
    let old_brush = SelectObject(hdc, null_brush);
    let _ = Rectangle(hdc, 0, 0, rc.right, rc.bottom);
    SelectObject(hdc, old_pen);
    SelectObject(hdc, old_brush);
    let _ = DeleteObject(pen);
    if ui.is_null() {
        let _ = EndPaint(hwnd, &ps);
        return;
    }
    let Some(mesh) = (*ui).mesh.as_ref() else {
        let _ = EndPaint(hwnd, &ps);
        return;
    };
    if !mesh.has_geometry() {
        let _ = EndPaint(hwnd, &ps);
        return;
    }
    SetBkMode(hdc, TRANSPARENT);
    let mut y = 8i32;
    y = draw_hud_row(hdc, ui, y, "Triangles", &fmt_int(mesh.triangle_count()));
    y = draw_hud_row(hdc, ui, y, "Vertices", &fmt_int(mesh.vertex_count()));
    y = draw_hud_row(
        hdc,
        ui,
        y,
        "Meshes",
        &fmt_int(1usize.max(mesh.mesh_count.max(0) as usize)),
    );
    let bounds = format!(
        "{:.2} × {:.2} × {:.2}",
        mesh.bounds_x(),
        mesh.bounds_y(),
        mesh.bounds_z()
    );
    draw_hud_row(hdc, ui, y, "Bounds (XYZ)", &bounds);
    let _ = EndPaint(hwnd, &ps);
}

unsafe fn draw_hud_row(hdc: HDC, ui: *mut PreviewUi, y: i32, label: &str, value: &str) -> i32 {
    if !ui.is_null() && !(*ui).font.is_invalid() {
        SelectObject(hdc, (*ui).font);
    }
    SetTextColor(hdc, TEXT_DIM);
    let mut lab: Vec<u16> = label.encode_utf16().collect();
    lab.push(0);
    let _ = TextOutW(hdc, 10, y, &lab[..lab.len() - 1]);
    let mut sz = windows::Win32::Foundation::SIZE::default();
    let _ = GetTextExtentPoint32W(hdc, &lab[..lab.len() - 1], &mut sz);
    if !ui.is_null() && !(*ui).font_bold.is_invalid() {
        SelectObject(hdc, (*ui).font_bold);
    }
    SetTextColor(hdc, TEXT_MAIN);
    let mut val: Vec<u16> = value.encode_utf16().collect();
    val.push(0);
    let _ = TextOutW(hdc, 10 + sz.cx + 8, y - 1, &val[..val.len() - 1]);
    y + 19
}

fn fmt_int(n: usize) -> String {
    let s = n.to_string();
    let chars: Vec<char> = s.chars().collect();
    let mut buf = String::new();
    for (i, c) in chars.iter().enumerate() {
        if i > 0 && (chars.len() - i) % 3 == 0 {
            buf.push(',');
        }
        buf.push(*c);
    }
    buf
}

fn measure_button_width(text: PCWSTR) -> i32 {
    unsafe {
        let hdc = windows::Win32::Graphics::Gdi::GetDC(HWND::default());
        let mut sz = windows::Win32::Foundation::SIZE::default();
        let slice = pcwstr_slice(text);
        let _ = GetTextExtentPoint32W(hdc, slice, &mut sz);
        let _ = windows::Win32::Graphics::Gdi::ReleaseDC(HWND::default(), hdc);
        sz.cx.max(32)
    }
}

fn pcwstr_slice(p: PCWSTR) -> &'static [u16] {
    unsafe {
        let mut len = 0usize;
        while *p.0.add(len) != 0 {
            len += 1;
        }
        std::slice::from_raw_parts(p.0, len)
    }
}

unsafe fn fill_hwnd(hwnd: HWND, wparam: WPARAM, color: COLORREF) {
    let hdc = HDC(wparam.0 as *mut _);
    fill_dc(hwnd, hdc, color);
}

unsafe fn fill_dc(hwnd: HWND, hdc: HDC, color: COLORREF) {
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let brush = CreateSolidBrush(color);
    FillRect(hdc, &rc, brush);
    let _ = DeleteObject(brush);
}

fn loword(lp: LPARAM) -> i32 {
    (lp.0 as i16) as i32
}
fn hiword(lp: LPARAM) -> i32 {
    ((lp.0 >> 16) as i16) as i32
}

fn register_classes() {
    CLASSES.get_or_init(|| {
        let inst = dll_instance();
        unsafe {
            let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
            let regs = [
                (
                    HOST_CLASS,
                    host_proc as *const () as usize,
                    CS_HREDRAW | CS_VREDRAW,
                ),
                (
                    VIEW_CLASS,
                    view_proc as *const () as usize,
                    CS_OWNDC | CS_HREDRAW | CS_VREDRAW,
                ),
                (
                    OVERLAY_CLASS,
                    overlay_proc as *const () as usize,
                    CS_HREDRAW | CS_VREDRAW,
                ),
                (
                    BAR_CLASS,
                    bar_proc as *const () as usize,
                    CS_HREDRAW | CS_VREDRAW,
                ),
                (
                    HUD_CLASS,
                    hud_proc as *const () as usize,
                    CS_HREDRAW | CS_VREDRAW,
                ),
                (
                    BTN_CLASS,
                    btn_proc as *const () as usize,
                    CS_HREDRAW | CS_VREDRAW,
                ),
                (
                    MARSHAL_CLASS,
                    marshal_proc as *const () as usize,
                    windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
                ),
            ];
            for (name, proc, style) in regs {
                let wc = WNDCLASSEXW {
                    cbSize: mem::size_of::<WNDCLASSEXW>() as u32,
                    style,
                    lpfnWndProc: Some(mem::transmute(proc)),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: inst,
                    hIcon: Default::default(),
                    hCursor: cursor,
                    hbrBackground: HBRUSH::default(),
                    lpszMenuName: PCWSTR::null(),
                    lpszClassName: name,
                    hIconSm: Default::default(),
                };
                let _ = RegisterClassExW(&wc);
            }
        }
    });
}

unsafe extern "system" fn marshal_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_RUN {
        let thunk: unsafe fn(*mut u8) = mem::transmute(lparam.0);
        thunk(wparam.0 as *mut u8);
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub fn create_marshal_window() -> HWND {
    register_classes();
    let inst = dll_instance();
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            MARSHAL_CLASS,
            w!(""),
            windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            HMENU::default(),
            inst,
            None,
        )
        .unwrap_or_default()
    }
}

pub fn destroy_hwnd(h: HWND) {
    if hwnd_ok(h) {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

pub fn run_on_window<F: FnOnce()>(hwnd: HWND, thread_id: u32, f: F) {
    unsafe {
        if windows::Win32::System::Threading::GetCurrentThreadId() == thread_id || !hwnd_ok(hwnd) {
            f();
            return;
        }
        let mut slot = Some(f);
        unsafe fn thunk<F: FnOnce()>(p: *mut u8) {
            let slot = p as *mut Option<F>;
            if let Some(func) = (*slot).take() {
                func();
            }
        }
        let _ = SendMessageW(
            hwnd,
            WM_RUN,
            WPARAM(&mut slot as *mut Option<F> as usize),
            LPARAM(thunk::<F> as *const () as isize),
        );
    }
}

pub fn get_focus_hwnd() -> HWND {
    unsafe { GetFocus() }
}

pub fn set_focus_hwnd(h: HWND) {
    if hwnd_ok(h) {
        let _ = unsafe { SetFocus(h) };
    }
}

pub fn hwnd_valid(h: HWND) -> bool {
    hwnd_ok(h)
}
