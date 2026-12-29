use super::*;

// Never move Explorer windows or change the user's wallpaper or icons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Shell {
    desktop: HWND,
    view: HWND,
    worker: HWND,
}

fn pid(h: HWND) -> u32 {
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut id)) };
    id
}

impl Shell {
    fn find(progman: HWND) -> Self {
        unsafe {
            let owner = pid(progman);
            if owner == 0 {
                return Self::default();
            }
            let mut desktop = progman;
            // Classic desktops can have the icon view in a top-level WorkerW.
            for _ in 0..64 {
                if pid(desktop) == owner && IsWindowVisible(desktop).as_bool() {
                    if let Ok(view) = FindWindowExW(Some(desktop), None, w!("SHELLDLL_DefView"), None) {
                        // Raised Win11 desktop: the worker and layered icon view are
                        // siblings. The wallpaper must be a layered sibling too.
                        let raised = desktop == progman && GetWindowLongPtrW(desktop, GWL_EXSTYLE) as u32 & WS_EX_NOREDIRECTIONBITMAP.0 != 0;
                        let worker = if raised { FindWindowExW(Some(desktop), Some(view), w!("WorkerW"), None) } else { FindWindowExW(None, Some(desktop), w!("WorkerW"), None) }
                            .ok()
                            .filter(|&w| pid(w) == owner && IsWindowVisible(w).as_bool() && FindWindowExW(Some(w), None, w!("SHELLDLL_DefView"), None).is_err())
                            .unwrap_or_default();
                        return Self { desktop, view, worker };
                    }
                }
                let Ok(next) = FindWindowExW(None, (desktop != progman).then_some(desktop), w!("WorkerW"), None) else { break };
                if next == progman {
                    break;
                }
                desktop = next;
            }
            Self { desktop: progman, ..Default::default() }
        }
    }

    pub(super) fn inspect(start: bool, allow_split: bool) -> Self {
        thread_local! { static LAST: std::cell::Cell<Option<Shell>> = const { std::cell::Cell::new(None) }; }

        unsafe {
            let progman = GetShellWindow();
            if progman.is_invalid() {
                return Self::default();
            }
            let shell = Self::find(progman);
            let changed = LAST.with(|last| last.replace(Some(shell)).is_some_and(|prev| prev != shell));
            if allow_split && (changed || start) && shell.worker.is_invalid() && FindWindowW(w!("Progman"), None).ok() == Some(progman) {
                // Explorer's desktop split request. Do not block on a hung shell.
                let _ = SendMessageTimeoutW(progman, 0x052C, WPARAM(0xD), LPARAM(1), SMTO_ABORTIFHUNG, 200, None);
                return Self::find(progman);
            }
            shell
        }
    }

    fn placement(self) -> Option<(HWND, HWND)> {
        if self.worker.is_invalid() {
            None
        } else if unsafe { GetParent(self.worker) }.ok() == Some(self.desktop) && unsafe { GetWindowLongPtrW(self.worker, GWL_STYLE) as u32 } & WS_CHILD.0 != 0 {
            Some((self.desktop, self.view))
        } else {
            Some((self.worker, HWND_TOP))
        }
    }
}

pub(super) struct Window(pub(super) HWND, Shell, bool, bool);
impl Drop for Window {
    fn drop(&mut self) {
        if pid(self.0) == std::process::id() {
            win::destroy(util::id(self.0))
        }
    }
}

impl Window {
    pub(super) fn child_probe(m: &Monitor, parent: HWND) -> Result<Self> {
        let shell = Shell { worker: parent, ..Default::default() };
        Self::create(m, shell, Some(parent), false)
    }

    pub(super) fn test(handle: HWND) -> Self {
        Self(handle, Shell::default(), false, false)
    }

