//! WebView2 host used by Explorer previews.
//!
//! Explorer loads a dedicated React shell. The selected file is exposed through
//! a WebView2 virtual host mapping so media elements and document fetches work
//! normally. The environment and controller are reused per thread: Unload mutes,
//! unloads the React preview, and parks the controller instead of tearing Edge
//! down, so later previews are a reparent + postMessage rather than a 1–2s
//! browser spawn. If the browser/renderer crashes or controller creation fails,
//! the cached environment is invalidated and recreated automatically.

use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, SystemTime};

use webview2_com::{
    BrowserProcessExitedEventHandler, CoreWebView2EnvironmentOptions,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    ExecuteScriptCompletedHandler,
    Microsoft::Web::WebView2::Win32::{
        CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2Controller,
        ICoreWebView2Controller2, ICoreWebView2Environment, ICoreWebView2Environment5,
        ICoreWebView2EnvironmentOptions, ICoreWebView2Settings3, ICoreWebView2_3, ICoreWebView2_8,
        COREWEBVIEW2_BROWSER_PROCESS_EXIT_KIND, COREWEBVIEW2_COLOR,
        COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW, COREWEBVIEW2_PROCESS_FAILED_KIND,
        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
        COREWEBVIEW2_RELEASE_CHANNELS_STABLE,
    },
    ProcessFailedEventHandler, WebMessageReceivedEventHandler,
};
use windows061::core::{Error, Interface, Result, PCWSTR, PWSTR};
use windows061::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows061::Win32::UI::WindowsAndMessaging::{IsWindow, PostMessageW};

use crate::log;

const APP_HOST: &str = "nexus-preview.local";
const FILE_HOST: &str = "nexus-file.local";
pub const WM_WEBVIEW_MESSAGE: u32 = 0x8000 + 3;
pub const WM_WEBVIEW_READY: u32 = 0x8000 + 4;
pub const WM_WEBVIEW_FAILED: u32 = 0x8000 + 5;

