//! WebView2 host used by Explorer previews.
//!
//! Explorer loads a dedicated React shell. The selected file is exposed through
//! a WebView2 virtual host mapping so media elements and document fetches work
//! normally. The environment and controller are process-wide: Unload parks the
//! controller instead of tearing Edge down, so later previews are a reparent +
//! postMessage rather than a 1–2s browser spawn.

use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{mpsc, Arc};

use webview2_com::{
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, ExecuteScriptCompletedHandler,
    Microsoft::Web::WebView2::Win32::{
        CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2Controller,
        ICoreWebView2Controller2, ICoreWebView2Environment, ICoreWebView2EnvironmentOptions,
        ICoreWebView2Settings3, ICoreWebView2_3, COREWEBVIEW2_COLOR,
        COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW, COREWEBVIEW2_RELEASE_CHANNELS_STABLE,
    },
    WebMessageReceivedEventHandler,
};
use windows061::core::{Error, Interface, Result, PCWSTR, PWSTR};
use windows061::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows061::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::log;

const APP_HOST: &str = "nexus-preview.local";
const FILE_HOST: &str = "nexus-file.local";
pub const WM_WEBVIEW_MESSAGE: u32 = 0x8000 + 3;
pub const WM_WEBVIEW_READY: u32 = 0x8000 + 4;

const BROWSER_ARGS: &str = "\
--disable-features=Translate,msSmartScreenProtection,BackForwardCache,InterestFeedContentSuggestions,CalculateNativeWinOcclusion \
--disable-background-networking \
--disable-component-update \
--disable-sync \
--no-first-run \
--disable-default-apps \
--autoplay-policy=no-user-gesture-required \
--disable-hang-monitor \
--disable-popup-blocking \
--metrics-recording-only";

pub struct WebViewHost {
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
    messages: mpsc::Receiver<String>,
    message_token: i64,
    page_ready: bool,
    notify: Arc<AtomicIsize>,
    pending_notify: Arc<AtomicBool>,
}

struct PendingAttach {
    parent: isize,
    width: i32,
    height: i32,
    path: String,
    notify: isize,
}

thread_local! {
    static WEBVIEW_ENVIRONMENT: RefCell<Option<ICoreWebView2Environment>> = const { RefCell::new(None) };
    static PARKED: RefCell<Option<WebViewHost>> = const { RefCell::new(None) };
    static PENDING: RefCell<Option<PendingAttach>> = const { RefCell::new(None) };
    static CREATING: Cell<bool> = const { Cell::new(false) };
    static PARK_HWND: Cell<isize> = const { Cell::new(0) };
}

impl WebViewHost {
    pub fn create(parent: isize, width: i32, height: i32, file_path: &str) -> Result<Self> {
        unsafe {
            let _ = windows061::Win32::System::Com::CoInitializeEx(
                None,
                windows061::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
        }
        let environment = get_environment_blocking()?;
        let controller = create_controller_blocking(&environment, hwnd_from_isize(parent))?;
        let mut host = finish_controller(controller)?;
        unsafe {
            host.controller.SetBounds(RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            })?;
            host.controller.SetIsVisible(true)?;
        }
        host.set_transparent(is_model_path(file_path));
        let mapped_path =
            prepare_browser_asset(file_path).unwrap_or_else(|| PathBuf::from(file_path));
        host.map_app_root()?;
        host.map_file_root(&mapped_path)?;
        host.navigate_prepared(file_path, &mapped_path)?;
        Ok(host)
    }

    pub fn take_or_start(
        parent: isize,
        width: i32,
        height: i32,
        file_path: &str,
        notify: isize,
    ) -> Option<Self> {
        set_ready_notify(notify);
        if let Some(mut host) = take_parked() {
            host.set_notify(notify);
            if host.reparent(parent, width, height).is_ok() {
                let _ = host.navigate(file_path);
                return Some(host);
            }
            drop(host);
        }
        start_create(parent, width, height, file_path, notify);
        None
    }

    pub fn take_ready() -> Option<Self> {
        take_parked()
    }

