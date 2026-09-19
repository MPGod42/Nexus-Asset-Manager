use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::Mutex;

use windows::core::{implement, IUnknown, Interface, GUID, PCWSTR};
use windows::Win32::Foundation::{
    E_FAIL, E_INVALIDARG, E_NOTIMPL, E_POINTER, HWND, RECT, S_FALSE, S_OK,
};
use windows::Win32::Graphics::Gdi::LOGFONTW;
use windows::Win32::System::Com::{CoTaskMemFree, IStream, STATFLAG_DEFAULT, STATSTG};
use windows::Win32::System::Ole::{
    IObjectWithSite, IObjectWithSite_Impl, IOleWindow, IOleWindow_Impl,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::PropertiesSystem::{
    IInitializeWithFile, IInitializeWithFile_Impl, IInitializeWithStream,
    IInitializeWithStream_Impl,
};
use windows::Win32::UI::Shell::{
    IPreviewHandler, IPreviewHandlerFrame, IPreviewHandlerVisuals, IPreviewHandlerVisuals_Impl,
    IPreviewHandler_Impl,
};
use windows::Win32::UI::WindowsAndMessaging::MSG;

use crate::hwnd::{self, PreviewUi};
use crate::log;
use crate::{add_object, release_object};

const MAX_STREAM: u64 = 250 * 1024 * 1024;

struct HandlerInner {
    parent: HWND,
    area: RECT,
    site: Option<IUnknown>,
    frame: Option<IPreviewHandlerFrame>,
    file_path: Option<String>,
    temp_path: Option<String>,
    file_bytes: Option<Vec<u8>>,
    file_name: Option<String>,
    background: u32,
    text: u32,
    ui: usize,
}

impl HandlerInner {
    fn ui_mut(&mut self) -> Option<&mut PreviewUi> {
        let p = self.ui as *mut PreviewUi;
        if p.is_null() {
            None
        } else {
            Some(unsafe { &mut *p })
        }
    }

    fn destroy_ui(&mut self) {
        if self.ui != 0 {
            unsafe {
                let boxed = Box::from_raw(self.ui as *mut PreviewUi);
                drop(boxed);
            }
            self.ui = 0;
        }
    }

    fn ensure_ui(&mut self) {
        if self.ui != 0 {
            return;
        }
        if let Some(ui) = PreviewUi::create(self.parent, self.area) {
            self.ui = Box::into_raw(ui) as usize;
        }
    }

    fn update_host(&mut self) {
        self.ensure_ui();
        let parent = self.parent;
        let area = self.area;
        if let Some(ui) = self.ui_mut() {
            ui.set_parent_and_rect(parent, area);
            ui.set_gpu_ready();
        }
    }

    fn update_bounds(&mut self) {
        let area = self.area;
        if let Some(ui) = self.ui_mut() {
            ui.set_rect(area);
        }
    }

    fn do_preview(&mut self) {
        self.ensure_ui();
        self.update_host();
        let bytes = self.file_bytes.clone();
        let name = self.file_name.clone();
        let file_path = self.file_path.clone();
        let temp_path = self.temp_path.clone();
        if let Some(ui) = self.ui_mut() {
            // Prefer a path whenever one is available.  Stream initialization
            // also creates a temporary path; using it lets the shared WebView2
            // route render documents and media instead of sending them through
            // the legacy native-only byte fallback.
            if let Some(path) = file_path {
                log::write(&format!("DoPreview path={path}"));
                ui.load_asset_path(Some(&path));
            } else if let Some(bytes) = bytes {
                let name = name.unwrap_or_else(|| "model".into());
                log::write(&format!("DoPreview bytes={} name={name}", bytes.len()));
                ui.load_asset_bytes(&bytes, &name);
            } else if let Some(path) = temp_path {
                log::write(&format!("DoPreview temp={path}"));
                ui.load_asset_path(Some(&path));
            } else {
                log::write("DoPreview with no file");
                ui.load_path(None);
            }
            ui.set_gpu_ready();
        }
    }

    fn unload(&mut self) {
        self.destroy_ui();
        if let Some(temp) = self.temp_path.take() {
            let _ = std::fs::remove_file(temp);
        }
        self.file_path = None;
        self.file_bytes = None;
        self.file_name = None;
    }

    fn host_hwnd(&mut self) -> HWND {
        if let Some(ui) = self.ui_mut() {
            ui.host_hwnd()
        } else {
            HWND::default()
        }
    }
}

#[implement(
    IPreviewHandler,
    IInitializeWithFile,
    IInitializeWithStream,
    IOleWindow,
    IObjectWithSite,
    IPreviewHandlerVisuals
)]
pub struct PreviewHandler {
    thread_id: u32,
    marshal_hwnd: HWND,
    inner: Mutex<HandlerInner>,
}

impl PreviewHandler {
    pub fn new() -> Self {
        add_object();
        let marshal = hwnd::create_marshal_window();
        crate::webview_host::prewarm();
        log::write("PreviewHandler created");
        Self {
            thread_id: unsafe { GetCurrentThreadId() },
            marshal_hwnd: marshal,
            inner: Mutex::new(HandlerInner {
                parent: HWND::default(),
                area: RECT::default(),
                site: None,
                frame: None,
                file_path: None,
                temp_path: None,
                file_bytes: None,
                file_name: None,
                background: 0x0014120F,
                text: 0x00B8A394,
                ui: 0,
            }),
        }
    }