/// Strict ceilings for synchronous Explorer preview transcoding & disk cache.
/// Large movies must stream directly in WebView2 rather than re-encoding
/// multi-GB files onto the user's disk on the prevhost UI thread.
const MAX_SYNC_VIDEO_TRANSCODE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SYNC_AUDIO_TRANSCODE_BYTES: u64 = 50 * 1024 * 1024;
const MAX_SYNC_IMAGE_TRANSCODE_BYTES: u64 = 100 * 1024 * 1024;
const MAX_EXPLORER_CACHE_BYTES: u64 = 256 * 1024 * 1024;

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
    process_failed_token: i64,
    page_ready: bool,
    mapped_file_dir: Option<String>,
    load_seq: u64,
    notify: Arc<AtomicIsize>,
    pending_notify: Arc<AtomicBool>,
    dead: Arc<AtomicBool>,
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
    static RECOVERY_ATTEMPT: Cell<u32> = const { Cell::new(0) };
    static USE_FALLBACK_UDF: Cell<bool> = const { Cell::new(false) };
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
        host.set_muted(false);
        host.set_transparent(is_model_path(file_path));
        let mapped_path =
            prepare_browser_asset(file_path).unwrap_or_else(|| PathBuf::from(file_path));
        host.load_seq = host.load_seq.wrapping_add(1);
        host.map_app_root()?;
        let _ = host.map_file_root(&mapped_path)?;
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
            if !host.is_dead() {
                host.set_notify(notify);
                host.set_muted(false);
                if host.reparent(parent, width, height).is_ok() {
                    match host.navigate(file_path) {
                        Ok(()) => return Some(host),
                        Err(err) => log::write(&format!(
                            "Explorer WebView2 parked navigate failed ({err}); recreating controller"
                        )),
                    }
                } else {
                    log::write("Explorer WebView2 parked reparent failed; recreating controller");
                }
            } else {
                log::write("Explorer WebView2 parked controller was dead; discarding");
            }
            drop(host);
            invalidate_environment("parked host unusable");
        }
        start_create(parent, width, height, file_path, notify);
        None
    }

    pub fn take_ready() -> Option<Self> {
        let host = take_parked()?;
        if host.is_dead() {
            drop(host);
            return None;
        }
        Some(host)
    }

    pub fn is_dead(&self) -> bool {
        self.dead.load(Ordering::SeqCst)
    }

    pub fn set_muted(&self, muted: bool) {
        if let Ok(v8) = self.webview.cast::<ICoreWebView2_8>() {
            unsafe {
                let _ = v8.SetIsMuted(muted);
            }
        }
    }

    pub fn post_unload(&self) {
        let message = serde_json::json!({
            "type": "nexus-preview",
            "command": "unload",
        });
        let _ = self.post_json(&message);
    }

    pub fn park(self) {
        self.set_notify(0);
        // Always mute and instruct the React shell to unmount media immediately
        // so audio/video never keeps playing after Explorer calls Unload().
        self.set_muted(true);
        self.post_unload();

        if self.is_dead() {
            log::write("Dropping dead Explorer WebView2 instead of parking");
            drop(self);
            return;
        }

        unsafe {
            let _ = self.controller.SetIsVisible(false);
        }
        let park = parking_hwnd();
        if !hwnd_is_alive(park) || self.reparent(park.0 as isize, 8, 8).is_err() {
            log::write("Explorer WebView2 park reparent failed; dropping controller");
            drop(self);
            return;
        }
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
        if self.is_dead() {
            return Err(Error::new(
                windows061::core::HRESULT(0x80004005u32 as i32),
                "WebView2 process has failed",
            ));
        }
        self.set_muted(false);
        self.set_transparent(is_model_path(file_path));
        let mapped_path =
            prepare_browser_asset(file_path).unwrap_or_else(|| PathBuf::from(file_path));
        self.load_seq = self.load_seq.wrapping_add(1);
        self.map_app_root()?;
        let dir_changed = self.map_file_root(&mapped_path)?;
        // WebView2's SetVirtualHostNameToFolderMapping only applies to resource
        // loaders created on a subsequent navigation. Reuse the live page via
        // postMessage only when the mapped folder is unchanged.
        if self.page_ready && !dir_changed {
            if self.post_preview_load(file_path, &mapped_path).is_ok() {
                return Ok(());
            }
            self.page_ready = false;
        }
        self.navigate_prepared(file_path, &mapped_path)
    }

    pub fn warmup_shell(&mut self) -> Result<()> {
        self.set_muted(true);
        self.set_transparent(false);
        self.mapped_file_dir = None;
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

    fn map_file_root(&mut self, mapped_path: &Path) -> Result<bool> {
        let file_parent = mapped_path.parent().unwrap_or_else(|| Path::new("."));
        let dir_key = normalize_dir_key(file_parent);
        if self.mapped_file_dir.as_deref() == Some(dir_key.as_str()) {
            return Ok(false);
        }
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
        self.mapped_file_dir = Some(dir_key);
        Ok(true)
    }

    fn navigate_prepared(&mut self, file_path: &str, mapped_path: &Path) -> Result<()> {
        self.page_ready = false;
        let file = mapped_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let query = format!(
            "explorer=1&fileHost={}&file={}&path={}&model={}&v={}",
            FILE_HOST,
            encode_query(file),
            encode_query(file_path),
            if is_model_path(file_path) { "1" } else { "0" },
            self.load_seq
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
                "v": self.load_seq.to_string(),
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
    if PARKED.with(|slot| slot.borrow().as_ref().is_some_and(|h| !h.is_dead())) || CREATING.get() {
        return;
    }
    CREATING.set(true);
    start_environment(|env| {
        let park = parking_hwnd();
        create_controller_async(env, park);
    });
}

pub fn clear_pending_for(notify: isize) {
    PENDING.with(|slot| {
        let mut borrow = slot.borrow_mut();
        if borrow.as_ref().is_some_and(|p| p.notify == notify) {
            *borrow = None;
        }
    });
}

pub fn invalidate_environment(reason: &str) {
    log::write(&format!("Invalidating Explorer WebView2 environment: {reason}"));
    WEBVIEW_ENVIRONMENT.with(|slot| {
        *slot.borrow_mut() = None;
    });
    PARKED.with(|slot| {
        if let Some(old) = slot.borrow_mut().take() {
            drop(old);
        }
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

fn attach_browser_exit_handler(environment: &ICoreWebView2Environment) {
    let Ok(env5) = environment.cast::<ICoreWebView2Environment5>() else {
        return;
    };
    let handler = BrowserProcessExitedEventHandler::create(Box::new(move |_, args| {
        let mut kind = COREWEBVIEW2_BROWSER_PROCESS_EXIT_KIND::default();
        let mut pid = 0u32;
        if let Some(args) = args {
            unsafe {
                let _ = args.BrowserProcessExitKind(&mut kind);
                let _ = args.BrowserProcessId(&mut pid);
            }
        }
        log::write(&format!(
            "Explorer WebView2 browser process exited (kind={} browser_pid={pid}); clearing cached environment",
            kind.0
        ));
        WEBVIEW_ENVIRONMENT.with(|slot| {
            *slot.borrow_mut() = None;
        });
        PARKED.with(|slot| {
            if let Some(old) = slot.borrow_mut().take() {
                drop(old);
            }
        });
        Ok(())
    }));
    let mut token = 0i64;
    unsafe {
        let _ = env5.add_BrowserProcessExited(&handler, &mut token);
    }
}

fn start_environment(on_ready: impl FnOnce(ICoreWebView2Environment) + 'static) {
    if let Some(env) = WEBVIEW_ENVIRONMENT.with(|slot| slot.borrow().clone()) {
        CREATING.set(true);
        on_ready(env);
        return;
    }
    let started = std::time::Instant::now();
    let options = environment_options();
    let udf = user_data_dir();
    let _ = std::fs::create_dir_all(&udf);
    let user_data_w = wide(&udf.to_string_lossy());
    let mut on_ready = Some(on_ready);
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |error_code, environment| {
            if let Err(err) = error_code {
                CREATING.set(false);
                let hr = err.code().0;
                log::write_hresult("Explorer WebView2 environment failed", hr);
                handle_creation_failure(hr);
                return Ok(());
            }
            let Some(environment) = environment else {
                CREATING.set(false);
                log::write("Explorer WebView2 environment completed with null interface");
                handle_creation_failure(0x80004005u32 as i32);
                return Ok(());
            };
            attach_browser_exit_handler(&environment);
            WEBVIEW_ENVIRONMENT.with(|slot| *slot.borrow_mut() = Some(environment.clone()));
            log::write(&format!(
                "Explorer WebView2 environment ready in {} ms (fallback_udf={})",
                started.elapsed().as_millis(),
                USE_FALLBACK_UDF.get()
            ));
            if let Some(cb) = on_ready.take() {
                cb(environment);
            }
            Ok(())
        },
    ));
    unsafe {
        if let Err(err) = CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            PCWSTR(user_data_w.as_ptr()),
            &options,
            &handler,
        ) {
            CREATING.set(false);
            log::write_hresult(
                "Explorer WebView2 environment create call failed",
                err.code().0,
            );
            handle_creation_failure(err.code().0);
        }
    }
}

fn create_controller_async(environment: ICoreWebView2Environment, parent: HWND) {
    let started = std::time::Instant::now();
    if !hwnd_is_alive(parent) {
        CREATING.set(false);
        PARK_HWND.with(|slot| slot.set(0));
        log::write("Explorer WebView2 parking HWND invalid before controller create");
        handle_creation_failure(0x80070578u32 as i32);
        return;
    }
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |error_code, controller| {
            CREATING.set(false);
            if let Err(err) = error_code {
                let hr = err.code().0;
                log::write_hresult("Explorer WebView2 controller failed", hr);
                handle_creation_failure(hr);
                return Ok(());
            }
            let Some(controller) = controller else {
                log::write("Explorer WebView2 controller completed with null interface");
                handle_creation_failure(0x80004005u32 as i32);
                return Ok(());
            };
            match finish_controller(controller) {
                Ok(mut host) => {
                    RECOVERY_ATTEMPT.set(0);
                    log::write(&format!(
                        "Explorer WebView2 controller ready in {} ms",
                        started.elapsed().as_millis()
                    ));
                    if let Some(pending) = PENDING.with(|slot| slot.borrow_mut().take()) {
                        let parent_hwnd = hwnd_from_isize(pending.parent);
                        let notify_hwnd = hwnd_from_isize(pending.notify);
                        if hwnd_is_alive(parent_hwnd) && hwnd_is_alive(notify_hwnd) {
                            host.set_notify(pending.notify);
                            host.set_muted(false);
                            if host
                                .reparent(pending.parent, pending.width, pending.height)
                                .is_ok()
                            {
                                let _ = host.navigate(&pending.path);
                                PARKED.with(|slot| *slot.borrow_mut() = Some(host));
                                notify_ready(pending.notify);
                                return Ok(());
                            }
                            log::write("Explorer WebView2 reparent to pending host failed");
                        } else {
                            // User already navigated away / unloaded before WebView2
                            // finished starting up; keep muted & parked so audio never plays.
                            host.set_muted(true);
                            let _ = host.warmup_shell();
                        }
                    } else {
                        let _ = host.warmup_shell();
                    }
                    PARKED.with(|slot| *slot.borrow_mut() = Some(host));
                }
                Err(err) => {
                    log::write(&format!("Explorer WebView2 controller setup failed: {err}"));
                    handle_creation_failure(err.code().0);
                }
            }
            Ok(())
        },
    ));
    unsafe {
        if let Err(err) = environment.CreateCoreWebView2Controller(parent, &handler) {
            CREATING.set(false);
            log::write_hresult(
                "Explorer WebView2 controller create call failed",
                err.code().0,
            );
            handle_creation_failure(err.code().0);
        }
    }
}

