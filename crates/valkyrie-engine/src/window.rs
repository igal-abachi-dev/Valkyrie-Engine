//! The window of the `window` mode: Windows messages, keyboard, mouse, controller, and the loop
//! that runs ticks on time and shows the newest.
//!
//! The clock here decides when ticks run, never what they do. What is pressed reaches the game
//! only through [`Playable::press`], so that a recording replays without any device.
#![allow(unsafe_code)] // Calls into Windows; each with why it is sound.

use crate::capture::framing;
use crate::devices::{Held, PAD_AXES, Pad, axis};
use crate::play::Fly;
use crate::{Play, Playable, Played};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use valkyrie_core::Vec2;
use valkyrie_core::{Clock, Error, Result};
use valkyrie_render::{Blender, Screen, Timeline};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetThreadDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};
use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The size a full-screen window goes back to.
#[derive(Clone, Copy)]
struct Placed(RECT);

thread_local! {
    /// Messages for the loop, in the order Windows gave them to this thread's windows.
    static MESSAGES: RefCell<Vec<(isize, u32, WPARAM, LPARAM)>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        // The loop closes the window itself, once the card has let go of it.
        WM_CLOSE | WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP | WM_LBUTTONDOWN | WM_LBUTTONUP
        | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_MOUSEMOVE | WM_KILLFOCUS
        | WM_CAPTURECHANGED | WM_ENTERSIZEMOVE => {
            MESSAGES.with_borrow_mut(|m| m.push((window as isize, message, w, l)));
            // Alt+F4 is Windows' own; the rest ends here.
            if matches!(message, WM_SYSKEYDOWN | WM_SYSKEYUP) && w == 0x73 {
                // SAFETY: passes on the message as it came.
                return unsafe { DefWindowProcW(window, message, w, l) };
            }
            0
        }
        // Alt alone would otherwise open the window's menu and hold everything up.
        WM_SYSCOMMAND if w & 0xfff0 == SC_KEYMENU as usize => 0,
        WM_DPICHANGED => {
            // SAFETY: Windows passes the suggested place in `l` for the length of this call.
            unsafe {
                let to = &*(l as *const RECT);
                let (width, height) = (to.right - to.left, to.bottom - to.top);
                SetWindowPos(
                    window,
                    std::ptr::null_mut(),
                    to.left,
                    to.top,
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            0
        }
        // SAFETY: passes on the message as it came.
        _ => unsafe { DefWindowProcW(window, message, w, l) },
    }
}

fn failed(what: &str) -> Error {
    let message = format!("{what}: {}", std::io::Error::last_os_error());
    Error::new("engine.no_window", message, "run on a Windows desktop session")
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// What came in since the last look.
#[derive(Default)]
pub(crate) struct Events {
    pub closed: bool,
    /// Pressed, and perhaps let go again, since the last look.
    pub pressed: BTreeSet<u16>,
    /// The way the mouse was dragged with its right button, in pixels.
    pub turned: Vec2,
    /// How often full screen was asked for (F11, or Enter with Alt held).
    pub full_screen: u32,
    /// How often the free camera was asked for (F1).
    pub fly: u32,
}

/// An open window.
pub(crate) struct Window {
    handle: HWND,
    /// What keyboard and mouse hold now.
    pub keys: BTreeSet<u16>,
    /// Of those, the ones the window has taken for itself, until they are let go.
    taken: BTreeSet<u16>,
    mouse: Option<(i32, i32)>,
    full: Option<Placed>,
}

const STYLE: u32 = WS_OVERLAPPEDWINDOW;

/// The mouse buttons as virtual keys: left, right, middle.
const BUTTONS: [u16; 3] = [1, 2, 4];

impl Window {
    pub(crate) fn open(play: &Play) -> Result<Window> {
        if play.size.iter().any(|&s| s == 0 || s > 8192) {
            let message = format!("a window of {} by {} pixels", play.size[0], play.size[1]);
            return Err(Error::new("render.bad_size", message, "give 1 to 8192 a side"));
        }
        // SAFETY: plain calls; the class name and title live through them, and the procedure
        // matches the signature Windows expects.
        let handle = unsafe {
            // Sizes are then the screen's own pixels, whatever the monitor's scaling.
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let instance = GetModuleHandleW(std::ptr::null());
            let class = wide("valkyrie");
            let described = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                ..std::mem::zeroed()
            };
            // A second window finds the class there already, which is fine.
            RegisterClassW(&described);
            let mut outer = RECT { left: 0, top: 0, right: play.size[0] as i32, bottom: play.size[1] as i32 };
            AdjustWindowRectExForDpi(&mut outer, STYLE, 0, 0, GetDpiForSystem());
            CreateWindowExW(
                0,
                class.as_ptr(),
                wide(&play.title).as_ptr(),
                STYLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                outer.right - outer.left,
                outer.bottom - outer.top,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            )
        };
        if handle.is_null() {
            return Err(failed("the window could not be made"));
        }
        let mut window = Window { handle, keys: BTreeSet::new(), taken: BTreeSet::new(), mouse: None, full: None };
        if play.full_screen {
            window.toggle_full_screen();
        }
        if !play.hidden {
            // SAFETY: the window was made above.
            unsafe { ShowWindow(handle, SW_SHOW) };
        }
        Ok(window)
    }

    /// The `HWND`, as graphics takes it.
    pub(crate) fn handle(&self) -> isize {
        self.handle as isize
    }

    /// Width and height inside the frame, in pixels; nothing while minimised.
    pub(crate) fn size(&self) -> [u32; 2] {
        let mut inside = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        // SAFETY: fills the rectangle of a live window.
        unsafe { GetClientRect(self.handle, &mut inside) };
        [inside.right.max(0) as u32, inside.bottom.max(0) as u32]
    }

    pub(crate) fn minimised(&self) -> bool {
        // SAFETY: a plain query of a live window.
        unsafe { IsIconic(self.handle) != 0 }
    }

    /// Between a window with a frame and one that covers its monitor.
    pub(crate) fn toggle_full_screen(&mut self) {
        // SAFETY: every call is given a live window and storage that lives through it.
        unsafe {
            let (style, to) = match self.full.take() {
                Some(Placed(before)) => (STYLE, before),
                None => {
                    let mut before = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                    GetWindowRect(self.handle, &mut before);
                    let mut monitor: MONITORINFO = std::mem::zeroed();
                    monitor.cbSize = size_of::<MONITORINFO>() as u32;
                    GetMonitorInfoW(MonitorFromWindow(self.handle, MONITOR_DEFAULTTONEAREST), &mut monitor);
                    self.full = Some(Placed(before));
                    (WS_POPUP, monitor.rcMonitor)
                }
            };
            let shown = GetWindowLongPtrW(self.handle, GWL_STYLE) as u32 & WS_VISIBLE;
            SetWindowLongPtrW(self.handle, GWL_STYLE, (style | shown) as isize);
            let (width, height) = (to.right - to.left, to.bottom - to.top);
            SetWindowPos(
                self.handle,
                std::ptr::null_mut(),
                to.left,
                to.top,
                width,
                height,
                SWP_NOZORDER | SWP_FRAMECHANGED,
            );
        }
    }

    /// Takes in all that Windows has for this thread.
    pub(crate) fn pump(&mut self) -> Events {
        // SAFETY: `message` receives each message and is passed back unchanged.
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        let mut events = Events::default();
        let ours = self.handle as isize;
        for (window, message, w, l) in MESSAGES.take() {
            if window != ours {
                continue;
            }
            // Signed, as a captured mouse goes left of and above the window.
            let at = (i32::from(l as u16 as i16), i32::from((l >> 16) as u16 as i16));
            match message {
                WM_CLOSE => events.closed = true,
                WM_KEYDOWN | WM_SYSKEYDOWN => self.down(w as u16, &mut events),
                WM_KEYUP | WM_SYSKEYUP => {
                    self.keys.remove(&(w as u16));
                    self.taken.remove(&(w as u16));
                }
                WM_LBUTTONDOWN => self.button_down(1, &mut events),
                WM_LBUTTONUP => self.button_up(1),
                WM_MBUTTONDOWN => self.button_down(4, &mut events),
                WM_MBUTTONUP => self.button_up(4),
                WM_RBUTTONDOWN => {
                    self.mouse = Some(at);
                    self.button_down(2, &mut events);
                }
                WM_RBUTTONUP => self.button_up(2),
                // Another window took the mouse: a release will not be heard of. Letting go of it
                // ourselves says the same, and is told apart by who holds it now.
                // SAFETY: a plain query.
                WM_CAPTURECHANGED if unsafe { GetCapture() } != self.handle => {
                    self.keys.retain(|k| !BUTTONS.contains(k));
                }
                WM_MOUSEMOVE => {
                    if let (true, Some(from)) = (self.keys.contains(&2), self.mouse) {
                        events.turned += Vec2::new((at.0 - from.0) as f32, (at.1 - from.1) as f32);
                    }
                    self.mouse = Some(at);
                }
                // What is let go elsewhere, or while the frame is dragged, is never heard of,
                // so nothing stays held.
                WM_KILLFOCUS | WM_ENTERSIZEMOVE => {
                    self.keys.clear();
                    self.taken.clear();
                }
                _ => {}
            }
        }
        events
    }

    /// Whose a key is, is settled as it goes down: by the next look, Alt may be up again.
    fn down(&mut self, key: u16, events: &mut Events) {
        // Windows repeats a held key; only the first press counts as one.
        if !self.keys.insert(key) {
            return;
        }
        match key {
            0x70 => events.fly += 1,
            0x7A => events.full_screen += 1,
            13 if self.keys.contains(&18) => {
                events.full_screen += 1;
                events.pressed.remove(&18);
                self.taken.insert(18);
            }
            _ => {
                events.pressed.insert(key);
                return;
            }
        }
        self.taken.insert(key);
    }

    /// The held keys that are the game's.
    pub(crate) fn game_keys(&self) -> impl Iterator<Item = u16> + '_ {
        self.keys.difference(&self.taken).copied()
    }

    /// A held button keeps the mouse, so that its release is heard of even outside the window.
    fn button_down(&mut self, button: u16, events: &mut Events) {
        self.down(button, events);
        // SAFETY: the window is alive.
        unsafe { SetCapture(self.handle) };
    }

    fn button_up(&mut self, button: u16) {
        self.keys.remove(&button);
        if !BUTTONS.iter().any(|b| self.keys.contains(b)) {
            // SAFETY: gives the mouse back.
            unsafe { ReleaseCapture() };
        }
    }

    fn focused(&self) -> bool {
        // SAFETY: a plain query.
        unsafe { GetForegroundWindow() == self.handle }
    }

    /// Where the inside's first pixel is on the desktop.
    #[cfg(test)]
    pub(crate) fn origin(&self) -> (i32, i32) {
        let mut at = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
        // SAFETY: changes the point for a live window.
        unsafe { windows_sys::Win32::Graphics::Gdi::ClientToScreen(self.handle, &mut at) };
        (at.x, at.y)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: the window is ours; a screen made for it was declared after and is gone.
        unsafe { DestroyWindow(self.handle) };
        MESSAGES.with_borrow_mut(|m| m.retain(|m| m.0 != self.handle as isize));
    }
}

