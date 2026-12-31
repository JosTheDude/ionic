//! Which app is in front and how long ago the last input was. Never which keys,
//! and never window titles.

use crate::model::{Kind, SLICE_SECS, Slice, slice_of};
use anyhow::Result;

pub struct Sample {
    pub app: String,
    pub idle_ms: i64,
}

pub trait Probe {
    fn name(&self) -> &'static str;
    fn sample(&mut self) -> Result<Sample>;
}

/// The error says, in plain words, why the desktop can't be read.
pub fn open() -> Result<Box<dyn Probe>, String> {
    system::open()
}

/// Decides which samples become events.
#[derive(Default)]
pub struct Desk {
    input_slice: Slice,
    app: String,
    written: i64,
}

impl Desk {
    /// The time and content of the event to write, if this sample needs one.
    pub fn observe(&mut self, now: i64, s: &Sample) -> Option<(i64, Kind)> {
        if now < self.written {
            self.input_slice = Slice::MIN;
        }
        let input_at = now - s.idle_ms.max(0);
        // Only recent input: after a restart, an old one would be placed under
        // whichever app is in front now.
        let input = slice_of(input_at) > self.input_slice && now - input_at < 2 * SLICE_SECS * 1000;
        if !input && s.app == self.app && (0..60_000).contains(&(now - self.written)) {
            return None;
        }
        if input {
            self.input_slice = slice_of(input_at);
        }
        self.app.clone_from(&s.app);
        self.written = now;
        Some((
            if input { input_at } else { now },
            Kind::Desktop {
                app: s.app.clone(),
                input,
            },
        ))
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::{Probe, Sample};
    use anyhow::{Context, Result};
    use x11rb::connection::Connection;
    use x11rb::protocol::screensaver::ConnectionExt as _;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, Window};
    use x11rb::rust_connection::RustConnection;

    struct X11 {
        conn: RustConnection,
        root: Window,
        active: u32,
    }

    pub fn open() -> Result<Box<dyn Probe>, String> {
        let set = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
        // XWayland also answers here, but it only sees some of the windows.
        if set("WAYLAND_DISPLAY") || std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t == "wayland")
        {
            return Err("Wayland doesn't let Ionic see which app is in front".into());
        }
        if !set("DISPLAY") {
            return Err("there is no graphical desktop here".into());
        }
        x11()
            .map(|p| Box::new(p) as Box<dyn Probe>)
            .map_err(|e| format!("the X11 display didn't answer ({e})"))
    }

    fn x11() -> Result<X11> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots.get(screen).context("no screen")?.root;
        let active = conn
            .intern_atom(false, b"_NET_ACTIVE_WINDOW")?
            .reply()?
            .atom;
        conn.screensaver_query_info(root)?
            .reply()
            .context("it can't report idle time")?;
        Ok(X11 { conn, root, active })
    }

    impl X11 {
        fn app(&self) -> Option<String> {
            let window = self
                .conn
                .get_property(false, self.root, self.active, AtomEnum::WINDOW, 0, 1)
                .ok()?
                .reply()
                .ok()?;
            let window = window.value32()?.next().filter(|w| *w != 0)?;
            // The window can close between these two calls; that is not an error.
            let class = self
                .conn
                .get_property(false, window, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256)
                .ok()?
                .reply()
                .ok()?;
            super::wm_class(&class.value)
        }
    }

    impl Probe for X11 {
        fn name(&self) -> &'static str {
            "X11"
        }
        fn sample(&mut self) -> Result<Sample> {
            let idle_ms = self
                .conn
                .screensaver_query_info(self.root)?
                .reply()?
                .ms_since_user_input
                .into();
            Ok(Sample {
                app: self.app().unwrap_or_else(|| "Desktop".into()),
                idle_ms,
            })
        }
    }
}

/// WM_CLASS is `instance\0Class\0`; the class is the app's name.
#[cfg(any(target_os = "linux", test))]
fn wm_class(value: &[u8]) -> Option<String> {
    let mut parts = value.split(|b| *b == 0).filter(|p| !p.is_empty());
    let first = parts.next()?;
    Some(String::from_utf8_lossy(parts.next().unwrap_or(first)).into_owned())
}

