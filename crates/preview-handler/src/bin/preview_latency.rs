//! Measures Explorer preview load latency the same way prevhost.exe does:
//! create the native host, attach WebView2, wait until the React shell posts `ui`.
//!
//! Warm file-to-file switches (Unload + DoPreview with a parked controller)
//! must stay under `--fail-above-ms` (default 1000).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use nexus3d_preview_handler::{prewarm, PreviewUi, ShadingMode};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, PeekMessageW, RegisterClassExW, ShowWindow,
    TranslateMessage, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, MSG, PM_REMOVE, SW_SHOW,
    WINDOW_EX_STYLE, WM_DESTROY, WNDCLASSEXW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};

struct Args {
    ui_root: Option<PathBuf>,
    check_file: Option<PathBuf>,
    timeout: Duration,
    fail_above: Duration,
    json: bool,
}

fn parse_args() -> Args {
    let mut ui_root = None;
    let mut check_file = None;
    let mut timeout = Duration::from_millis(15_000);
    let mut fail_above = Duration::from_millis(1_000);
    let mut json = false;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--ui-root" => {
                i += 1;
                ui_root = args.get(i).map(PathBuf::from);
            }
            "--check-file" => {
                i += 1;
                check_file = args.get(i).map(PathBuf::from);
            }
            "--timeout-ms" => {
                i += 1;
                timeout = Duration::from_millis(
                    args.get(i).and_then(|s| s.parse().ok()).unwrap_or(15_000),
                );
            }
            "--fail-above-ms" => {
                i += 1;
                fail_above = Duration::from_millis(
                    args.get(i).and_then(|s| s.parse().ok()).unwrap_or(1_000),
                );
            }
            "--json" => json = true,
            other => {
                eprintln!("unknown argument: {other}");
            }
        }
        i += 1;
    }
    Args {
        ui_root,
        check_file,
        timeout,
        fail_above,
        json,
    }
}

fn main() {
    let args = parse_args();
    if let Some(root) = &args.ui_root {
        std::env::set_var("NEXUS_PREVIEW_UI_ROOT", root);
    } else {
        let dist = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../dist");
        if dist.is_dir() {
            std::env::set_var("NEXUS_PREVIEW_UI_ROOT", &dist);
        }
    }

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    println!("Explorer preview latency bench starting...");
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let parent = create_parent_window();
    let fixtures = write_fixtures();
    prewarm();

    let mut report = serde_json::json!({
        "failAboveMs": args.fail_above.as_millis(),
        "uiRoot": std::env::var("NEXUS_PREVIEW_UI_ROOT").ok(),
        "runs": []
    });

    let cold = measure_preview(parent, &fixtures.image_a, args.timeout, "cold-image");
    push_run(&mut report, &cold);

    // Drop of the cold run parks the controller. This is Explorer's Unload +
    // DoPreview path when the user clicks the next file.
    let warm = measure_preview(parent, &fixtures.image_b, args.timeout, "warm-image");
    push_run(&mut report, &warm);

    let model = measure_preview(parent, &fixtures.model, args.timeout, "warm-model");
    push_run(&mut report, &model);

    let controls_ok = verify_model_controls(parent, &fixtures.model, args.timeout);
    report["controlsOk"] = serde_json::json!(controls_ok);

    let (same_a_ok, same_a_detail) =
        verify_fetch(parent, &fixtures.same_name_a, Some("folder-one"), args.timeout);
    let (cross_folder_ok, cross_folder_detail) =
        verify_fetch(parent, &fixtures.same_name_b, Some("folder-two"), args.timeout);
    let (extra_ok, extra_detail) = if let Some(extra) = &args.check_file {
        verify_fetch(parent, &extra.to_string_lossy(), None, args.timeout)
    } else {
        (true, "skipped".to_string())
    };
    let cross_ok = same_a_ok && cross_folder_ok && extra_ok;
    report["crossFolderOk"] = serde_json::json!(cross_ok);
    report["crossFolderDetail"] = serde_json::json!({
        "folderA": same_a_detail,
        "folderB": cross_folder_detail,
        "extra": extra_detail
    });

    let warm_ok = warm
        .ui_ms
        .map(|ms| ms < args.fail_above.as_millis())
        .unwrap_or(false);
    let model_ok = model
        .ui_ms
        .map(|ms| ms < args.fail_above.as_millis())
        .unwrap_or(false);
    report["ok"] = serde_json::json!(warm_ok && model_ok && controls_ok && cross_ok);

    if args.json {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    } else {
        println!("Explorer preview latency");
        println!("  fail-above: {} ms", args.fail_above.as_millis());
        for run in report["runs"].as_array().unwrap() {
            println!(
                "  {:<12} ready={}ms ui={}ms boot={} readyFlag={} uiFlag={}",
                run["name"].as_str().unwrap_or("?"),
                fmt_ms(run["readyMs"].as_u64()),
                fmt_ms(run["uiMs"].as_u64()),
                run["boot"].as_bool().unwrap_or(false),
                run["ready"].as_bool().unwrap_or(false),
                run["ui"].as_bool().unwrap_or(false)
            );
        }
        println!(
            "  3d-controls  {}",
            if controls_ok { "ok" } else { "FAILED" }
        );
        println!(
            "  cross-folder {} (A: {} | B: {} | extra: {})",
            if cross_ok { "ok" } else { "FAILED" },
            same_a_detail,
            cross_folder_detail,
            extra_detail
        );
        if warm_ok && model_ok && controls_ok && cross_ok {
            println!(
                "PASS: warm image, model, and cross-folder fetch loaded under {} ms",
                args.fail_above.as_millis()
            );
        } else {
            println!(
                "FAIL: warm UI did not load under {} ms, 3D controls failed, or cross-folder fetch failed",
                args.fail_above.as_millis()
            );
        }
    }

    std::process::exit(if warm_ok && model_ok && controls_ok && cross_ok {
        0
    } else {
        1
    });
}