/// The first controller plugged in. Asking an empty place takes long, so that is done once a
/// second only.
#[derive(Default)]
struct Controller {
    at: Option<u32>,
    asked: Option<Instant>,
}

impl Controller {
    fn read(&mut self) -> Option<Pad> {
        let state = |at: u32| {
            // SAFETY: fills the state; a place with no controller only says so.
            unsafe {
                let mut state: XINPUT_STATE = std::mem::zeroed();
                (XInputGetState(at, &mut state) == 0).then_some(state.Gamepad)
            }
        };
        let mut found = self.at.and_then(state);
        if found.is_none() {
            self.at = None;
            if self.asked.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
                self.asked = Some(Instant::now());
                self.at = (0..4).find(|&at| state(at).is_some());
                found = self.at.and_then(state);
            }
        }
        found.map(|pad| {
            // The dead zones Microsoft gives for these controllers.
            let stick = |v: i16, dead: f32| axis(f32::from(v), dead, 32767.0);
            let trigger = |v: u8| axis(f32::from(v), 30.0, 255.0);
            let axes: [f32; PAD_AXES.len()] = [
                stick(pad.sThumbLX, 7849.0),
                stick(pad.sThumbLY, 7849.0),
                stick(pad.sThumbRX, 8689.0),
                stick(pad.sThumbRY, 8689.0),
                trigger(pad.bLeftTrigger),
                trigger(pad.bRightTrigger),
            ];
            Pad { buttons: pad.wButtons, axes }
        })
    }
}