/// Self-heal when WebView2 environment or controller creation fails:
/// 1) Drop the cached (likely stale/dead) environment and reset an invalid parking HWND.
/// 2) Attempt 1: retry with a fresh environment.
/// 3) Attempt 2: switch to an isolated per-PID recovery user-data directory in case the
///    shared profile is locked or corrupted by a wedged Edge process, then retry once more.
/// 4) If still failing, notify the waiting PreviewUi so it falls back instead of hanging.
fn handle_creation_failure(hr: i32) {
    WEBVIEW_ENVIRONMENT.with(|slot| {
        *slot.borrow_mut() = None;
    });
    PARKED.with(|slot| {
        if let Some(old) = slot.borrow_mut().take() {
            drop(old);
        }
    });
    let current_park = PARK_HWND.with(|slot| slot.get());
    if current_park != 0 && !hwnd_is_alive(hwnd_from_isize(current_park)) {
        PARK_HWND.with(|slot| slot.set(0));
    }

    let has_pending = PENDING.with(|slot| slot.borrow().is_some());
    let attempt = RECOVERY_ATTEMPT.get();

    if has_pending && attempt == 0 {
        RECOVERY_ATTEMPT.set(1);
        log::write(&format!(
            "Retrying Explorer WebView2 creation with fresh environment (prev HRESULT=0x{:08X})",
            hr as u32
        ));
        CREATING.set(true);
        start_environment(|env| {
            let park = parking_hwnd();
            create_controller_async(env, park);
        });
        return;
    }

    if has_pending && attempt == 1 && !USE_FALLBACK_UDF.get() {
        RECOVERY_ATTEMPT.set(2);
        USE_FALLBACK_UDF.set(true);
        log::write(&format!(
            "Retrying Explorer WebView2 with isolated recovery profile (prev HRESULT=0x{:08X})",
            hr as u32
        ));
        CREATING.set(true);
        start_environment(|env| {
            let park = parking_hwnd();
            create_controller_async(env, park);
        });
        return;
    }

    // Reset attempt counter so the next user selection gets a fresh recovery budget.
    RECOVERY_ATTEMPT.set(0);
    if let Some(pending) = PENDING.with(|slot| slot.borrow_mut().take()) {
        notify_failed(pending.notify);
    }
}