fn verify_model_controls(parent: HWND, path: &str, timeout: Duration) -> bool {
    let mut ui = create_ui(parent);
    ui.load_asset_path(Some(path));
    if !wait_ui(&mut ui, timeout) {
        return false;
    }
    ui.execute_preview_script(
        r#"try { chrome.webview.postMessage(JSON.stringify({type:'nexus-3d',command:'shading',value:'wireframe'})); } catch (e) {}"#,
    );
    let deadline = Instant::now() + Duration::from_millis(2_000);
    let ptr = &mut *ui as *mut PreviewUi;
    while Instant::now() < deadline {
        pump();
        unsafe {
            (*ptr).pump_webview_messages();
        }
        if unsafe { (*ptr).current_shading() } == ShadingMode::Wireframe {
            drop(ui);
            return true;
        }
    }
    let ok = ui.current_shading() == ShadingMode::Wireframe;
    drop(ui);
    ok
}

fn verify_fetch(
    parent: HWND,
    path: &str,
    expected_text: Option<&str>,
    timeout: Duration,
) -> (bool, String) {
    let mut ui = create_ui(parent);
    let started = Instant::now();
    ui.load_asset_path(Some(path));
    if !wait_ui(&mut ui, timeout) {
        drop(ui);
        return (false, "ui timeout".to_string());
    }
    let ui_ms = started.elapsed().as_millis();
    ui.execute_preview_script(
        r#"(async () => {
          const info = window.__NEXUS_EXPLORER_PREVIEW__;
          try {
            const url = info && info.assetUrl;
            const res = await fetch(url);
            const buf = await res.arrayBuffer();
            const text = buf.byteLength <= 64 ? new TextDecoder().decode(buf) : '';
            chrome.webview.postMessage(JSON.stringify({
              type: 'nexus-preview',
              command: 'error',
              payload: { message: 'PROBE_RESULT:ok status=' + res.status + ' bytes=' + buf.byteLength + ' text=' + text + ' url=' + url }
            }));
          } catch (e) {
            chrome.webview.postMessage(JSON.stringify({
              type: 'nexus-preview',
              command: 'error',
              payload: { message: 'PROBE_RESULT:err ' + (e && e.message ? e.message : String(e)) + ' url=' + (info && info.assetUrl) }
            }));
          }
        })();"#,
    );
    let deadline = Instant::now() + Duration::from_millis(5_000);
    let ptr = &mut *ui as *mut PreviewUi;
    while Instant::now() < deadline {
        pump();
        unsafe {
            (*ptr).pump_webview_messages();
        }
        if let Some(msg) = unsafe { (*ptr).last_preview_error() } {
            if let Some(rest) = msg.strip_prefix("PROBE_RESULT:") {
                let text_ok = match expected_text {
                    Some(exp) => rest.contains(&format!("text={exp} ")),
                    None => true,
                };
                let ok = rest.starts_with("ok ")
                    && rest.contains("status=200")
                    && !rest.contains("bytes=0")
                    && text_ok;
                let detail = format!("{rest} ui={ui_ms}ms");
                drop(ui);
                return (ok, detail);
            }
        }
    }
    let detail = ui
        .last_preview_error()
        .map(|s| s.to_string())
        .unwrap_or_else(|| "probe timeout".to_string());
    drop(ui);
    (false, detail)
}