/// Runs a game in a window until it is closed, or until [`Play::ticks`] have run.
///
/// Keys and controller reach the game as its actions, once per tick. F1 flies a free camera
/// (W A S D, Q and E, Shift, and the mouse with its right button), F11 or Alt+Enter covers the
/// screen, Alt+F4 closes. While the window is dragged by its frame, the game waits.
pub(crate) fn run(game: &mut dyn Playable, play: &Play) -> Result<Played> {
    let mut window = Window::open(play)?;
    // Declared after the window, so that it is let go of first.
    let mut screen = Screen::open(window.handle(), window.size().map(|s| s.max(1)), &Default::default())?;
    screen.set_render_scale(play.render_scale);
    let rate = game.rate();
    let mut clock = Clock::new(rate)?;
    let step = Duration::from_secs(1) / rate;
    let bindings = game.bindings();
    let mut sent: BTreeMap<String, f32> = BTreeMap::new();
    let mut controller = Controller::default();
    let mut timeline = Timeline::new(step);
    let mut blender = Blender::default();
    let mut fly: Option<Fly> = None;
    let mut tapped = BTreeSet::new();
    let mut played = Played::default();
    let started = Instant::now();
    timeline.push(Arc::new(game.snapshot()?), Duration::ZERO, Duration::ZERO);
    let (mut last, mut shown) = (Duration::ZERO, None::<Instant>);
    let mut owed_ticks = 0_u32;
    loop {
        if !window.minimised() {
            // Before reading input, so that what is drawn answers the latest.
            screen.wait();
        }
        let events = window.pump();
        if events.closed {
            break;
        }
        if events.full_screen % 2 == 1 {
            window.toggle_full_screen();
        }
        if events.fly % 2 == 1 {
            let from = timeline.at(started.elapsed()).and_then(|b| b.newer.camera.or(Some(framing(&b.newer))));
            fly = match fly {
                Some(_) => None,
                None => from.map(Fly::from),
            };
        }
        tapped.extend(events.pressed.iter().copied());
        screen.resize(window.size())?;

        let now = started.elapsed();
        let owed = clock.advance(now - last);
        let seconds = (now - last).as_secs_f32().min(0.1);
        last = now;
        played.dropped += owed.dropped;
        if let Some(fly) = &mut fly {
            fly.update(&window.keys, events.turned, seconds);
        }
        for _ in 0..owed.steps {
            if play.ticks.is_some_and(|most| played.ticks >= most) {
                break;
            }
            // The free camera has the keys to itself; a window in the back has none.
            let listening = fly.is_none() && (window.focused() || play.hidden);
            let held = Held {
                keys: if listening {
                    window.game_keys().chain(tapped.iter().copied()).collect()
                } else {
                    BTreeSet::new()
                },
                // A hidden window is a check, which must not depend on what is plugged in.
                pad: if listening && !play.hidden { controller.read() } else { None },
            };
            tapped.clear();
            for binding in &bindings {
                let value = held.value(binding);
                if sent.get(&binding.name).copied().unwrap_or(0.0) != value {
                    game.press(&binding.name, value)?;
                    sent.insert(binding.name.clone(), value);
                }
            }
            game.tick()?;
            played.ticks += 1;
            owed_ticks = owed_ticks.wrapping_add(1);
            let due = step * owed_ticks + played.dropped;
            // Every tick due runs here, before the picture is drawn, so none is ever waited for.
            // Telling the timeline what this one cost would only draw further behind.
            timeline.push(Arc::new(game.snapshot()?), due, due);
        }
        if play.ticks.is_some_and(|most| played.ticks >= most) {
            break;
        }
        if window.minimised() {
            std::thread::sleep(step);
            shown = None;
            continue;
        }
        // The time the ticks above were counted at: one tick behind it, both sides are there.
        let Some(blend) = timeline.at(now) else { continue };
        eprintln!("BEHIND {:.3}", (now.saturating_sub(blend.shown)).as_secs_f64() * 1000.0);
        let picture = blender.picture(screen.shapes(), &blend.older, &blend.newer, blend.alpha);
        let camera = fly.map(|f| f.camera).or(picture.camera).unwrap_or_else(|| framing(&blend.newer));
        screen.show(&picture, &camera, play.look, play.wait_for_screen)?;
        played.frames += 1;
        if let Some(before) = shown.replace(Instant::now()) {
            played.slowest_frame = played.slowest_frame.max(before.elapsed());
        }
    }
    Ok(played)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Engine, Look, SceneSource, Settings, Shot};
    use valkyrie_render::Camera;

    fn hidden(size: [u32; 2]) -> Play {
        Play { size, hidden: true, ..Play::default() }
    }

    fn post(window: &Window, message: u32, w: usize, l: isize) {
        // SAFETY: posts a plain message to a window of this test.
        assert_ne!(unsafe { PostMessageW(window.handle, message, w, l) }, 0);
    }

    #[test]
    fn keys_and_mouse_are_followed_and_let_go_with_the_focus() {
        let mut window = Window::open(&hidden([320, 200])).unwrap();
        assert_eq!(window.size(), [320, 200]);
        window.pump();
        post(&window, WM_KEYDOWN, usize::from(b'W'), 0);
        post(&window, WM_KEYDOWN, usize::from(b'W'), 0);
        post(&window, WM_KEYDOWN, 32, 0);
        post(&window, WM_KEYUP, 32, 0);
        let events = window.pump();
        assert_eq!(window.keys, BTreeSet::from([u16::from(b'W')]));
        assert_eq!(events.pressed, BTreeSet::from([32, u16::from(b'W')]), "a tap between two looks is seen");

        let at = |x: i16, y: i16| ((u32::from(y as u16) << 16) | u32::from(x as u16)) as isize;
        post(&window, WM_RBUTTONDOWN, 0, at(10, 10));
        post(&window, WM_MOUSEMOVE, 0, at(15, 4));
        post(&window, WM_MOUSEMOVE, 0, at(-5, 4));
        assert_eq!(window.pump().turned, Vec2::new(-15.0, -6.0));

        // Alt+Enter, pressed and let go between two looks, is the window's all the same.
        post(&window, WM_SYSKEYDOWN, 18, 0);
        post(&window, WM_SYSKEYDOWN, 13, 0);
        post(&window, WM_SYSKEYUP, 18, 0);
        post(&window, WM_KEYUP, 13, 0);
        post(&window, WM_KEYDOWN, 0x70, 0);
        post(&window, WM_KEYUP, 0x70, 0);
        let events = window.pump();
        assert_eq!((events.full_screen, events.fly, events.pressed.len()), (1, 1, 0));

        post(&window, WM_KILLFOCUS, 0, 0);
        post(&window, WM_CLOSE, 0, 0);
        assert!(window.pump().closed);
        assert!(window.keys.is_empty());
    }

    #[test]
    fn a_held_mouse_button_keeps_the_mouse_and_is_let_go_when_it_is_taken_away() {
        let mut window = Window::open(&hidden([320, 200])).unwrap();
        window.pump();
        let handle = window.handle;
        // SAFETY: a plain query.
        let captured = || unsafe { GetCapture() } == handle;
        post(&window, WM_LBUTTONDOWN, 0, 0);
        post(&window, WM_MBUTTONDOWN, 0, 0);
        window.pump();
        assert!(captured(), "a release outside the window has to be heard of");
        post(&window, WM_MBUTTONUP, 0, 0);
        window.pump();
        assert!(captured(), "the left button is still held");
        post(&window, WM_LBUTTONUP, 0, 0);
        window.pump();
        assert!(!captured() && window.keys.is_empty());

        post(&window, WM_LBUTTONDOWN, 0, 0);
        post(&window, WM_KEYDOWN, usize::from(b'W'), 0);
        window.pump();
        // SAFETY: as another window taking the mouse would.
        unsafe { ReleaseCapture() };
        window.pump();
        assert_eq!(window.keys, BTreeSet::from([u16::from(b'W')]));

        post(&window, WM_ENTERSIZEMOVE, 0, 0);
        window.pump();
        assert!(window.keys.is_empty(), "keys let go while the frame is dragged are not heard of");
    }

    /// An engine that notes what the window presses.
    struct Noting {
        engine: Engine,
        pressed: Vec<(String, f32)>,
        /// Set by the first tick: from then on the window's loop reads what is pressed.
        started: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    impl Playable for Noting {
        fn rate(&self) -> u32 {
            60
        }

        fn bindings(&self) -> Vec<crate::Binding> {
            self.engine.world().resource::<crate::Input>().unwrap().bindings().to_vec()
        }

        fn press(&mut self, action: &str, value: f32) -> Result<()> {
            self.pressed.push((action.into(), value));
            Ok(())
        }

        fn tick(&mut self) -> Result<()> {
            self.started.store(true, std::sync::atomic::Ordering::Release);
            self.engine.tick()
        }

        fn snapshot(&mut self) -> Result<valkyrie_render::Snapshot> {
            crate::snapshot(self.engine.world_mut())
        }
    }

    #[test]
    fn keys_reach_the_game_and_the_windows_own_keys_do_not() {
        let input = r#"{"go": {"keys": ["W"]}, "restart": {"keys": ["Enter"]}, "help": {"keys": ["F1", "F11"]}}"#;
        let settings = Settings { input: Some(input.into()), ..Settings::default() };
        let engine = Engine::start(settings, std::sync::Arc::new(crate::Empty)).unwrap();
        let started = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut game = Noting { engine, pressed: Vec::new(), started: started.clone() };
        let play = Play { title: "keys_reach_the_game".into(), ..hidden([320, 200]) };
        let title = wide(&play.title);
        let player = std::thread::spawn(move || {
            let pause = || std::thread::sleep(Duration::from_millis(100));
            let window = (0..100).find_map(|_| {
                pause();
                // SAFETY: looks a window up by its class and title, which live through the call.
                let found = unsafe { FindWindowW(wide("valkyrie").as_ptr(), title.as_ptr()) };
                (!found.is_null()).then_some(found)
            });
            let window = window.expect("the window of this test");
            // While the card is being set up, a driver may take messages off the queue itself.
            for _ in 0..300 {
                if started.load(std::sync::atomic::Ordering::Acquire) {
                    break;
                }
                pause();
            }
            let post = |message, key: usize| {
                // SAFETY: posts a plain message; the window lives until it is closed below.
                unsafe { PostMessageW(window, message, key, 0) };
                pause();
            };
            pause();
            post(WM_KEYDOWN, usize::from(b'W'));
            post(WM_KEYUP, usize::from(b'W'));
            // Alt+Enter is the window's: it must not restart the game, nor may Enter still held
            // once Alt is up.
            post(WM_SYSKEYDOWN, 18);
            post(WM_SYSKEYDOWN, 13);
            post(WM_KEYUP, 18);
            post(WM_KEYUP, 13);
            post(WM_KEYDOWN, 0x70);
            post(WM_KEYUP, 0x70);
            post(WM_KEYDOWN, 0x70);
            post(WM_KEYUP, 0x70);
            post(WM_KEYDOWN, 0x7A);
            post(WM_KEYUP, 0x7A);
            // Enter on its own is the game's.
            post(WM_KEYDOWN, 13);
            post(WM_KEYUP, 13);
            post(WM_CLOSE, 0);
        });
        run(&mut game, &play).unwrap();
        player.join().unwrap();
        let expected = [("go", 1.0), ("go", 0.0), ("restart", 1.0), ("restart", 0.0)];
        assert_eq!(game.pressed, expected.map(|(n, v)| (n.to_string(), v)));
    }

    #[test]
    fn full_screen_covers_the_monitor_and_goes_back() {
        let mut window = Window::open(&hidden([320, 200])).unwrap();
        let before = window.origin();
        window.toggle_full_screen();
        let full = window.size();
        assert!(full[0] > 320 && full[1] > 200, "{full:?}");
        window.toggle_full_screen();
        assert_eq!((window.size(), window.origin()), ([320, 200], before));
    }

    fn town() -> Engine {
        let text = r#"valk 1

entity 0000000000000001
  Model.shape = 0

  Model.size = [20, 0.2, 20]

  Transform.position = [0, -0.1, 0]

entity 0000000000000002
  Model.shape = 0

  Model.colour = [0.8, 0.3, 0.2]

  Transform.position = [0, 1, 0]
"#;
        let scene = SceneSource { name: "town.valk".into(), text: text.into(), prefabs: Default::default() };
        let settings = Settings { scene: Some(scene), ..Settings::default() };
        Engine::start(settings, std::sync::Arc::new(crate::Empty)).unwrap()
    }

    #[test]
    fn the_same_tick_gives_the_same_picture_in_both_modes() {
        let mut engine = town();
        let camera = Camera::looking_at([3.0, 3.0, 5.0], [0.0, 1.0, 0.0], 60.0);
        let mut window = Window::open(&hidden([320, 200])).unwrap();
        let settings = valkyrie_gpu::Settings { debug: true, ..Default::default() };
        let mut screen = Screen::open(window.handle(), window.size(), &settings).unwrap();
        for size in [[320, 200], [480, 270]] {
            if screen.size() != size {
                // SAFETY: resizes a window of this test without showing it.
                unsafe { resize(window.handle, size) };
                window.pump();
                screen.resize(window.size()).unwrap();
            }
            assert_eq!(screen.size(), size);
            let photo =
                engine.capture(&Shot { camera: Some(camera), size, look: Look::Lit, show: Vec::new() }).unwrap();
            let snapshot = crate::snapshot(engine.world_mut()).unwrap();
            let picture = Blender::default().picture(screen.shapes(), &snapshot, &snapshot, 1.0);
            // Twice, so that the second goes into another of the screen's buffers.
            for _ in 0..2 {
                let shown = screen.show_and_read(&picture, &camera, Look::Lit).unwrap();
                assert!(shown == photo.capture.image, "the two differ at {size:?}");
            }
        }
        assert_eq!(screen.messages().unwrap(), Vec::<String>::new());
    }

    /// Gives a window's inside another size.
    unsafe fn resize(window: HWND, size: [u32; 2]) {
        let mut outer = RECT { left: 0, top: 0, right: size[0] as i32, bottom: size[1] as i32 };
        // SAFETY: the caller gives a live window.
        unsafe {
            AdjustWindowRectExForDpi(&mut outer, STYLE, 0, 0, windows_sys::Win32::UI::HiDpi::GetDpiForWindow(window));
            let (width, height) = (outer.right - outer.left, outer.bottom - outer.top);
            SetWindowPos(window, std::ptr::null_mut(), 0, 0, width, height, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    #[test]
    fn a_hidden_window_runs_ticks_on_time_and_shows_them() {
        let engine = town();
        let play = Play { ticks: Some(30), ..hidden([320, 200]) };
        let started = Instant::now();
        let mut game = Noting { engine, pressed: Vec::new(), started: Default::default() };
        let played = run(&mut game, &play).unwrap();
        let took = started.elapsed();
        assert_eq!((played.ticks, game.engine.world().clock().tick().0), (30, 30));
        assert!(played.frames > 0, "{played:?}");
        // Half a second of game time cannot be over in less.
        assert!(took >= Duration::from_millis(450), "{took:?}");
        println!("{played:?} in {took:?}");
    }
}