    fn ui<F: FnOnce(&mut HandlerInner)>(&self, f: F) {
        hwnd::run_on_window(self.marshal_hwnd, self.thread_id, || {
            if let Ok(mut g) = self.inner.lock() {
                f(&mut g);
            } else if let Ok(mut g) = self.inner.lock() {
                f(&mut g);
            }
        });
    }

    fn catch<T: Default>(f: impl FnOnce() -> windows::core::Result<T>) -> windows::core::Result<T> {
        match catch_unwind(AssertUnwindSafe(f)) {
            Ok(r) => r,
            Err(_) => {
                log::write("COM method panic");
                Err(E_FAIL.into())
            }
        }
    }
}

impl Drop for PreviewHandler {
    fn drop(&mut self) {
        self.ui(|inner| inner.unload());
        hwnd::destroy_hwnd(self.marshal_hwnd);
        self.marshal_hwnd = HWND::default();
        release_object();
        log::write("PreviewHandler dropped");
    }
}

impl IInitializeWithFile_Impl for PreviewHandler_Impl {
    fn Initialize(&self, pszfilepath: &PCWSTR, _grfmode: u32) -> windows::core::Result<()> {
        PreviewHandler::catch(|| {
            let path = unsafe { pszfilepath.to_string() }.unwrap_or_default();
            let name = Path::new(&path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&path)
                .to_string();
            if let Ok(mut g) = self.this.inner.lock() {
                g.file_path = Some(path.clone());
                g.file_name = Some(name);
                g.file_bytes = None;
            }
            log::write(&format!("InitializeWithFile {path}"));
            Ok(())
        })
    }
}

impl IInitializeWithStream_Impl for PreviewHandler_Impl {
    fn Initialize(&self, pstream: Option<&IStream>, _grfmode: u32) -> windows::core::Result<()> {
        PreviewHandler::catch(|| {
            let Some(stream) = pstream else {
                return Err(E_INVALIDARG.into());
            };
            unsafe {
                let mut stat = STATSTG::default();
                stream
                    .Stat(&mut stat, STATFLAG_DEFAULT)
                    .map_err(|_| windows::core::Error::from(E_FAIL))?;
                let mut name = if !stat.pwcsName.is_null() {
                    let s = stat.pwcsName.to_string().unwrap_or_else(|_| "model".into());
                    CoTaskMemFree(Some(stat.pwcsName.0 as *const c_void));
                    Path::new(&s)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("model")
                        .to_string()
                } else {
                    "model".to_string()
                };
                let size = stat.cbSize;
                if size == 0 || size > MAX_STREAM {
                    return Err(E_FAIL.into());
                }
                let mut buffer = vec![0u8; size as usize];
                let mut total = 0usize;
                while total < buffer.len() {
                    let chunk = (buffer.len() - total).min(64 * 1024) as u32;
                    let mut read = 0u32;
                    let hr = stream.Read(
                        buffer[total..].as_mut_ptr() as *mut c_void,
                        chunk,
                        Some(&mut read),
                    );
                    if hr.is_err() || read == 0 {
                        break;
                    }
                    total += read as usize;
                }
                if total == 0 {
                    return Err(E_FAIL.into());
                }
                buffer.truncate(total);
                if Path::new(&name).extension().is_none() {
                    name.push_str(&guess_extension(&buffer));
                }
                let ext = Path::new(&name)
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| format!(".{e}"))
                    .unwrap_or_else(|| ".bin".into());
                let temp =
                    std::env::temp_dir().join(format!("nexus-preview-{}{ext}", uuid_simple()));
                let _ = std::fs::write(&temp, &buffer);
                let temp_s = temp.to_string_lossy().into_owned();
                let nread = buffer.len();
                if let Ok(mut g) = self.this.inner.lock() {
                    g.file_name = Some(name.clone());
                    g.file_bytes = Some(buffer);
                    g.file_path = Some(temp_s.clone());
                    g.temp_path = Some(temp_s);
                }
                log::write(&format!(
                    "InitializeWithStream read {nread} bytes as {name}"
                ));
            }
            Ok(())
        })
    }
}

impl IPreviewHandler_Impl for PreviewHandler_Impl {
    fn SetWindow(&self, hwnd: HWND, prc: *const RECT) -> windows::core::Result<()> {
        PreviewHandler::catch(|| {
            let area = if prc.is_null() {
                RECT::default()
            } else {
                unsafe { *prc }
            };
            if let Ok(mut g) = self.this.inner.lock() {
                g.parent = hwnd;
                g.area = area;
            }
            self.this.ui(|inner| inner.update_host());
            Ok(())
        })
    }