struct Run {
    name: String,
    boot: bool,
    ready: bool,
    ui: bool,
    ready_ms: Option<u128>,
    ui_ms: Option<u128>,
}

fn measure_preview(parent: HWND, path: &str, timeout: Duration, name: &str) -> Run {
    let mut ui = create_ui(parent);
    let started = Instant::now();
    ui.load_asset_path(Some(path));
    let ok = wait_ui(&mut ui, timeout);
    let metrics = ui.load_metrics();
    let elapsed = started.elapsed().as_millis();
    drop(ui);
    Run {
        name: name.to_string(),
        boot: metrics.boot,
        ready: metrics.ready,
        ui: metrics.ui || ok,
        ready_ms: metrics
            .ready_ms
            .or(if metrics.ready { Some(elapsed) } else { None }),
        ui_ms: metrics.ui_ms.or(if ok { Some(elapsed) } else { None }),
    }
}

fn wait_ui(ui: &mut PreviewUi, timeout: Duration) -> bool {
    // The Win32 wndproc mutates PreviewUi through GWLP_USERDATA while this
    // function holds a &mut. Read through a raw pointer so the wait is not
    // optimized as a loop on a cached `false`.
    let ptr = ui as *mut PreviewUi;
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        pump();
        if unsafe { (*ptr).is_explorer_ui_ready() } {
            return true;
        }
    }
    unsafe { (*ptr).is_explorer_ui_ready() }
}

fn create_ui(parent: HWND) -> Box<PreviewUi> {
    let area = RECT {
        left: 0,
        top: 0,
        right: 640,
        bottom: 480,
    };
    PreviewUi::create(parent, area).expect("failed to create preview UI")
}

fn push_run(report: &mut serde_json::Value, run: &Run) {
    report["runs"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "name": run.name,
            "boot": run.boot,
            "ready": run.ready,
            "ui": run.ui,
            "readyMs": run.ready_ms,
            "uiMs": run.ui_ms
        }));
}

fn fmt_ms(value: Option<u64>) -> String {
    value.map(|v| v.to_string()).unwrap_or_else(|| "-".into())
}

fn pump() {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_DESTROY {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn create_parent_window() -> HWND {
    unsafe {
        let class = windows::core::w!("NexusPreviewLatencyHost");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(bench_proc),
            lpszClassName: class,
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            windows::core::w!("Nexus preview latency"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            640,
            480,
            None,
            None,
            None,
            None,
        )
        .expect("CreateWindowExW");
        let _ = ShowWindow(hwnd, SW_SHOW);
        hwnd
    }
}

unsafe extern "system" fn bench_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_DESTROY {
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

struct Fixtures {
    image_a: String,
    image_b: String,
    model: String,
    same_name_a: String,
    same_name_b: String,
}

fn write_fixtures() -> Fixtures {
    let dir = std::env::temp_dir().join(format!("nexus-preview-latency-{}", std::process::id()));
    let sub = dir.join("nested_folder");
    let _ = std::fs::create_dir_all(&sub);
    let image_a = dir.join("a.png");
    let image_b = dir.join("b.png");
    let model = dir.join("cube.obj");
    let same_name_a = dir.join("same.txt");
    let same_name_b = sub.join("same.txt");
    std::fs::write(&image_a, TINY_PNG).unwrap();
    std::fs::write(&image_b, TINY_PNG).unwrap();
    std::fs::write(
        &model,
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nf 1 2 3\nf 1 3 4\n",
    )
    .unwrap();
    std::fs::write(&same_name_a, "folder-one").unwrap();
    std::fs::write(&same_name_b, "folder-two").unwrap();
    Fixtures {
        image_a: image_a.to_string_lossy().into_owned(),
        image_b: image_b.to_string_lossy().into_owned(),
        model: model.to_string_lossy().into_owned(),
        same_name_a: same_name_a.to_string_lossy().into_owned(),
        same_name_b: same_name_b.to_string_lossy().into_owned(),
    }
}

const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00,
    0x00, 0x00, 0x03, 0x00, 0x01, 0x00, 0x05, 0xFE, 0xD4, 0xEF, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

#[allow(dead_code)]
fn _keep_path(_: &Path) {}