    // HWND_BOTTOM can put a wallpaper *behind* the opaque desktop. Keep the
    // fallback group immediately above Explorer, below normal app windows.
    fn after(&self) -> HWND {
        unsafe {
            if self.2 {
                return self.1.placement().unwrap().1;
            }
            if self.3 || self.1.desktop.is_invalid() {
                return HWND_BOTTOM;
            }
            let Ok(prev) = GetWindow(self.1.desktop, GW_HWNDPREV) else {
                return HWND_BOTTOM;
            };
            if GetWindowLongPtrW(prev, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 {
                return HWND_BOTTOM;
            }
            prev
        }
    }

    pub(super) fn maintain(&self, shell: Shell) -> bool {
        if shell != self.1 || pid(self.0) != std::process::id() {
            return false;
        }
        unsafe {
            if self.2 && GetParent(self.0).ok() != shell.placement().map(|x| x.0) {
                return false;
            }
            let mut anchor = self.after();
            if anchor == HWND_BOTTOM || anchor == HWND_TOP && self.2 {
                return IsWindowVisible(self.0).as_bool();
            }
            // Multiple monitors share a parent. Treat contiguous Ember surfaces
            // as one group to avoid churning their Z order every refresh.
            let mut sibling = if self.2 { GetWindow(anchor, GW_HWNDNEXT).ok() } else { Some(anchor) };
            for _ in 0..32 {
                let Some(h) = sibling else { break };
                if h == self.0 && IsWindowVisible(h).as_bool() {
                    return true;
                }
                if h.is_invalid() || pid(h) != std::process::id() || GetPropW(h, w!("EmberSurface")).is_invalid() {
                    break;
                }
                sibling = GetWindow(h, if self.2 { GW_HWNDNEXT } else { GW_HWNDPREV }).ok();
            }
            if anchor == self.0 {
                anchor = HWND_BOTTOM;
            }
            SetWindowPos(self.0, Some(anchor), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER).is_ok()
        }
    }

    pub(super) fn create(m: &Monitor, shell: Shell, parent: Option<HWND>, show: bool) -> Result<Self> {
        unsafe {
            let mut pt = POINT { x: m.x, y: m.y };
            if let Some(p) = parent {
                windows::Win32::Graphics::Gdi::ScreenToClient(p, &mut pt).ok()?;
            }
            let mut window = Self(
                CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                    win::CLASS,
                    w!("Ember background"),
                    if parent.is_some() { WS_CHILD } else { WS_POPUP },
                    pt.x,
                    pt.y,
                    m.w,
                    m.h,
                    parent,
                    None,
                    Some(GetModuleHandleW(None)?.into()),
                    None,
                )?,
                shell,
                parent.is_some(),
                false,
            );
            SetLayeredWindowAttributes(window.0, COLORREF(0), 255, LWA_ALPHA)?;
            let _ = SetPropW(window.0, w!("EmberSurface"), Some(HANDLE(1 as _)));
            let _ = SetPropW(window.0, w!("NonRudeHWND"), Some(HANDLE(1 as _)));
            let after = window.after();
            let flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER | if show { SWP_SHOWWINDOW } else { SET_WINDOW_POS_FLAGS(0) };
            let position = |h, anchor| SetWindowPos(h, Some(anchor), pt.x, pt.y, m.w, m.h, flags);
            if let Err(err) = position(window.0, if after == window.0 { HWND_BOTTOM } else { after }) {
                // A process on a restricted desktop may be unable to reference a foreign
                // window for z-order. Retain the nonactivating surface at the bottom.
                if parent.is_some() || after == HWND_BOTTOM {
                    return Err(err);
                }
                position(window.0, HWND_BOTTOM)?;
                window.3 = true;
            }
            Ok(window)
        }
    }
}

pub(super) fn host(m: &Monitor, shell: Shell, show: bool) -> Result<Window> {
    let mut reason = String::from("no split desktop");
    if let Some((parent, _)) = shell.placement() {
        match Window::create(m, shell, Some(parent), show) {
            Ok(window) => return Ok(window),
            Err(e) => reason = e.to_string(),
        }
    }
    if show {
        let _ = std::fs::write(util::data_dir().join("ember-fallback.txt"), reason);
    }
    Window::create(m, shell, None, show)
}

impl Window {
    pub(super) fn mode(&self) -> &'static str {
        if self.3 {
            "bottom"
        } else if !self.2 {
            "popup"
        } else if self.1.placement().unwrap().0 == self.1.desktop {
            "raised"
        } else {
            "classic"
        }
    }
}