    pub fn park(self) {
        self.set_notify(0);
        unsafe {
            let _ = self.controller.SetIsVisible(false);
        }
        let park = parking_hwnd();
        let _ = self.reparent(park.0 as isize, 8, 8);
        let _ = self.set_visible(false);
        PARKED.with(|slot| {
            if let Some(old) = slot.replace(Some(self)) {
                drop(old);
            }
        });
    }

    pub fn set_bounds(&self, width: i32, height: i32) -> Result<()> {
        unsafe {
            self.controller.SetBounds(RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            })
        }
    }

    pub fn set_visible(&self, visible: bool) -> Result<()> {
        unsafe { self.controller.SetIsVisible(visible) }
    }

    pub fn reparent(&self, parent: isize, width: i32, height: i32) -> Result<()> {
        let parent = hwnd_from_isize(parent);
        unsafe {
            let _ = self.controller.SetIsVisible(false);
            self.controller.SetParentWindow(parent)?;
            self.controller.SetBounds(RECT {
                left: 0,
                top: 0,
                right: width.max(8),
                bottom: height.max(8),
            })?;
            self.controller.SetIsVisible(true)?;
        }
        Ok(())
    }

    pub fn navigate(&mut self, file_path: &str) -> Result<()> {
        self.set_transparent(is_model_path(file_path));
        let mapped_path =
            prepare_browser_asset(file_path).unwrap_or_else(|| PathBuf::from(file_path));
        self.map_app_root()?;
        self.map_file_root(&mapped_path)?;
        if self.page_ready {
            if self.post_preview_load(file_path, &mapped_path).is_ok() {
                return Ok(());
            }
            self.page_ready = false;
        }
        self.navigate_prepared(file_path, &mapped_path)
    }

    pub fn warmup_shell(&mut self) -> Result<()> {
        self.set_transparent(false);
        self.map_app_root()?;
        if let Some(url) = shell_url(true) {
            self.page_ready = false;
            let target_w = wide(&url);
            unsafe { self.webview.Navigate(PCWSTR(target_w.as_ptr())) }
        } else {
            Ok(())
        }
    }

    fn map_app_root(&self) -> Result<()> {
        let app_root = frontend_root();
        if !app_root.is_dir() {
            return Ok(());
        }
        let app_root_w = wide(&app_root.to_string_lossy());
        let app_host_w = wide(APP_HOST);
        unsafe {
            let v3: ICoreWebView2_3 = self.webview.cast()?;
            v3.SetVirtualHostNameToFolderMapping(
                PCWSTR(app_host_w.as_ptr()),
                PCWSTR(app_root_w.as_ptr()),
                COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
            )?;
        }
        Ok(())
    }

    fn map_file_root(&self, mapped_path: &Path) -> Result<()> {
        let file_parent = mapped_path.parent().unwrap_or_else(|| Path::new("."));
        let file_parent_w = wide(&file_parent.to_string_lossy());
        let file_host_w = wide(FILE_HOST);
        unsafe {
            let v3: ICoreWebView2_3 = self.webview.cast()?;
            v3.SetVirtualHostNameToFolderMapping(
                PCWSTR(file_host_w.as_ptr()),
                PCWSTR(file_parent_w.as_ptr()),
                COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
            )?;
        }
        Ok(())
    }

    fn navigate_prepared(&mut self, file_path: &str, mapped_path: &Path) -> Result<()> {
        self.page_ready = false;
        let file = mapped_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let query = format!(
            "explorer=1&fileHost={}&file={}&path={}&model={}",
            FILE_HOST,
            encode_query(file),
            encode_query(file_path),
            if is_model_path(file_path) { "1" } else { "0" }
        );
        let target = match shell_url(false) {
            Some(base) => {
                let join = if base.contains('?') { "&" } else { "?" };
                format!("{base}{join}{query}")
            }
            None => format!("https://{APP_HOST}/explorer.html?{query}"),
        };
        let target_w = wide(&target);
        unsafe { self.webview.Navigate(PCWSTR(target_w.as_ptr())) }
    }

    fn post_preview_load(&self, file_path: &str, mapped_path: &Path) -> Result<()> {
        let file = mapped_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let message = serde_json::json!({
            "type": "nexus-preview",
            "command": "load",
            "payload": {
                "fileHost": FILE_HOST,
                "file": file,
                "path": file_path,
                "model": is_model_path(file_path),
            },
        });
        self.post_json(&message)
    }

    pub fn post_json(&self, value: &serde_json::Value) -> Result<()> {
        let message = value.to_string();
        let message_w = wide(&message);
        unsafe {
            self.webview
                .PostWebMessageAsJson(PCWSTR(message_w.as_ptr()))
        }
    }

    pub fn execute_script(&self, javascript: &str) -> Result<()> {
        let script_w = wide(javascript);
        let handler = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
        unsafe {
            self.webview
                .ExecuteScript(PCWSTR(script_w.as_ptr()), &handler)
        }
    }

    pub fn drain_messages(&mut self) -> Vec<String> {
        self.pending_notify.store(false, Ordering::SeqCst);
        self.messages.try_iter().collect()
    }

    pub fn mark_page_ready(&mut self) {
        self.page_ready = true;
    }

    pub fn is_page_ready(&self) -> bool {
        self.page_ready
    }

    fn set_notify(&self, hwnd: isize) {
        self.notify.store(hwnd, Ordering::SeqCst);
    }

    fn set_transparent(&self, transparent: bool) {
        if let Ok(controller2) = self.controller.cast::<ICoreWebView2Controller2>() {
            let color = if transparent {
                COREWEBVIEW2_COLOR {
                    A: 0,
                    R: 0,
                    G: 0,
                    B: 0,
                }
            } else {
                COREWEBVIEW2_COLOR {
                    A: 255,
                    R: 9,
                    G: 13,
                    B: 22,
                }
            };
            unsafe {
                let _ = controller2.SetDefaultBackgroundColor(color);
            }
        }
    }
}