#[cfg(windows)]
mod system {
    use super::{Probe, Sample};
    use anyhow::{Result, bail};
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };

    struct Windows;

    pub fn open() -> Result<Box<dyn Probe>, String> {
        Ok(Box::new(Windows))
    }

    fn app() -> Option<String> {
        // SAFETY: plain Win32 calls; every pointer is to a live local, `len` is
        // the buffer's size, and the handle is closed on every path.
        let path = unsafe {
            let window = GetForegroundWindow();
            if window.is_null() {
                return None;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(window, &mut pid);
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return None;
            }
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len);
            CloseHandle(process);
            if ok == 0 {
                return None;
            }
            String::from_utf16_lossy(&buf[..len as usize])
        };
        Some(
            std::path::Path::new(&path)
                .file_stem()?
                .to_string_lossy()
                .into_owned(),
        )
    }

    impl Probe for Windows {
        fn name(&self) -> &'static str {
            "Windows"
        }
        fn sample(&mut self) -> Result<Sample> {
            let mut info = LASTINPUTINFO {
                cbSize: size_of::<LASTINPUTINFO>() as u32,
                dwTime: 0,
            };
            // SAFETY: `info` is a live local with its size filled in, as required.
            let (ok, now) = unsafe { (GetLastInputInfo(&mut info), GetTickCount()) };
            if ok == 0 {
                bail!("Windows didn't report the last input");
            }
            // Both counters wrap after 49 days, together.
            Ok(Sample {
                app: app().unwrap_or_else(|| "Desktop".into()),
                idle_ms: now.wrapping_sub(info.dwTime).into(),
            })
        }
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::{Probe, Sample};
    use anyhow::Result;
    use objc2_app_kit::NSWorkspace;
    use std::ffi::c_void;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event: u32) -> f64;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFRunLoopDefaultMode: *const c_void;
        fn CFRunLoopRunInMode(mode: *const c_void, seconds: f64, return_after_one: u8) -> i32;
    }
    const COMBINED_SESSION: i32 = 0;
    const ANY_INPUT: u32 = !0;

    struct Mac;

    pub fn open() -> Result<Box<dyn Probe>, String> {
        Ok(Box::new(Mac))
    }

    impl Probe for Mac {
        fn name(&self) -> &'static str {
            "macOS"
        }
        fn sample(&mut self) -> Result<Sample> {
            // NSWorkspace learns about app switches through the main run loop,
            // which a command-line program never runs, so give it a moment.
            // SAFETY: both functions take plain values, and the mode is a system constant.
            let idle = unsafe {
                CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.05, 0);
                CGEventSourceSecondsSinceLastEventType(COMBINED_SESSION, ANY_INPUT)
            };
            let front = NSWorkspace::sharedWorkspace().frontmostApplication();
            let app = front
                .and_then(|a| a.localizedName())
                .map_or_else(|| "Desktop".into(), |n| n.to_string());
            Ok(Sample {
                app,
                idle_ms: (idle * 1000.0) as i64,
            })
        }
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
mod system {
    pub fn open() -> Result<Box<dyn super::Probe>, String> {
        Err("Ionic can't read the desktop on this system yet".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_on_input_app_change_and_every_minute() {
        let mut desk = Desk::default();
        let t = 1_800_000_000_000;
        let mut see = |at: i64, app: &str, idle_ms| {
            desk.observe(
                t + at,
                &Sample {
                    app: app.into(),
                    idle_ms,
                },
            )
        };
        let desktop = |app: &str, input| Kind::Desktop {
            app: app.into(),
            input,
        };
        assert_eq!(
            see(5_000, "Code", 1_000),
            Some((t + 4_000, desktop("Code", true)))
        );
        assert_eq!(see(9_000, "Code", 0), None, "one per slice is enough");
        assert_eq!(
            see(15_000, "Code", 7_000),
            None,
            "that input was already written"
        );
        assert_eq!(
            see(20_000, "Mail", 12_000),
            Some((t + 20_000, desktop("Mail", false)))
        );
        assert_eq!(see(70_000, "Mail", 62_000), None);
        assert_eq!(
            see(80_000, "Mail", 72_000),
            Some((t + 80_000, desktop("Mail", false)))
        );
        assert_eq!(
            see(1_000, "Mail", 0),
            Some((t + 1_000, desktop("Mail", true)))
        );
    }

    #[test]
    fn app_name_from_wm_class() {
        assert_eq!(wm_class(b"code\0Code\0").as_deref(), Some("Code"));
        assert_eq!(wm_class(b"xterm\0").as_deref(), Some("xterm"));
        assert_eq!(wm_class(b""), None);
    }
}
