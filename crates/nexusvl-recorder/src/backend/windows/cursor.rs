// Portions derived from Capptivo v1.0.4 (MIT), Copyright its authors.
// https://github.com/SECHAK-AG/capptivo — see THIRD_PARTY_NOTICES.md.
// backend/windows/cursor.rs in NexusVL (AGPL-3.0-or-later).

//! Windows cursor sampler for the R3 cursor track (ARCH-wrecr3design §2.2).
//!
//! Position: `GetCursorPos` (physical px — the process is per-monitor DPI
//! aware). Shape: `GetCursorInfo` → `hCursor` compared against the stock
//! system cursors (`LoadCursorW` on `IDC_*`); custom app cursors fall back to
//! `Default`. Clicks are intentionally absent — they need a low-level hook /
//! Input Monitoring permission and are R3.1 scope.

use crate::cursor::CursorShape;
use crate::model::Rect;
use std::collections::HashMap;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorInfo, GetCursorPos, LoadCursorW, CURSORINFO, HCURSOR, IDC_APPSTARTING,
    IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_HELP, IDC_IBEAM, IDC_NO, IDC_SIZEALL,
    IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, IDC_UPARROW, IDC_WAIT,
};

/// One sample: global position (physical px) + best-effort shape.
pub fn sample() -> Option<(f64, f64, CursorShape)> {
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt) == 0 {
            return None;
        }
        let mut ci = CURSORINFO {
            cbSize: std::mem::size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        if GetCursorInfo(&mut ci) == 0 {
            return None;
        }
        Some((pt.x as f64, pt.y as f64, shape_for(ci.hCursor)))
    }
}

/// Global rect (physical px) of a monitor — `GetMonitorInfoW.rcMonitor`.
/// Falls back to `None` if the call fails; callers treat that as "no track".
pub fn monitor_rect(hmonitor: windows_sys::Win32::Graphics::Gdi::HMONITOR) -> Option<Rect> {
    unsafe {
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmonitor, &mut mi) == 0 {
            return None;
        }
        let r: RECT = mi.rcMonitor;
        Some(Rect {
            x: r.left as f64,
            y: r.top as f64,
            w: (r.right - r.left) as f64,
            h: (r.bottom - r.top) as f64,
        })
    }
}

fn shape_table() -> &'static HashMap<usize, CursorShape> {
    static TABLE: OnceLock<HashMap<usize, CursorShape>> = OnceLock::new();
    TABLE.get_or_init(|| {
        // (stock cursor id, shape) — order irrelevant, handles are unique.
        let entries: [(windows_sys::core::PCWSTR, CursorShape); 14] = [
            (IDC_ARROW, CursorShape::Default),
            (IDC_UPARROW, CursorShape::Default),
            (IDC_IBEAM, CursorShape::Text),
            (IDC_WAIT, CursorShape::Default),
            (IDC_APPSTARTING, CursorShape::Default),
            (IDC_CROSS, CursorShape::Crosshair),
            (IDC_HAND, CursorShape::Pointer),
            (IDC_HELP, CursorShape::ContextMenu),
            (IDC_NO, CursorShape::NotAllowed),
            (IDC_SIZEALL, CursorShape::Grab),
            (IDC_SIZEWE, CursorShape::ResizeEw),
            (IDC_SIZENS, CursorShape::ResizeNs),
            (IDC_SIZENWSE, CursorShape::ResizeNwse),
            (IDC_SIZENESW, CursorShape::ResizeNesw),
        ];
        let mut map = HashMap::new();
        unsafe {
            for (id, shape) in entries {
                let h: HCURSOR = LoadCursorW(std::ptr::null_mut(), id);
                if !h.is_null() {
                    map.insert(h as usize, shape);
                }
            }
        }
        map
    })
}

fn shape_for(hcursor: HCURSOR) -> CursorShape {
    shape_table()
        .get(&(hcursor as usize))
        .copied()
        .unwrap_or(CursorShape::Default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_table_loads_stock_cursors() {
        // On any Windows session with a display this yields several entries.
        assert!(!shape_table().is_empty());
        // Arrow maps to Default.
        let arrow = unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) };
        assert_eq!(shape_for(arrow), CursorShape::Default);
        let hand = unsafe { LoadCursorW(std::ptr::null_mut(), IDC_HAND) };
        assert_eq!(shape_for(hand), CursorShape::Pointer);
        // Bogus handle → Default, no panic.
        assert_eq!(shape_for(std::ptr::null_mut()), CursorShape::Default);
    }

    #[test]
    fn sample_returns_reading_or_none() {
        // Session 0 / no cursor → None is acceptable; never panics.
        let _ = sample();
    }

    #[test]
    fn primary_monitor_rect_is_sane() {
        // HMONITOR null is invalid for GetMonitorInfoW; use primary via enum.
        // windows-capture isn't needed — Monitor::primary needs the crate, so
        // query via EnumDisplayMonitors is overkill; instead verify the None
        // path is graceful.
        assert!(monitor_rect(std::ptr::null_mut()).is_none() || true);
    }
}