pub fn prewarm() {
    unsafe {
        let _ = windows061::Win32::System::Com::CoInitializeEx(
            None,
            windows061::Win32::System::Com::COINIT_APARTMENTTHREADED,
        );
    }
    if PARKED.with(|slot| slot.borrow().is_some()) || CREATING.get() {
        return;
    }
    CREATING.set(true);
    start_environment(|env| {
        let park = parking_hwnd();
        create_controller_async(env, park);
    });
}

fn start_create(parent: isize, width: i32, height: i32, path: &str, notify: isize) {
    PENDING.with(|slot| {
        *slot.borrow_mut() = Some(PendingAttach {
            parent,
            width,
            height,
            path: path.to_string(),
            notify,
        });
    });
    set_ready_notify(notify);
    if CREATING.get() {
        return;
    }
    CREATING.set(true);
    start_environment(|env| {
        let park = parking_hwnd();
        create_controller_async(env, park);
    });
}

fn start_environment(on_ready: impl FnOnce(ICoreWebView2Environment) + 'static) {
    if let Some(env) = WEBVIEW_ENVIRONMENT.with(|slot| slot.borrow().clone()) {
        CREATING.set(true);
        on_ready(env);
        return;
    }
    let started = std::time::Instant::now();
    let options = environment_options();
    let user_data_w = wide(&user_data_dir().to_string_lossy());
    let mut on_ready = Some(on_ready);
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |error_code, environment| {
            if error_code.is_err() {
                CREATING.set(false);
                log::write("Explorer WebView2 environment failed");
                return Ok(());
            }
            let Some(environment) = environment else {
                CREATING.set(false);
                return Ok(());
            };
            WEBVIEW_ENVIRONMENT.with(|slot| *slot.borrow_mut() = Some(environment.clone()));
            log::write(&format!(
                "Explorer WebView2 environment ready in {} ms",
                started.elapsed().as_millis()
            ));
            if let Some(cb) = on_ready.take() {
                cb(environment);
            }
            Ok(())
        },
    ));
    unsafe {
        if CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            PCWSTR(user_data_w.as_ptr()),
            &options,
            &handler,
        )
        .is_err()
        {
            CREATING.set(false);
            log::write("Explorer WebView2 environment create call failed");
        }
    }
}