fn finish_controller(controller: ICoreWebView2Controller) -> Result<WebViewHost> {
    let webview = unsafe { controller.CoreWebView2()? };
    apply_settings(&webview);
    let notify = Arc::new(AtomicIsize::new(0));
    let pending_notify = Arc::new(AtomicBool::new(false));
    let dead = Arc::new(AtomicBool::new(false));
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

    let dead_cb = dead.clone();
    let notify_fail = notify.clone();
    let process_failed_handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
        if let Some(args) = args {
            unsafe {
                let _ = args.ProcessFailedKind(&mut kind);
            }
        }
        log::write(&format!(
            "Explorer WebView2 ProcessFailed (kind={}); marking host for recovery",
            kind.0
        ));
        dead_cb.store(true, Ordering::SeqCst);
        if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
            WEBVIEW_ENVIRONMENT.with(|slot| {
                *slot.borrow_mut() = None;
            });
        }
        let hwnd = notify_fail.load(Ordering::SeqCst);
        if hwnd != 0 {
            notify_failed(hwnd);
        }
        Ok(())
    }));
    let mut process_failed_token = 0i64;
    unsafe {
        let _ = webview.add_ProcessFailed(&process_failed_handler, &mut process_failed_token);
    }

    Ok(WebViewHost {
        controller,
        webview,
        messages: message_rx,
        message_token,
        process_failed_token,
        page_ready: false,
        mapped_file_dir: None,
        load_seq: 0,
        notify,
        pending_notify,
        dead,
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
    let udf = user_data_dir();
    let _ = std::fs::create_dir_all(&udf);
    let user_data_w = wide(&udf.to_string_lossy());
    let env_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |error_code, environment| {
            let result = (|| {
                if let Err(err) = error_code {
                    return Err(err);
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
    attach_browser_exit_handler(&environment);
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
                if let Err(err) = error_code {
                    return Err(err);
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

fn notify_failed(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    unsafe {
        let _ = PostMessageW(
            Some(hwnd_from_isize(hwnd)),
            WM_WEBVIEW_FAILED,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

impl Drop for WebViewHost {
    fn drop(&mut self) {
        unsafe {
            let _ = self.webview.remove_WebMessageReceived(self.message_token);
            if self.process_failed_token != 0 {
                let _ = self
                    .webview
                    .remove_ProcessFailed(self.process_failed_token);
            }
            let _ = self.controller.Close();
        }
    }
}

fn hwnd_from_isize(value: isize) -> HWND {
    HWND(value as *mut _)
}

fn hwnd_is_alive(hwnd: HWND) -> bool {
    !hwnd.0.is_null() && unsafe { IsWindow(Some(hwnd)).as_bool() }
}

fn parking_hwnd() -> HWND {
    let existing = PARK_HWND.with(|slot| slot.get());
    if existing != 0 {
        let hwnd = hwnd_from_isize(existing);
        if hwnd_is_alive(hwnd) {
            return hwnd;
        }
        PARK_HWND.with(|slot| slot.set(0));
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
        let mut path = PathBuf::from(value);
        if path.is_relative() {
            if let Ok(cwd) = std::env::current_dir() {
                path = cwd.join(path);
            }
        }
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
    let value = std::fs::read_to_string(&path)
        .ok()?
        .trim()
        .trim_end_matches('/')
        .to_string();
    if value.is_empty() {
        return None;
    }
    // Guard against a stale explorer-preview-dev.url left behind after `npm run dev`
    // exited: verify the local Vite server is actually accepting connections before
    // routing Explorer previews to it.
    if !is_local_dev_server_alive(&value) {
        return None;
    }
    Some(value)
}

fn is_local_dev_server_alive(url: &str) -> bool {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .unwrap_or(url);
    let host_port = rest.split('/').next().unwrap_or("");
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().unwrap_or(80)),
        None => (host_port, 80),
    };
    let ip = match host {
        "localhost" | "127.0.0.1" => [127, 0, 0, 1],
        _ => return true,
    };
    let addr = SocketAddr::from((ip, port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(40)).is_ok()
}

fn normalize_dir_key(dir: &Path) -> String {
    let mut s = dir.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    while s.len() > 3 && s.ends_with('/') {
        s.pop();
    }
    s
}

fn user_data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("NexusAssetManager");
    if USE_FALLBACK_UDF.get() {
        base.join(format!("ExplorerPreviewWebView2-r{}", std::process::id()))
    } else {
        base.join("ExplorerPreviewWebView2")
    }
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
    let (output_ext, max_source_bytes, args) = if needs_image_transcode(&ext) {
        (
            "png",
            MAX_SYNC_IMAGE_TRANSCODE_BYTES,
            vec![
                "-map",
                "0:v:0",
                "-frames:v",
                "1",
                "-vf",
                "scale='min(2048,iw)':'min(2048,ih)':force_original_aspect_ratio=decrease",
                "-c:v",
                "png",
            ],
        )
    } else if needs_video_transcode(&ext) {
        // Only legacy non-Chromium containers (avi/wmv/flv) reach here, capped to
        // a bounded 720p/60s preview so Explorer never freezes or fills the disk.
        (
            "mp4",
            MAX_SYNC_VIDEO_TRANSCODE_BYTES,
            vec![
                "-t",
                "60",
                "-map",
                "0:v:0",
                "-map",
                "0:a:0?",
                "-vf",
                "scale='min(1280,iw)':'min(720,ih)':force_original_aspect_ratio=decrease,scale=trunc(iw/2)*2:trunc(ih/2)*2",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-crf",
                "25",
                "-c:a",
                "aac",
                "-ac",
                "2",
                "-b:a",
                "128k",
                "-movflags",
                "+faststart",
            ],
        )
    } else if needs_audio_transcode(&ext) {
        (
            "wav",
            MAX_SYNC_AUDIO_TRANSCODE_BYTES,
            vec!["-vn", "-c:a", "pcm_s16le", "-ar", "48000", "-ac", "2"],
        )
    } else {
        return None;
    };
    if !source.is_file() {
        return None;
    }
    let metadata = std::fs::metadata(source).ok()?;
    if metadata.len() == 0 || metadata.len() > max_source_bytes {
        log::write(&format!(
            "Skipping sync Explorer transcode for large {ext} file ({} MB)",
            metadata.len() / (1024 * 1024)
        ));
        return None;
    }
    let ffmpeg = find_ffmpeg()?;
    let mut hasher = DefaultHasher::new();
    source.to_string_lossy().hash(&mut hasher);
    metadata.len().hash(&mut hasher);
    metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .hash(&mut hasher);
    output_ext.hash(&mut hasher);
    let cache_dir = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("NexusAssetManager")
        .join("ExplorerPreviewCache");
    let _ = std::fs::create_dir_all(&cache_dir);
    let stem = format!("{:016x}", hasher.finish());
    let output = cache_dir.join(format!("{stem}.{output_ext}"));
    if output.is_file()
        && std::fs::metadata(&output)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
    {
        return Some(output);
    }
    prune_cache_dir(&cache_dir, MAX_EXPLORER_CACHE_BYTES);
    let tmp = cache_dir.join(format!("{stem}.tmp.{output_ext}"));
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
        .arg(&tmp)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000 | 0x00004000);
    }
    let ok = command.status().map(|s| s.success()).unwrap_or(false)
        && std::fs::metadata(&tmp)
            .map(|m| m.len() > 0)
            .unwrap_or(false);
    if ok && std::fs::rename(&tmp, &output).is_ok() {
        prune_cache_dir(&cache_dir, MAX_EXPLORER_CACHE_BYTES);
        Some(output)
    } else {
        let _ = std::fs::remove_file(&tmp);
        None
    }
}

/// Evict oldest cached preview files whenever the folder exceeds `max_bytes`.
fn prune_cache_dir(dir: &Path, max_bytes: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let len = meta.len();
        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        total = total.saturating_add(len);
        files.push((path, len, modified));
    }
    if total <= max_bytes {
        return;
    }
    files.sort_by_key(|(_, _, modified)| *modified);
    for (path, len, _) in files {
        if total <= max_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

fn needs_image_transcode(ext: &str) -> bool {
    matches!(
        ext,
        "tiff" | "tif" | "tga" | "hdr" | "exr" | "psd" | "heic" | "heif"
    )
}

fn needs_video_transcode(ext: &str) -> bool {
    // Chromium/Edge plays mp4, webm, m4v, ogv, mov, and mkv (H.264/HEVC/VP9/AV1)
    // natively with Range streaming. Only legacy containers need FFmpeg.
    matches!(ext, "avi" | "wmv" | "flv")
}

fn needs_audio_transcode(ext: &str) -> bool {
    // Edge plays mp3, wav, ogg, opus, flac, aac, and m4a natively.
    matches!(ext, "aiff" | "aif" | "wma")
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