    fn SetRect(&self, prc: *const RECT) -> windows::core::Result<()> {
        PreviewHandler::catch(|| {
            if !prc.is_null() {
                let area = unsafe { *prc };
                if let Ok(mut g) = self.this.inner.lock() {
                    g.area = area;
                }
            }
            self.this.ui(|inner| inner.update_bounds());
            Ok(())
        })
    }

    fn DoPreview(&self) -> windows::core::Result<()> {
        PreviewHandler::catch(|| {
            self.this.ui(|inner| inner.do_preview());
            Ok(())
        })
    }

    fn Unload(&self) -> windows::core::Result<()> {
        PreviewHandler::catch(|| {
            self.this.ui(|inner| inner.unload());
            Ok(())
        })
    }

    fn SetFocus(&self) -> windows::core::Result<()> {
        PreviewHandler::catch(|| {
            self.this.ui(|inner| {
                if let Some(ui) = inner.ui_mut() {
                    hwnd::set_focus_hwnd(ui.host_hwnd());
                }
            });
            Ok(())
        })
    }

    fn QueryFocus(&self) -> windows::core::Result<HWND> {
        PreviewHandler::catch(|| {
            let mut hwnd = HWND::default();
            self.this.ui(|_| {
                hwnd = hwnd::get_focus_hwnd();
            });
            Ok(hwnd)
        })
    }

    fn TranslateAccelerator(&self, pmsg: *const MSG) -> windows::core::Result<()> {
        PreviewHandler::catch(|| {
            let frame = self.this.inner.lock().ok().and_then(|g| g.frame.clone());
            if let Some(frame) = frame {
                unsafe {
                    let hr = (Interface::vtable(&frame).TranslateAccelerator)(
                        Interface::as_raw(&frame),
                        pmsg,
                    );
                    if hr == S_OK {
                        Ok(())
                    } else {
                        Err(windows::core::Error::from(hr))
                    }
                }
            } else {
                Err(windows::core::Error::from(S_FALSE))
            }
        })
    }
}

impl IOleWindow_Impl for PreviewHandler_Impl {
    fn GetWindow(&self) -> windows::core::Result<HWND> {
        PreviewHandler::catch(|| {
            let mut hwnd = HWND::default();
            let marshal = self.this.marshal_hwnd;
            self.this.ui(|inner| {
                hwnd = inner.host_hwnd();
                if !hwnd::hwnd_valid(hwnd) {
                    hwnd = marshal;
                }
            });
            if hwnd::hwnd_valid(hwnd) {
                Ok(hwnd)
            } else {
                Err(E_FAIL.into())
            }
        })
    }

    fn ContextSensitiveHelp(
        &self,
        _fentermode: windows::Win32::Foundation::BOOL,
    ) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IObjectWithSite_Impl for PreviewHandler_Impl {
    fn SetSite(&self, punksite: Option<&IUnknown>) -> windows::core::Result<()> {
        PreviewHandler::catch(|| {
            if let Ok(mut g) = self.this.inner.lock() {
                g.site = punksite.cloned();
                g.frame = punksite.and_then(|s| s.cast::<IPreviewHandlerFrame>().ok());
            }
            Ok(())
        })
    }

    fn GetSite(&self, riid: *const GUID, ppvsite: *mut *mut c_void) -> windows::core::Result<()> {
        PreviewHandler::catch(|| {
            if ppvsite.is_null() {
                return Err(E_POINTER.into());
            }
            unsafe {
                *ppvsite = std::ptr::null_mut();
            }
            let site = self.this.inner.lock().ok().and_then(|g| g.site.clone());
            let Some(site) = site else {
                return Err(E_FAIL.into());
            };
            unsafe { site.query(riid, ppvsite).ok() }
        })
    }
}

impl IPreviewHandlerVisuals_Impl for PreviewHandler_Impl {
    fn SetBackgroundColor(
        &self,
        color: windows::Win32::Foundation::COLORREF,
    ) -> windows::core::Result<()> {
        PreviewHandler::catch(|| {
            if let Ok(mut g) = self.this.inner.lock() {
                g.background = color.0;
            }
            Ok(())
        })
    }

    fn SetFont(&self, _plf: *const LOGFONTW) -> windows::core::Result<()> {
        Ok(())
    }

    fn SetTextColor(
        &self,
        color: windows::Win32::Foundation::COLORREF,
    ) -> windows::core::Result<()> {
        PreviewHandler::catch(|| {
            if let Ok(mut g) = self.this.inner.lock() {
                g.text = color.0;
            }
            Ok(())
        })
    }
}

fn guess_extension(data: &[u8]) -> String {
    if data.len() >= 4 && u32::from_le_bytes([data[0], data[1], data[2], data[3]]) == 0x46546C67 {
        return ".glb".into();
    }
    if data.len() >= 5
        && data[0] == b's'
        && data[1] == b'o'
        && data[2] == b'l'
        && data[3] == b'i'
        && data[4] == b'd'
    {
        return ".stl".into();
    }
    if data.len() >= 3 && data[0] == b'p' && data[1] == b'l' && data[2] == b'y' {
        return ".ply".into();
    }
    if !data.is_empty() && data[0] == b'{' {
        return ".gltf".into();
    }
    ".bin".into()
}

fn uuid_simple() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{t:x}")
}