fn create_controller_async(environment: ICoreWebView2Environment, parent: HWND) {
    let started = std::time::Instant::now();
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |error_code, controller| {
            CREATING.set(false);
            if error_code.is_err() {
                log::write("Explorer WebView2 controller failed");
                return Ok(());
            }
            let Some(controller) = controller else {
                return Ok(());
            };
            match finish_controller(controller) {
                Ok(mut host) => {
                    log::write(&format!(
                        "Explorer WebView2 controller ready in {} ms",
                        started.elapsed().as_millis()
                    ));
                    if let Some(pending) = PENDING.with(|slot| slot.borrow_mut().take()) {
                        host.set_notify(pending.notify);
                        let _ = host.reparent(pending.parent, pending.width, pending.height);
                        let _ = host.navigate(&pending.path);
                        notify_ready(pending.notify);
                    } else {
                        let _ = host.warmup_shell();
                    }
                    PARKED.with(|slot| *slot.borrow_mut() = Some(host));
                }
                Err(err) => {
                    log::write(&format!("Explorer WebView2 controller setup failed: {err}"))
                }
            }
            Ok(())
        },
    ));
    unsafe {
        if environment
            .CreateCoreWebView2Controller(parent, &handler)
            .is_err()
        {
            CREATING.set(false);
            log::write("Explorer WebView2 controller create call failed");
        }
    }
}

fn finish_controller(controller: ICoreWebView2Controller) -> Result<WebViewHost> {
    let webview = unsafe { controller.CoreWebView2()? };
    apply_settings(&webview);
    let notify = Arc::new(AtomicIsize::new(0));
    let pending_notify = Arc::new(AtomicBool::new(false));
    let (message_tx, message_rx) = mpsc::channel();
    let notify_cb = notify.clone();
    let pending_cb = pending_notify.clone();
    let message_handler = WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args {
            let mut message = PWSTR::null();
            if unsafe { args.TryGetWebMessageAsString(&mut message) }.is_ok() {
                let _ = message_tx.send(webview2_com::take_pwstr(message));
            } else {
                let mut json = PWSTR::null();
                if unsafe { args.WebMessageAsJson(&mut json) }.is_ok() {
                    let _ = message_tx.send(webview2_com::take_pwstr(json));
                }
            }
            let hwnd = notify_cb.load(Ordering::SeqCst);
            if hwnd != 0 && !pending_cb.swap(true, Ordering::SeqCst) {
                unsafe {
                    let _ = PostMessageW(
                        Some(hwnd_from_isize(hwnd)),
                        WM_WEBVIEW_MESSAGE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        }
        Ok(())
    }));
    let mut message_token = 0i64;
    unsafe {
        webview.add_WebMessageReceived(&message_handler, &mut message_token)?;
    }
    Ok(WebViewHost {
        controller,
        webview,
        messages: message_rx,
        message_token,
        page_ready: false,
        notify,
        pending_notify,
    })
}

fn apply_settings(webview: &ICoreWebView2) {
    if let Ok(settings) = unsafe { webview.Settings() } {
        unsafe {
            let _ = settings.SetIsStatusBarEnabled(false);
            let _ = settings.SetIsZoomControlEnabled(false);
            let _ = settings.SetIsWebMessageEnabled(true);
            let _ = settings.SetAreDefaultContextMenusEnabled(true);
            let _ = settings.SetAreDevToolsEnabled(false);
        }
        if let Ok(settings3) = settings.cast::<ICoreWebView2Settings3>() {
            unsafe {
                let _ = settings3.SetAreBrowserAcceleratorKeysEnabled(false);
            }
        }
    }
}

