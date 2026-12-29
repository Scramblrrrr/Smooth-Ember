//! A short-lived WebView2 in its own STA and profile. No application-wide
//! handlers, native message bridge, or access to other browser profiles.
use serde_json::Value;
use std::{
    cell::Cell,
    rc::Rc,
    sync::mpsc::{channel, Receiver},
    time::{Duration, Instant},
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{w, Interface, Result as WinResult, BOOL, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::{ERROR_TIMEOUT, E_ABORT, E_FAIL, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        System::{Com::*, LibraryLoader::GetModuleHandleW},
        UI::WindowsAndMessaging::*,
    },
};

const SCRIPT: &str = include_str!("connection/usage.js");
const BACKGROUND: &str = "https://cursor.com/robots.txt";
type Metrics = (Value, Value);

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
struct Controller(ICoreWebView2Controller);
impl Drop for Controller {
    fn drop(&mut self) {
        let _ = unsafe { self.0.Close() };
    }
}
struct Dialog {
    hwnd: HWND,
    until: Instant,
}
impl Drop for Dialog {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(Some(self.hwnd)).as_bool() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}
impl Dialog {
    fn pump(&self, wait: u32) -> WinResult<()> {
        unsafe {
            if Instant::now() >= self.until {
                return Err(ERROR_TIMEOUT.to_hresult().into());
            }
            MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            let mut msg = MSG::default();
            for _ in 0..64 {
                if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    break;
                }
                if msg.message == WM_QUIT {
                    return Err(E_ABORT.into());
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if !IsWindow(Some(self.hwnd)).as_bool() {
                return Err(E_ABORT.into());
            }
        }
        Ok(())
    }

    fn receive<T>(&self, rx: Receiver<WinResult<T>>) -> WinResult<T> {
        let limit = Instant::now() + Duration::from_secs(15);
        loop {
            match rx.try_recv() {
                Ok(value) => return value,
                Err(std::sync::mpsc::TryRecvError::Empty) if Instant::now() < limit => self.pump(100)?,
                Err(std::sync::mpsc::TryRecvError::Empty) => return Err(ERROR_TIMEOUT.to_hresult().into()),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return Err(E_FAIL.into()),
            }
        }
    }
}

fn host(url: &str) -> Option<&str> {
    let name = url.strip_prefix("https://")?.split(['/', '?', '#']).next()?;
    (!name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')).then_some(name)
}

fn approved(url: &str, interactive: bool) -> bool {
    if !interactive {
        return url == BACKGROUND;
    }
    let path = url.split(['?', '#']).next().unwrap_or_default();
    path == "https://cursor.com/dashboard" || path.starts_with("https://cursor.com/dashboard/")
}

// Rebuild the result from validated primitive fields even if the page has
// modified its JavaScript environment. Never propagate arbitrary nested data.
fn sanitized(text: &str) -> Option<Metrics> {
    if text.len() > 2048 {
        return None;
    }
    let (cursor, grok): Metrics = serde_json::from_str(text).ok()?;
    fn number(value: &Value, max: f64) -> Option<f64> {
        let n = value.as_f64().or_else(|| {
            let s = value.as_str()?;
            (s.len() <= 28 && s.bytes().all(|b| b.is_ascii_digit() || b == b'.')).then(|| s.parse().ok()).flatten()
        })?;
        (0.0..=max).contains(&n).then_some(n)
    }
    fn copy(from: &Value, to: &mut Value, keys: &[&str]) {
        for &k in keys {
            let v = &from[k];
            let valid = match k {
                "isUnified" | "hasNonZeroIncludedLimit" | "includedLimitZero" | "usesPooledEnterpriseAllowance" => v.is_boolean(),
                "used" | "limit" => number(v, 1e12).is_some(),
                "totalPercentUsed" | "apiPercentUsed" | "autoPercentUsed" | "usagePercent" => number(v, 100.0).is_some(),
                _ => {
                    number(v, 1e16).is_some() || v.as_str().is_some_and(|s| (20..=35).contains(&s.len()) && s.as_bytes()[10] == b'T' && s.bytes().all(|b| b.is_ascii_digit() || b"-+:TZ.".contains(&b)))
                }
            };
            if valid {
                to[k] = v.clone();
            }
        }
    }
    let mut a = serde_json::json!({});
    let mut b = serde_json::json!({});
    let mut p = serde_json::json!({});
    copy(&cursor["individualUsage"]["plan"], &mut p, &["totalPercentUsed", "autoPercentUsed", "apiPercentUsed", "used", "limit"]);
    let has_plan = ["totalPercentUsed", "autoPercentUsed", "apiPercentUsed"].iter().any(|&k| !p[k].is_null()) || !p["used"].is_null() && number(&p["limit"], 1e12).is_some_and(|n| n > 0.0);
    if has_plan {
        a["individualUsage"] = serde_json::json!({"plan": p});
        copy(&cursor, &mut a, &["billingCycleStart", "billingCycleEnd", "isUnified"]);
    }
    copy(
        &grok,
        &mut b,
        &["usagePercent", "nextResetTimestampUtc", "currentPeriodStart", "hasNonZeroIncludedLimit", "includedLimitZero", "usesPooledEnterpriseAllowance", "sandTrialExpiresAt", "isUnified"],
    );
    (has_plan || !b["usagePercent"].is_null()).then_some((a, b))
}

// Smooth's general worker helper enters the MTA. WebView2 requires the STA
// on the thread that owns its window, callbacks, and message pump.
pub fn spawn(task: impl FnOnce() + Send + 'static) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new().name("cursor-dashboard".into()).spawn(task)
}

fn describe(stage: &str, err: windows::core::Error) -> String {
    let code = err.code();
    if code == E_ABORT {
        "Cursor connection cancelled".into()
    } else if code == ERROR_TIMEOUT.to_hresult() {
        format!("{stage} timed out. Try again.")
    } else if stage == "WebView2 startup" && code.0 as u32 == 0x80070002 {
        "WebView2 runtime missing. Install Microsoft Edge WebView2.".into()
    } else if stage == "Cursor session" && code == E_FAIL {
        "Cursor returned no usage. Sign in again.".into()
    } else {
        format!("{stage} failed (0x{:08X})", code.0)
    }
}

pub fn run(interactive: bool) -> std::result::Result<Metrics, String> {
    let dir = smooth_platform::util::data_dir().join("CursorLink");
    let mut stage = "Cursor startup";
    unsafe { with_webview(interactive, &dir, &mut stage, |dialog, controller, view, stage| dashboard(dialog, controller, view, stage, interactive)) }.map_err(|e| describe(stage, e))
}

unsafe extern "system" fn dialog_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, msg, w, l)
}

unsafe fn with_webview<T>(
    interactive: bool,
    dir: &std::path::Path,
    stage: &mut &'static str,
    visit: impl FnOnce(&Dialog, &Controller, &ICoreWebView2, &mut &'static str) -> WinResult<T>,
) -> WinResult<T> {
    *stage = "Cursor thread setup";
    CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    let _sta = Apartment;
    *stage = "Cursor window";
    let instance = HINSTANCE(GetModuleHandleW(None)?.0);
    let class = w!("Smooth.Ember.CursorLink");
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(dialog_proc), lpszClassName: class, hInstance: instance, ..Default::default() });
    let hwnd = CreateWindowExW(Default::default(), class, w!("Smooth · Cursor · Connecting"), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 980, 740, None, None, Some(instance), None)?;
    let dialog = Dialog { hwnd, until: Instant::now() + Duration::from_secs(if interactive { 300 } else { 30 }) };
    if interactive {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    *stage = "WebView2 startup";
    let (tx, rx) = channel();
    let created = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |status, env| {
        let _ = tx.send(status.and_then(|_| env.ok_or_else(|| E_FAIL.into())));
        Ok(())
    }));
    CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &HSTRING::from(dir.as_os_str()), None, &created)?;
    let env = dialog.receive(rx)?;
    *stage = "WebView2 controller";
    let (tx, rx) = channel();
    let created = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |status, controller| {
        let _ = tx.send(status.and_then(|_| controller.ok_or_else(|| E_FAIL.into())));
        Ok(())
    }));
    env.CreateCoreWebView2Controller(hwnd, &created)?;
    let controller = Controller(dialog.receive(rx)?);
    let view = controller.0.CoreWebView2()?;
    *stage = "WebView2 settings";
    let settings = view.Settings()?;
    settings.SetAreHostObjectsAllowed(false)?;
    settings.SetIsWebMessageEnabled(false)?;
    settings.SetAreDevToolsEnabled(false)?;
    settings.SetAreDefaultContextMenusEnabled(false)?;
    settings.SetAreDefaultScriptDialogsEnabled(false)?;
    if let Ok(s) = settings.cast::<ICoreWebView2Settings4>() {
        s.SetIsPasswordAutosaveEnabled(false)?;
        s.SetIsGeneralAutofillEnabled(false)?;
    }
    let mut token = 0;
    view.add_NewWindowRequested(
        &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
            if let Some(a) = args {
                a.SetHandled(true)?;
            }
            Ok(())
        })),
        &mut token,
    )?;
    if let Ok(v) = view.cast::<ICoreWebView2_4>() {
        v.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(|_, args| {
                if let Some(a) = args {
                    a.SetCancel(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    let mut bounds = RECT::default();
    GetClientRect(hwnd, &mut bounds)?;
    controller.0.SetBounds(bounds)?;
    controller.0.SetIsVisible(interactive)?;
    visit(&dialog, &controller, &view, stage)
}

unsafe fn script(dialog: &Dialog, view: &ICoreWebView2, source: &str) -> WinResult<String> {
    let (tx, rx) = channel();
    let done = ExecuteScriptCompletedHandler::create(Box::new(move |status, result| {
        let _ = tx.send(status.map(|_| result));
        Ok(())
    }));
    view.ExecuteScript(&HSTRING::from(source), &done)?;
    dialog.receive(rx)
}

unsafe fn dashboard(dialog: &Dialog, controller: &Controller, view: &ICoreWebView2, stage: &mut &'static str, interactive: bool) -> WinResult<Metrics> {
    *stage = "Cursor navigation";
    let hwnd = dialog.hwnd;
    let mut token = 0;
    let ready = Rc::new(Cell::new(false));
    let start = ready.clone();
    let failed = Rc::new(Cell::new(None));
    let reset = failed.clone();
    view.add_NavigationStarting(
        &NavigationStartingEventHandler::create(Box::new(move |_, args| {
            if let Some(a) = args {
                let mut url = PWSTR::null();
                a.Uri(&mut url)?;
                let url = CoTaskMemPWSTR::from(url).to_string();
                if host(&url).is_none() || !interactive && !approved(&url, false) {
                    a.SetCancel(true)?;
                } else {
                    start.set(false);
                    reset.set(None);
                }
            }
            Ok(())
        })),
        &mut token,
    )?;
    if interactive {
        view.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |sender, _| {
                if let Some(v) = sender {
                    let mut url = PWSTR::null();
                    v.Source(&mut url)?;
                    let url = CoTaskMemPWSTR::from(url).to_string();
                    let caption = format!("{} · Smooth · Cursor", host(&url).unwrap_or("Connecting"));
                    let _ = SetWindowTextW(hwnd, &HSTRING::from(caption));
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    let complete = ready.clone();
    let report = failed.clone();
    view.add_NavigationCompleted(
        &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
            let mut ok = BOOL::default();
            if let Some(a) = args {
                a.IsSuccess(&mut ok)?;
                if !ok.as_bool() {
                    let mut status = COREWEBVIEW2_WEB_ERROR_STATUS(0);
                    a.WebErrorStatus(&mut status)?;
                    if status != COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
                        report.set(Some(status));
                    }
                }
            }
            complete.set(ok.as_bool());
            Ok(())
        })),
        &mut token,
    )?;
    let mut bounds = RECT::default();
    GetClientRect(hwnd, &mut bounds)?;
    view.Navigate(if interactive { w!("https://cursor.com/dashboard/spending") } else { w!("https://cursor.com/robots.txt") })?;
    let mut next = Instant::now();
    let mut empty_since = None;
    loop {
        dialog.pump(100)?;
        if interactive {
            let mut r = RECT::default();
            GetClientRect(hwnd, &mut r)?;
            if r != bounds && r.right > 0 && r.bottom > 0 {
                controller.0.SetBounds(r)?;
                bounds = r;
            }
        }
        if let Some(status) = failed.get() {
            *stage = match status {
                COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED => "Cursor DNS lookup",
                COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT | COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED => "Cursor network connection",
                _ => "Cursor page load",
            };
            return Err(E_FAIL.into());
        }
        if !ready.get() || Instant::now() < next {
            continue;
        }
        next = Instant::now() + Duration::from_millis(350);
        let mut url = PWSTR::null();
        view.Source(&mut url)?;
        if !approved(&CoTaskMemPWSTR::from(url).to_string(), interactive) {
            *stage = "Cursor sign-in";
            empty_since = None;
            continue;
        }
        *stage = "Cursor usage request";
        let result = script(dialog, view, SCRIPT)?;
        if !ready.get() || result == "null" {
            continue;
        }
        if let Some(metrics) = sanitized(&result) {
            return Ok(metrics);
        }
        // Allow the site to redirect an unsigned visitor to its sign-in form.
        // Rechecking the cached result never sends another network request.
        if !interactive || empty_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(6) {
            *stage = "Cursor session";
            return Err(E_FAIL.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Intercept all resource requests before navigation in a fresh, hidden
    // test profile. Exercise actual navigation events, redirects, fetch, the
    // text/plain refresh document and the native message loop without signing in.
    unsafe fn offline_responses(view: &ICoreWebView2) -> WinResult<()> {
        use windows::Win32::UI::Shell::SHCreateMemStream;
        let env = view.cast::<ICoreWebView2_2>()?.Environment()?;
        view.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
        let mut token = 0;
        view.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                if let Some(a) = args {
                    let mut url = PWSTR::null();
                    a.Request()?.Uri(&mut url)?;
                    let url = CoTaskMemPWSTR::from(url).to_string();
                    let (headers, body) = match url.as_str() {
                        "https://cursor.com/dashboard/spending" => ("text/html", "<script>location.replace('/login')</script>"),
                        "https://cursor.com/login" => ("text/html", "<script>setTimeout(()=>location.replace('/dashboard'),600)</script>"),
                        "https://cursor.com/dashboard" => ("text/html", "<title>Dashboard fixture</title>"),
                        BACKGROUND => ("text/plain", "User-agent: *"),
                        "https://cursor.com/api/usage-summary" => ("application/json", r#"{"individualUsage":{"plan":{"autoPercentUsed":0,"apiPercentUsed":32}}}"#),
                        "https://cursor.com/api/dashboard/get-sand-usage-status" => ("application/json", r#"{"usagePercent":0.248,"nextResetTimestampUtc":"2035-01-01T00:00:00Z"}"#),
                        _ => ("text/plain", "unused"),
                    };
                    let stream = SHCreateMemStream(Some(body.as_bytes())).ok_or(E_FAIL)?;
                    let reply = env.CreateWebResourceResponse(&stream, 200, w!("OK"), &HSTRING::from(format!("Content-Type: {headers}\r\nCache-Control: no-store")))?;
                    a.SetResponse(&reply)?;
                }
                Ok(())
            })),
            &mut token,
        )
    }

    #[test]
    fn errors_identify_the_stage_without_including_browser_data() {
        use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
        assert_eq!(describe("Cursor thread setup", RPC_E_CHANGED_MODE.into()), "Cursor thread setup failed (0x80010106)");
        assert_eq!(describe("Cursor window", E_ABORT.into()), "Cursor connection cancelled");
        assert_eq!(describe("Cursor sign-in", ERROR_TIMEOUT.to_hresult().into()), "Cursor sign-in timed out. Try again.");
        assert_eq!(describe("Cursor session", E_FAIL.into()), "Cursor returned no usage. Sign in again.");
    }

    #[test]
    fn dashboard_thread_can_enter_sta() {
        let (tx, rx) = channel();
        let worker = spawn(move || {
            let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            if result.is_ok() {
                unsafe { CoUninitialize() };
            }
            let _ = tx.send(result);
        })
        .unwrap();
        worker.join().unwrap();
        let hr = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(hr.is_ok(), "WebView2 STA failed with 0x{:08X}", hr.0);
    }
    #[test]
    #[ignore = "opens an invisible WebView2 using a disposable profile and offline fixtures"]
    fn offline_webview_reads_both_cursor_buckets() {
        let profile = std::env::temp_dir().join(format!("ember-webview-test-{}-{}", std::process::id(), smooth_platform::util::now()));
        std::fs::create_dir(&profile).unwrap();
        let (tx, rx) = channel();
        let worker = spawn(move || {
            let mut stage = "Test";
            let result = unsafe {
                (|| -> WinResult<()> {
                    for interactive in [true, false] {
                        // The outer window stays hidden for both paths.
                        with_webview(false, &profile, &mut stage, |dialog, controller, view, stage| {
                            *stage = "Offline dashboard";
                            assert_eq!(script(dialog, view, SCRIPT)?, "null");
                            offline_responses(view)?;
                            let (a, b) = dashboard(dialog, controller, view, stage, interactive)?;
                            assert_eq!(a["individualUsage"]["plan"]["autoPercentUsed"], 0);
                            assert_eq!(a["individualUsage"]["plan"]["apiPercentUsed"], 32);
                            assert_eq!(b["usagePercent"], 0.248);
                            Ok(())
                        })?;
                    }
                    Ok(())
                })()
            };
            let _ = tx.send(result.map_err(|e| describe(stage, e)));
        })
        .unwrap();
        worker.join().unwrap();
        rx.recv().unwrap().unwrap();
    }
    #[test]
    fn cursor_only_accepts_the_expected_origin_and_paths() {
        assert!(approved(BACKGROUND, false));
        assert!(approved("https://cursor.com/dashboard/spending?tab=usage", true));
        for url in ["http://cursor.com/dashboard", "https://cursor.com.attacker.test/dashboard", "https://cursor.com@other.test/dashboard", "https://cursor.com/login"] {
            assert!(!approved(url, true));
            assert!(!approved(url, false));
        }
    }
    #[test]
    fn cursor_returns_only_metrics_and_accepts_partial_results() {
        let raw = r#"[{"individualUsage":{"plan":{"autoPercentUsed":0,"other":42}},"unrelated":"drop"}, {}]"#;
        let (a, _) = sanitized(raw).unwrap();
        assert_eq!(a, serde_json::json!({"individualUsage":{"plan":{"autoPercentUsed":0}}}));
        let (_, b) = sanitized(r#"[{},{"usagePercent":"12.3","nextResetTimestampUtc":"2026-12-31T00:00:00Z","extra":true}]"#).unwrap();
        assert_eq!(b, serde_json::json!({"usagePercent":"12.3","nextResetTimestampUtc":"2026-12-31T00:00:00Z"}));
        assert!(sanitized(r#"[{},{"usagePercent":-1}]"#).is_none());
    }
}