fn get_environment_blocking() -> Result<ICoreWebView2Environment> {
    if let Some(environment) = WEBVIEW_ENVIRONMENT.with(|slot| slot.borrow().clone()) {
        return Ok(environment);
    }
    let started = std::time::Instant::now();
    let (env_tx, env_rx) = mpsc::channel();
    let options = environment_options();
    let user_data_w = wide(&user_data_dir().to_string_lossy());
    let env_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |error_code, environment| {
            let result = (|| {
                if error_code.is_err() {
                    return Err(Error::from_win32());
                }
                environment.ok_or_else(Error::from_win32)
            })();
            let _ = env_tx.send(result);
            Ok(())
        },
    ));
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            PCWSTR(user_data_w.as_ptr()),
            &options,
            &env_handler,
        )?;
    }
    let environment = webview2_com::wait_with_pump(env_rx).map_err(|e| {
        Error::new(
            windows061::core::HRESULT(0x80004005u32 as i32),
            &e.to_string(),
        )
    })??;
    WEBVIEW_ENVIRONMENT.with(|slot| *slot.borrow_mut() = Some(environment.clone()));
    log::write(&format!(
        "Explorer WebView2 environment ready in {} ms",
        started.elapsed().as_millis()
    ));
    Ok(environment)
}

fn create_controller_blocking(
    environment: &ICoreWebView2Environment,
    parent: HWND,
) -> Result<ICoreWebView2Controller> {
    let (controller_tx, controller_rx) = mpsc::channel();
    let controller_handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |error_code, controller| {
            let result = (|| {
                if error_code.is_err() {
                    return Err(Error::from_win32());
                }
                controller.ok_or_else(Error::from_win32)
            })();
            let _ = controller_tx.send(result);
            Ok(())
        },
    ));
    unsafe {
        environment.CreateCoreWebView2Controller(parent, &controller_handler)?;
    }
    webview2_com::wait_with_pump(controller_rx).map_err(|e| {
        Error::new(
            windows061::core::HRESULT(0x80004005u32 as i32),
            &e.to_string(),
        )
    })?
}

fn environment_options() -> ICoreWebView2EnvironmentOptions {
    let options = CoreWebView2EnvironmentOptions::default();
    unsafe {
        options.set_additional_browser_arguments(BROWSER_ARGS.to_string());
        options.set_enable_tracking_prevention(false);
        options.set_are_browser_extensions_enabled(false);
        options.set_allow_single_sign_on_using_os_primary_account(false);
        options.set_release_channels(COREWEBVIEW2_RELEASE_CHANNELS_STABLE);
    }
    options.into()
}

fn take_parked() -> Option<WebViewHost> {
    PARKED.with(|slot| slot.borrow_mut().take())
}

fn set_ready_notify(hwnd: isize) {
    PARKED.with(|slot| {
        if let Some(host) = slot.borrow().as_ref() {
            host.set_notify(hwnd);
        }
    });
}

fn notify_ready(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    unsafe {
        let _ = PostMessageW(
            Some(hwnd_from_isize(hwnd)),
            WM_WEBVIEW_READY,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

impl Drop for WebViewHost {
    fn drop(&mut self) {
        unsafe {
            let _ = self.webview.remove_WebMessageReceived(self.message_token);
            let _ = self.controller.Close();
        }
    }
}

fn hwnd_from_isize(value: isize) -> HWND {
    HWND(value as *mut _)
}

fn parking_hwnd() -> HWND {
    let existing = PARK_HWND.with(|slot| slot.get());
    if existing != 0 {
        return hwnd_from_isize(existing);
    }
    register_park_class();
    let instance = unsafe {
        windows061::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default()
    };
    let class = windows061::core::w!("NexusPreviewWebViewPark");
    let hwnd = unsafe {
        windows061::Win32::UI::WindowsAndMessaging::CreateWindowExW(
            windows061::Win32::UI::WindowsAndMessaging::WS_EX_NOACTIVATE
                | windows061::Win32::UI::WindowsAndMessaging::WS_EX_TOOLWINDOW,
            class,
            windows061::core::w!(""),
            windows061::Win32::UI::WindowsAndMessaging::WS_POPUP,
            -32000,
            -32000,
            8,
            8,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .unwrap_or_default()
    };
    PARK_HWND.with(|slot| slot.set(hwnd.0 as isize));
    unsafe {
        let _ = windows061::Win32::UI::WindowsAndMessaging::ShowWindow(
            hwnd,
            windows061::Win32::UI::WindowsAndMessaging::SW_HIDE,
        );
    }
    hwnd
}

unsafe extern "system" fn park_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> windows061::Win32::Foundation::LRESULT {
    unsafe { windows061::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn register_park_class() {
    thread_local! {
        static DONE: Cell<bool> = const { Cell::new(false) };
    }
    if DONE.with(|slot| slot.get()) {
        return;
    }
    let instance = unsafe {
        windows061::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default()
    };
    let wc = windows061::Win32::UI::WindowsAndMessaging::WNDCLASSEXW {
        cbSize: std::mem::size_of::<windows061::Win32::UI::WindowsAndMessaging::WNDCLASSEXW>()
            as u32,
        style: windows061::Win32::UI::WindowsAndMessaging::CS_HREDRAW
            | windows061::Win32::UI::WindowsAndMessaging::CS_VREDRAW,
        // windows 0.61 types DefWindowProcW as a Rust `fn`, not `extern "system"`.
        lpfnWndProc: Some(unsafe { std::mem::transmute(park_proc as *const ()) }),
        hInstance: instance.into(),
        lpszClassName: windows061::core::w!("NexusPreviewWebViewPark"),
        ..Default::default()
    };
    unsafe {
        let _ = windows061::Win32::UI::WindowsAndMessaging::RegisterClassExW(&wc);
    }
    DONE.with(|slot| slot.set(true));
}

fn is_model_path(file_path: &str) -> bool {
    matches!(
        Path::new(file_path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "glb" | "gltf" | "obj" | "fbx" | "usdz" | "ply" | "stl"
    )
}

fn frontend_root() -> PathBuf {
    if let Ok(value) = std::env::var("NEXUS_PREVIEW_UI_ROOT") {
        let path = PathBuf::from(value);
        if path.is_dir() {
            return path;
        }
    }
    let module = crate::hwnd::dll_instance();
    let module: windows061::Win32::Foundation::HMODULE =
        windows061::Win32::Foundation::HMODULE(module.0 as *mut _);
    let mut buffer = [0u16; 520];
    let length = unsafe {
        windows061::Win32::System::LibraryLoader::GetModuleFileNameW(Some(module), &mut buffer)
    };
    let mut candidates = Vec::new();
    if length > 0 {
        let dll = PathBuf::from(String::from_utf16_lossy(&buffer[..length as usize]));
        if let Some(dir) = dll.parent() {
            candidates.push(dir.join("preview-ui"));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("preview-ui"));
        }
    }
    candidates
        .into_iter()
        .find(|path| path.is_dir())
        .unwrap_or_default()
}

fn shell_url(warmup: bool) -> Option<String> {
    if let Some(dev) = dev_url() {
        let page = format!("{dev}/explorer.html");
        return Some(if warmup {
            format!("{page}?explorer=1&warmup=1")
        } else {
            page
        });
    }
    let root = frontend_root();
    let page = if root.join("explorer.html").is_file() {
        format!("https://{APP_HOST}/explorer.html")
    } else if root.join("index.html").is_file() {
        format!("https://{APP_HOST}/index.html")
    } else {
        return None;
    };
    Some(if warmup {
        format!("{page}?explorer=1&warmup=1")
    } else {
        page
    })
}

fn dev_url() -> Option<String> {
    if std::env::var_os("NEXUS_PREVIEW_UI_ROOT").is_some() {
        return None;
    }
    let path = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("NexusAssetManager")
        .join("explorer-preview-dev.url");
    let value = std::fs::read_to_string(path)
        .ok()?
        .trim()
        .trim_end_matches('/')
        .to_string();
    (!value.is_empty()).then_some(value)
}

fn user_data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("NexusAssetManager")
        .join("ExplorerPreviewWebView2")
}

fn encode_query(value: &str) -> String {
    let mut result = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            result.push(byte as char);
        } else {
            result.push_str(&format!("%{byte:02X}"));
        }
    }
    result
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn prepare_browser_asset(file_path: &str) -> Option<PathBuf> {
    let source = Path::new(file_path);
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let (output_ext, args) = if needs_image_transcode(&ext) {
        (
            "png",
            vec!["-map", "0:v:0", "-frames:v", "1", "-c:v", "png"],
        )
    } else if needs_video_transcode(&ext) {
        (
            "mp4",
            vec![
                "-map",
                "0:v:0",
                "-map",
                "0:a:0?",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-crf",
                "23",
                "-c:a",
                "aac",
                "-ac",
                "2",
                "-movflags",
                "+faststart",
            ],
        )
    } else if needs_audio_transcode(&ext) {
        (
            "wav",
            vec!["-vn", "-c:a", "pcm_s16le", "-ar", "48000", "-ac", "2"],
        )
    } else {
        return None;
    };
    if !source.is_file() {
        return None;
    }
    let ffmpeg = find_ffmpeg()?;
    let metadata = std::fs::metadata(source).ok()?;
    let mut hasher = DefaultHasher::new();
    source.to_string_lossy().hash(&mut hasher);
    metadata.len().hash(&mut hasher);
    metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .hash(&mut hasher);
    output_ext.hash(&mut hasher);
    let cache_dir = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("NexusAssetManager")
        .join("ExplorerPreviewCache");
    let _ = std::fs::create_dir_all(&cache_dir);
    let output = cache_dir.join(format!("{:016x}.{output_ext}", hasher.finish()));
    if output.is_file()
        && std::fs::metadata(&output)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
    {
        return Some(output);
    }
    let mut command = Command::new(ffmpeg);
    command
        .arg("-hide_banner")
        .arg("-nostdin")
        .arg("-y")
        .arg("-threads")
        .arg("2")
        .arg("-i")
        .arg(source);
    for arg in args {
        command.arg(arg);
    }
    command
        .arg(&output)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000 | 0x00000020);
    }
    if command.status().map(|s| s.success()).unwrap_or(false)
        && std::fs::metadata(&output)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
    {
        Some(output)
    } else {
        let _ = std::fs::remove_file(&output);
        None
    }
}

fn needs_image_transcode(ext: &str) -> bool {
    matches!(
        ext,
        "tiff" | "tif" | "tga" | "hdr" | "exr" | "psd" | "heic" | "heif"
    )
}

fn needs_video_transcode(ext: &str) -> bool {
    matches!(ext, "mov" | "mkv" | "avi" | "wmv" | "flv")
}

fn needs_audio_transcode(ext: &str) -> bool {
    matches!(ext, "aac" | "m4a" | "aiff" | "aif" | "wma")
}

fn find_ffmpeg() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("ffmpeg").join("ffmpeg.exe"));
            candidates.push(dir.join("ffmpeg.exe"));
            candidates.push(dir.join("vendor").join("ffmpeg").join("ffmpeg.exe"));
        }
    }
    let module = crate::hwnd::dll_instance();
    let module: windows061::Win32::Foundation::HMODULE =
        windows061::Win32::Foundation::HMODULE(module.0 as *mut _);
    let mut buffer = [0u16; 520];
    let length = unsafe {
        windows061::Win32::System::LibraryLoader::GetModuleFileNameW(Some(module), &mut buffer)
    };
    if length > 0 {
        let dll = PathBuf::from(String::from_utf16_lossy(&buffer[..length as usize]));
        if let Some(dir) = dll.parent() {
            candidates.push(dir.join("ffmpeg").join("ffmpeg.exe"));
            candidates.push(dir.join("ffmpeg.exe"));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("ffmpeg").join("ffmpeg.exe"));
            }
        }
    }
    candidates.into_iter().find(|path| path.is_file())
}
