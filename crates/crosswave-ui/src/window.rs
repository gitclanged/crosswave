//! One window that draws all its controls itself. It turns mouse, touch and keys into events for the view, and keeps
//! focus, scrolling, typing and animations. Drop-down lists and flyouts are further windows of the same kind.
use crate::{
    access,
    canvas::{Canvas, Rect, Style},
    draw::{self, PILL, Painter, State},
    edit::{Edit, Motion as Move},
    menu::{List, MenuAnchor},
    motion::{Curve, Motion, Slot},
    node::{Event, Id, Kind, Layer, Look, Node, Ui, View},
    picker::{self, Picker},
    theme::{Color, Mode, Theme},
};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    rc::{Rc, Weak},
    time::Instant,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*, Threading::GetCurrentThreadId},
        UI::{
            Controls::{MARGINS, WM_MOUSELEAVE},
            HiDpi::*,
            Input::{Ime::ImmDisableIME, KeyboardAndMouse::*},
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR, Result, w},
};

/// The window class of settings, setup and dialogs.
pub const CLASS: PCWSTR = w!("Crosswave.Window");
const FLYOUT: PCWSTR = w!("Crosswave.Flyout");

/// Messages up to this one belong to the views.
const EVENTS: u32 = WM_APP + 0x200;
const FRAMES: usize = 1;
const CARET: usize = 2;
/// Names the scroll position among the animated values.
const SCROLL: Id = PILL - 1;
const BAR: f32 = 12.;
const GROW: f32 = 250.;
const CF_UNICODETEXT: u32 = 13;

pub struct Options<'a> {
    pub title: &'a str,
    /// Size of the content in effective pixels.
    pub size: (f32, f32),
    /// The smallest size, if the window may be resized.
    pub min: Option<(f32, f32)>,
    /// Whether files can be dropped onto the window.
    pub files: bool,
}

/// A flyout opens from a part of its height and grows to all of it.
struct Grow {
    start: Instant,
    from: RECT,
    to: RECT,
}

pub struct Window {
    hwnd: Cell<HWND>,
    me: Weak<Self>,
    view: RefCell<Box<dyn View>>,
    canvas: RefCell<Canvas>,
    theme: Cell<Theme>,
    scale: Cell<f32>,
    flyout: bool,
    /// Whether Windows shows its own material wherever nothing is drawn.
    backdrop: Cell<bool>,
    owner: Option<(Weak<Self>, Id)>,
    popup: RefCell<Option<Rc<Self>>>,
    grow: RefCell<Option<Grow>>,
    min: Option<(f32, f32)>,

    nodes: RefCell<Vec<Node>>,
    stale: Cell<bool>,
    viewport: Cell<Rect>,
    extent: Cell<f32>,
    page: Cell<u32>,
    scroll: Cell<f32>,
    /// The scroll position that was drawn last.
    shown: Cell<f32>,
    dialog: Cell<bool>,
    /// The dialog's requested focus, independent of where the user has tabbed since.
    dialog_focus: Cell<Id>,
    /// What had the focus before a dialog opened.
    before: Cell<Id>,

    hover: Cell<Id>,
    press: Cell<Id>,
    last_press: Cell<Id>,
    /// Distance between the pointer and the scroll bar's thumb while it is dragged.
    drag: Cell<Option<f32>>,
    bar: Cell<bool>,
    tracking: Cell<bool>,
    focus: Cell<Id>,
    ring: Cell<bool>,
    active: Cell<bool>,
    edit: RefCell<Option<Edit>>,
    caret: Cell<bool>,
    /// Whether the focused field waits for its new text.
    fresh: Cell<bool>,
    motion: RefCell<Motion>,
    queue: RefCell<VecDeque<(Id, Event)>>,
}

fn register(instance: HINSTANCE) {
    // SAFETY: Both classes live as long as the process. Registering them again fails without effect.
    unsafe {
        let icon = LoadIconW(Some(instance), PCWSTR(1usize as _)).unwrap_or_default();
        for (name, style) in [(CLASS, WNDCLASS_STYLES(0)), (FLYOUT, CS_DROPSHADOW)] {
            RegisterClassW(&WNDCLASSW {
                style: style | CS_DBLCLKS,
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hIcon: icon,
                lpfnWndProc: Some(procedure),
                lpszClassName: name,
                ..Default::default()
            });
        }
    }
}

/// Runs the windows of this thread until the last main window is gone.
pub fn run() {
    let mut message = MSG::default();
    // SAFETY: The structure belongs to this loop.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

fn pixels(rect: Rect, scale: f32) -> RECT {
    RECT {
        left: (rect.x * scale).floor() as i32,
        top: (rect.y * scale).floor() as i32,
        right: (rect.right() * scale).ceil() as i32,
        bottom: (rect.bottom() * scale).ceil() as i32,
    }
}

fn work_area(rect: &RECT) -> RECT {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: The structure carries its size. The nearest monitor always exists.
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST), &mut info);
    }
    info.rcWork
}

fn key_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: Reads the state that belongs to the current message.
    unsafe { GetKeyState(key.0.into()) < 0 }
}

fn point(l: LPARAM) -> (f32, f32) {
    ((l.0 & 0xffff) as i16 as f32, (l.0 >> 16 & 0xffff) as i16 as f32)
}

impl Window {
    /// Creates a hidden main window in the middle of the display.
    pub fn open(options: &Options, view: Box<dyn View>) -> Result<Rc<Self>> {
        let style = if options.min.is_some() {
            WS_OVERLAPPEDWINDOW
        } else {
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX
        };
        let ex = if options.files { WS_EX_ACCEPTFILES } else { WINDOW_EX_STYLE(0) };
        let window = Self::create(CLASS, options.title, style, ex, None, options.min, view)?;
        let hwnd = window.hwnd();
        let scale = window.scale.get();
        // SAFETY: A live window of this thread and local structures.
        unsafe {
            let mut frame = RECT {
                right: (options.size.0 * scale).round() as i32,
                bottom: (options.size.1 * scale).round() as i32,
                ..Default::default()
            };
            AdjustWindowRectExForDpi(&mut frame, style, false, ex, (scale * 96.) as u32)?;
            let mut place = RECT::default();
            GetWindowRect(hwnd, &mut place)?;
            let work = work_area(&place);
            let width = (frame.right - frame.left).min(work.right - work.left);
            let height = (frame.bottom - frame.top).min(work.bottom - work.top);
            let x = (work.left + work.right - width) / 2;
            let y = (work.top + work.bottom - height) / 2;
            SetWindowPos(hwnd, None, x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE)?;
        }
        window.rebuild();
        Ok(window)
    }

    fn create(
        class: PCWSTR,
        title: &str,
        style: WINDOW_STYLE,
        ex: WINDOW_EX_STYLE,
        owner: Option<(Weak<Self>, Id)>,
        min: Option<(f32, f32)>,
        view: Box<dyn View>,
    ) -> Result<Rc<Self>> {
        let theme = Theme::read();
        let canvas = Canvas::new(1., theme.text_scale)?;
        let parent = owner.as_ref().and_then(|(window, _)| window.upgrade()).map(|window| window.hwnd());
        let window = Rc::new_cyclic(|me| Self {
            hwnd: Cell::default(),
            me: me.clone(),
            view: RefCell::new(view),
            canvas: RefCell::new(canvas),
            theme: Cell::new(theme),
            scale: Cell::new(1.),
            flyout: class == FLYOUT,
            backdrop: Cell::new(false),
            owner,
            popup: RefCell::default(),
            grow: RefCell::default(),
            min,
            nodes: RefCell::default(),
            stale: Cell::new(false),
            viewport: Cell::default(),
            extent: Cell::new(0.),
            page: Cell::new(u32::MAX),
            scroll: Cell::new(0.),
            shown: Cell::new(0.),
            dialog: Cell::new(false),
            dialog_focus: Cell::new(0),
            before: Cell::new(0),
            hover: Cell::new(0),
            press: Cell::new(0),
            last_press: Cell::new(0),
            drag: Cell::new(None),
            bar: Cell::new(false),
            tracking: Cell::new(false),
            focus: Cell::new(0),
            ring: Cell::new(false),
            active: Cell::new(false),
            edit: RefCell::default(),
            caret: Cell::new(true),
            fresh: Cell::new(false),
            motion: RefCell::new(Motion::new(theme.animate)),
            queue: RefCell::default(),
        });
        // SAFETY: The window procedure finds the object through the creation parameter. It stays at its address in the
        // Rc, and its Drop destroys the window before the memory goes away.
        unsafe {
            // Fields only take digits, letters and signs, which an input method would hold back.
            let _ = ImmDisableIME(GetCurrentThreadId());
            let instance = GetModuleHandleW(None)?.into();
            register(instance);
            let hwnd = CreateWindowExW(
                ex,
                class,
                &HSTRING::from(title),
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                0,
                0,
                parent,
                None,
                Some(instance),
                Some(Rc::as_ptr(&window).cast()),
            )?;
            window.hwnd.set(hwnd);
            window.rescale(GetDpiForWindow(hwnd) as f32 / 96.);
        }
        window.material();
        Ok(window)
    }

    pub fn show(&self) {
        // SAFETY: Calls on a live window of this thread.
        unsafe {
            let _ = ShowWindow(self.hwnd(), if self.owner.is_some() { SW_SHOWNOACTIVATE } else { SW_SHOWNORMAL });
            if self.owner.is_none() {
                let _ = SetForegroundWindow(self.hwnd());
            }
            let _ = UpdateWindow(self.hwnd());
        }
    }

    /// Brings a window that is already open to the front.
    pub fn activate(&self) {
        // SAFETY: Calls on a live window of this thread.
        unsafe {
            if IsIconic(self.hwnd()).as_bool() {
                let _ = ShowWindow(self.hwnd(), SW_RESTORE);
            }
            let _ = SetForegroundWindow(self.hwnd());
        }
    }

    pub fn close(&self) {
        // SAFETY: Posting never runs code of this window at once.
        unsafe {
            let _ = PostMessageW(Some(self.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd.get()
    }

    pub fn theme(&self) -> Theme {
        self.theme.get()
    }

    pub fn scale(&self) -> f32 {
        self.scale.get()
    }

    pub(crate) fn nodes(&self) -> std::cell::Ref<'_, Vec<Node>> {
        self.nodes.borrow()
    }

    pub(crate) fn focused(&self) -> Id {
        if self.active.get() { self.focus.get() } else { 0 }
    }

    pub(crate) fn has_popup(&self, id: Id) -> bool {
        self.popup.borrow().as_ref().is_some_and(|p| p.owner.as_ref().is_some_and(|(_, owner)| *owner == id))
    }

    /// Passes a choice made in this flyout on to the control that opened it.
    pub fn tell_owner(&self, event: Event) {
        if let Some((window, id)) = &self.owner
            && let Some(window) = window.upgrade()
        {
            window.deliver(*id, event);
        }
    }

    /// Hands an event to the view as soon as the current message is done.
    pub fn deliver(&self, id: Id, event: Event) {
        let mut queue = self.queue.borrow_mut();
        // While dragging, only the newest position matters.
        if let Some((last, old)) = queue.back_mut()
            && *last == id
            && std::mem::discriminant(old) == std::mem::discriminant(&event)
            && matches!(event, Event::Step(_) | Event::Point(..) | Event::Color(_))
        {
            *old = event;
            return;
        }
        queue.push_back((id, event));
        // SAFETY: Posting never runs code of this window at once.
        unsafe {
            let _ = PostMessageW(Some(self.hwnd()), EVENTS, WPARAM(0), LPARAM(0));
        }
    }

    fn dispatch(&self) {
        // A view that shows a system dialog gets its events when that dialog is gone.
        let Ok(mut view) = self.view.try_borrow_mut() else { return };
        loop {
            let Some((id, event)) = self.queue.borrow_mut().pop_front() else { break };
            if matches!(event, Event::Choice(_)) {
                self.close_popup();
            }
            view.event(self, id, event);
        }
        drop(view);
        self.rebuild();
    }

    fn rescale(&self, scale: f32) {
        self.scale.set(scale);
        let _ = self.canvas.borrow_mut().rescale(scale, self.theme.get().text_scale);
    }

    /// Asks Windows for the material behind the window, its dark frame and round corners.
    fn material(&self) {
        let theme = self.theme.get();
        let hwnd = self.hwnd();
        let set = |attribute, value: i32| {
            // SAFETY: Each attribute takes one 32-bit value. Older versions of Windows refuse those they do not know.
            unsafe { DwmSetWindowAttribute(hwnd, attribute, (&raw const value).cast(), 4) }.is_ok()
        };
        set(DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(theme.is_dark()));
        let kind = match (theme.mode, self.flyout) {
            (Mode::Contrast, _) => DWMSBT_NONE,
            (_, true) => DWMSBT_TRANSIENTWINDOW,
            (_, false) => DWMSBT_MAINWINDOW,
        };
        if self.flyout {
            set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0);
            let [r, g, b, _] = theme
                .flyout
                .mix(Color(theme.flyout_stroke.0 | 0xff000000), theme.flyout_stroke.channels()[3])
                .channels()
                .map(|v| (v * 255.).round() as i32);
            set(DWMWA_BORDER_COLOR, r | g << 8 | b << 16);
        }
        let shown = set(DWMWA_SYSTEMBACKDROP_TYPE, kind.0) && kind != DWMSBT_NONE;
        self.backdrop.set(shown);
        let all = if shown { -1 } else { 0 };
        let margins = MARGINS { cxLeftWidth: all, cxRightWidth: all, cyTopHeight: all, cyBottomHeight: all };
        // SAFETY: A live window and a local structure.
        unsafe {
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        }
    }

    fn restyle(&self) {
        let theme = Theme::read();
        self.theme.set(theme);
        self.motion.borrow_mut().enabled = theme.animate;
        self.rescale(self.scale.get());
        self.material();
        self.rebuild();
        self.invalidate();
    }

    pub(crate) fn invalidate(&self) {
        // SAFETY: Only marks the window for painting.
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd()), None, false);
        }
    }

    fn invalidate_rect(&self, rect: Rect) {
        // Focus rings and growing thumbs reach a little over the control.
        let area = pixels(rect.inset(-9.), self.scale.get());
        // SAFETY: As above, with a local rectangle.
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd()), Some(&area), false);
        }
    }

    fn size(&self) -> (i32, i32) {
        if let Some(grow) = &*self.grow.borrow() {
            return (grow.to.right - grow.to.left, grow.to.bottom - grow.to.top);
        }
        let mut client = RECT::default();
        // SAFETY: A live window and a local rectangle.
        unsafe {
            let _ = GetClientRect(self.hwnd(), &mut client);
        }
        (client.right, client.bottom)
    }

    /// Asks the view for its controls again and marks those that differ for painting.
    pub fn rebuild(&self) {
        let Ok(mut view) = self.view.try_borrow_mut() else { return self.stale.set(true) };
        self.stale.set(false);
        let (width, height) = self.size();
        if width == 0 || height == 0 {
            return;
        }
        let scale = self.scale.get();
        let canvas = self.canvas.borrow();
        let mut ui = Ui::new(&canvas, width as f32 / scale, height as f32 / scale);
        view.build(&mut ui);
        let Ui { nodes, viewport, extent, page, focus, .. } = ui;
        drop(view);
        drop(canvas);

        let old = self.nodes.replace(nodes);
        let moved = (viewport, extent) != (self.viewport.get(), self.extent.get());
        self.viewport.set(viewport);
        self.extent.set(extent);
        let first = self.page.get() == u32::MAX;
        let turned = self.page.replace(page) != page;
        if turned {
            self.scroll.set(0.);
            let mut motion = self.motion.borrow_mut();
            motion.tick();
            motion.start(SCROLL, Slot::Scroll, 0.);
            if !first {
                motion.start(SCROLL, Slot::Page, 1.);
            }
        }
        self.scroll.set(self.scroll.get().min(self.longest()).max(0.));

        let nodes = self.nodes.borrow();
        let dialog = nodes.iter().any(|n| n.layer == Layer::Dialog);
        if old.len() != nodes.len() || moved || turned {
            self.invalidate();
        } else {
            for (old, new) in old.iter().zip(&*nodes) {
                if old != new {
                    self.invalidate_rect(self.placed(old));
                    self.invalidate_rect(self.placed(new));
                }
            }
        }
        self.motion.borrow_mut().retain(|id| id >= SCROLL || nodes.iter().any(|n| n.id == id));
        let reachable = |id| nodes.iter().any(|n| n.id == id && self.usable(n, dialog));
        let mut target = self.focus.get();
        fn title(nodes: &[Node]) -> Option<&str> {
            nodes.iter().find(|n| matches!(n.kind, Kind::Dialog { .. })).map(|n| n.name.as_str())
        }
        let step = dialog && (self.dialog_focus.replace(focus) != focus || title(&old) != title(&nodes));
        // Windows sends the second press to the same window, even after a new page has reused the id.
        if turned || step || dialog != self.dialog.get() {
            self.last_press.set(0);
        }
        if dialog && !self.dialog.get() {
            self.before.set(target);
            target = focus;
        } else if !dialog && self.dialog.get() {
            target = self.before.get();
        } else if step || first || turned && focus != 0 {
            target = focus;
        }
        self.dialog.set(dialog);
        if dialog && !reachable(target) {
            target = focus;
        }
        if !reachable(target) {
            target = nodes.iter().find(|n| self.usable(n, dialog) && n.interactive()).map_or(0, |n| n.id);
        }
        drop(nodes);
        if target != self.focus.get() {
            self.set_focus(target, self.ring.get());
        }
        if self.fresh.take() {
            self.begin_edit(self.focus.get());
        }
        access::changed(self, &old);
    }

    fn longest(&self) -> f32 {
        (self.extent.get() - self.viewport.get().h).max(0.)
    }

    fn usable(&self, node: &Node, dialog: bool) -> bool {
        node.interactive() && node.enabled && (node.layer == Layer::Dialog) == dialog
    }

    /// Where a control is in the window at this moment.
    pub(crate) fn placed(&self, node: &Node) -> Rect {
        if node.layer == Layer::Scroll { node.rect.offset(0., -self.shown.get()) } else { node.rect }
    }

    fn with<T>(&self, id: Id, read: impl FnOnce(&Node) -> T) -> Option<T> {
        self.nodes.borrow().iter().find(|n| n.id == id && id != 0).map(read)
    }

    fn touch(&self, id: Id) {
        if let Some(rect) = self.with(id, |n| self.placed(n)) {
            self.invalidate_rect(rect);
        }
    }

    // Painting

    fn paint(&self) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: Begin and end are paired, and the DC is only used in between.
        unsafe {
            let dc = BeginPaint(self.hwnd(), &mut ps);
            let skip = self.skipped();
            let dirty = RECT { top: ps.rcPaint.top + skip, bottom: ps.rcPaint.bottom + skip, ..ps.rcPaint };
            let size = self.size();
            if let Ok(mut canvas) = self.canvas.try_borrow_mut()
                && dirty.right > dirty.left
                && dirty.bottom > dirty.top
            {
                self.motion.borrow_mut().tick();
                if let Err(e) = canvas.paint(dc, size, &dirty, skip, |canvas, clip| self.draw(canvas, clip)) {
                    debug_assert!(false, "{e}");
                }
            }
            let _ = EndPaint(self.hwnd(), &ps);
        }
        self.animate();
    }

    /// Pixels at the top of a growing flyout that are not visible yet.
    fn skipped(&self) -> i32 {
        let Some(top) = self.grow.borrow().as_ref().map(|g| g.to.top) else { return 0 };
        let mut now = RECT::default();
        // SAFETY: A live window and a local rectangle.
        unsafe {
            let _ = GetWindowRect(self.hwnd(), &mut now);
        }
        (now.top - top).max(0)
    }

    fn draw(&self, canvas: &Canvas, clip: Rect) {
        let theme = self.theme.get();
        let nodes = self.nodes.borrow();
        let edit = self.edit.borrow();
        let mut motion = self.motion.borrow_mut();
        if !self.backdrop.get() {
            canvas.fill(clip, 0., if self.flyout { theme.flyout } else { theme.base });
        }
        let target = self.scroll.get();
        let scroll = motion.to(SCROLL, Slot::Scroll, target, 167, Curve::Out);
        self.shown.set(scroll);
        // A new page slides up into place.
        let page = motion.to(SCROLL, Slot::Page, 0., 250, Curve::Out);
        let active = self.active.get() || self.owner.is_some();
        let mut painter = Painter { canvas, theme: &theme, motion: &mut motion };
        let mut each = |layer: Layer| {
            for node in nodes.iter().filter(|n| n.layer == layer) {
                let rect = self.placed(node);
                if !rect.inset(-50.).touches(&clip) && !matches!(node.kind, Kind::Tab { selected: true, .. }) {
                    continue;
                }
                let known = node.id != 0;
                let focus = known && active && node.id == self.focus.get();
                let state = State {
                    hover: known
                        && node.id == self.hover.get()
                        && matches!(self.press.get(), id if id == 0 || id == node.id),
                    press: known && node.id == self.press.get(),
                    focus,
                    ring: focus && self.ring.get(),
                    edit: if focus { edit.as_ref().map(|edit| (edit, self.caret.get())) } else { None },
                };
                painter.draw(node, rect, state);
            }
        };
        each(Layer::Fixed);
        let view = self.viewport.get();
        if view.h > 0. {
            canvas.group(view, page * 40., 1. - page, || each(Layer::Scroll));
        }
        each(Layer::Dialog);
        if let Some((_, thumb)) = self.thumb() {
            let wide = self.bar.get() || self.drag.get().is_some();
            let width = painter.motion.to(SCROLL, Slot::Bar, if wide { 6. } else { 2. }, 167, Curve::Out);
            let right = view.right() - 3.;
            if wide {
                let track = Rect::new(view.right() - BAR, view.y, BAR, view.h);
                canvas.fill(track, 6., theme.flyout);
            }
            canvas.fill(Rect::new(right - width, thumb.y, width, thumb.h), width / 2., theme.control_strong);
        }
    }

    /// The scroll bar's track and thumb, if there is anything to scroll.
    fn thumb(&self) -> Option<(Rect, Rect)> {
        let view = self.viewport.get();
        let longest = self.longest();
        if longest <= 0. || view.h <= 0. {
            return None;
        }
        let track = Rect::new(view.right() - BAR, view.y, BAR, view.h).pad(0., 4., 0., 4.);
        let height = (track.h * view.h / self.extent.get()).max(30.).min(track.h);
        let y = track.y + (track.h - height) * (self.shown.get() / longest).clamp(0., 1.);
        Some((track, Rect { y, h: height, ..track }))
    }

    fn animate(&self) {
        let busy = self.grow.borrow().is_some() || self.motion.borrow().moving().next().is_some();
        // SAFETY: The timer belongs to this window and sends plain messages.
        unsafe {
            if busy {
                SetTimer(Some(self.hwnd()), FRAMES, USER_TIMER_MINIMUM, None);
            } else {
                let _ = KillTimer(Some(self.hwnd()), FRAMES);
            }
        }
    }

    fn step(&self) {
        let done = self.grow.borrow().as_ref().map(|grow| {
            let passed = grow.start.elapsed().as_secs_f32() * 1000. / GROW;
            let share = if passed >= 1. || !self.theme.get().animate {
                1.
            } else {
                // The curve of `Curve::Out`, solved for its output.
                let t = passed.cbrt();
                t * t * (3. - 2. * t)
            };
            let mix = |a: i32, b: i32| a + ((b - a) as f32 * share).round() as i32;
            let (from, to) = (&grow.from, &grow.to);
            let (top, bottom) = (mix(from.top, to.top), mix(from.bottom, to.bottom));
            // SAFETY: A live window of this thread.
            unsafe {
                let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS;
                let _ = SetWindowPos(self.hwnd(), None, to.left, top, to.right - to.left, bottom - top, flags);
            }
            share == 1.
        });
        if let Some(done) = done {
            self.invalidate();
            if done {
                self.grow.replace(None);
            }
        }
        let moving: Vec<Id> = self.motion.borrow().moving().collect();
        if moving.contains(&SCROLL) {
            self.invalidate();
        } else if moving.contains(&PILL) {
            let tabs: Vec<Rect> = self
                .nodes
                .borrow()
                .iter()
                .filter(|n| matches!(n.kind, Kind::Tab { .. }))
                .map(|n| self.placed(n))
                .collect();
            tabs.into_iter().for_each(|rect| self.invalidate_rect(rect));
        }
        for id in moving {
            self.touch(id);
        }
        self.animate();
        // SAFETY: Paints at once, so that a busy queue does not hold back the animation.
        unsafe {
            let _ = UpdateWindow(self.hwnd());
        }
    }

    // Focus and typing

    fn set_focus(&self, id: Id, ring: bool) {
        let old = self.focus.replace(id);
        self.ring.set(ring);
        if old != id {
            self.end_edit(old);
            self.begin_edit(id);
            self.touch(old);
            access::focused(self, id);
        }
        self.touch(id);
    }

    /// Moves the focus for an assistive program.
    pub(crate) fn focus_from_outside(&self, id: Id) {
        let dialog = self.dialog.get();
        if self.nodes.borrow().iter().any(|n| n.id == id && self.usable(n, dialog)) {
            if self.owner.is_none() {
                self.activate();
            }
            self.set_focus(id, true);
            self.reveal(id);
        }
    }

    fn begin_edit(&self, id: Id) {
        let edit = self.with(id, |n| match &n.kind {
            Kind::Field { text, numeric } => Some(Edit::new(text, *numeric)),
            _ => None,
        });
        if let Some(Some(edit)) = edit {
            self.edit.replace(Some(edit));
            self.blink(true);
        }
    }

    /// Forgets what was typed; the field takes its text from the view again.
    fn refresh_edit(&self) {
        if self.edit.take().is_some() {
            self.fresh.set(true);
        }
    }

    fn end_edit(&self, id: Id) {
        if self.edit.take().is_some() {
            self.blink(false);
            self.deliver(id, Event::Typed);
        }
    }

    fn blink(&self, on: bool) {
        self.caret.set(true);
        // SAFETY: The timer belongs to this window and sends plain messages.
        unsafe {
            let time = GetCaretBlinkTime();
            if on && time != 0 && time != u32::MAX {
                SetTimer(Some(self.hwnd()), CARET, time, None);
            } else {
                let _ = KillTimer(Some(self.hwnd()), CARET);
            }
        }
    }

    /// Changes the text being edited and tells the view if that made a difference.
    fn edit(&self, change: impl FnOnce(&mut Edit) -> bool) {
        let id = self.focus.get();
        let typed = self.edit.borrow_mut().as_mut().and_then(|edit| change(edit).then(|| edit.text()));
        self.blink(true);
        self.touch(id);
        if let Some(text) = typed {
            self.deliver(id, Event::Typing(text));
        }
    }

    fn copy(&self, text: &str) -> bool {
        copy(self.hwnd(), text)
    }

    fn paste(&self) -> Option<String> {
        // SAFETY: The clipboard owns the block. It is only read up to its size while locked and open.
        unsafe {
            OpenClipboard(Some(self.hwnd())).ok()?;
            let text = GetClipboardData(CF_UNICODETEXT).ok().and_then(|data| {
                let block = HGLOBAL(data.0);
                let start = GlobalLock(block).cast::<u16>();
                if start.is_null() {
                    return None;
                }
                let length = (GlobalSize(block) / 2).min(256);
                let units = std::slice::from_raw_parts(start, length);
                let end = units.iter().position(|&c| c == 0).unwrap_or(length);
                let text = String::from_utf16_lossy(&units[..end]);
                let _ = GlobalUnlock(block);
                Some(text)
            });
            let _ = CloseClipboard();
            text
        }
    }

    // Pointer

    fn hit(&self, x: f32, y: f32) -> Id {
        let dialog = self.dialog.get();
        let view = self.viewport.get();
        self.nodes
            .borrow()
            .iter()
            .rev()
            .filter(|n| self.usable(n, dialog) && (n.layer != Layer::Scroll || view.contains(x, y)))
            .find(|n| {
                let slack = if matches!(n.kind, Kind::Toggle { .. } | Kind::Check { .. }) { -6. } else { 0. };
                self.placed(n).inset(slack).contains(x, y)
            })
            .map_or(0, |n| n.id)
    }

    fn point_at(&self, x: f32, y: f32) {
        if let Some(offset) = self.drag.get() {
            if let Some((track, thumb)) = self.thumb() {
                let share = (y - offset - track.y) / (track.h - thumb.h).max(1.);
                self.scroll_now(share * self.longest());
            }
            return;
        }
        let bar = self.thumb().is_some_and(|(track, _)| track.contains(x, y)) && !self.dialog.get();
        if self.bar.replace(bar) != bar {
            self.invalidate();
        }
        let id = if bar { 0 } else { self.hit(x, y) };
        let old = self.hover.replace(id);
        if old != id {
            self.touch(old);
            self.touch(id);
        }
        let press = self.press.get();
        if press != 0 {
            self.drag_to(press, x, y);
        }
        if !self.tracking.replace(true) {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd(),
                dwHoverTime: 0,
            };
            // SAFETY: Asks for one message when the pointer leaves.
            unsafe {
                let _ = TrackMouseEvent(&mut track);
            }
        }
    }

    /// Follows the pointer with controls that are dragged.
    fn drag_to(&self, id: Id, x: f32, y: f32) {
        let event = self.with(id, |n| {
            let rect = self.placed(n);
            match n.kind {
                Kind::Slider { step, last, curve, .. } => {
                    let to = draw::step_at(rect, x, last, curve);
                    (to != step).then_some(Event::Step(to))
                }
                Kind::Spectrum { .. } => {
                    Some(Event::Point(((x - rect.x) / rect.w).clamp(0., 1.), ((y - rect.y) / rect.h).clamp(0., 1.)))
                }
                _ => None,
            }
        });
        if let Some(Some(event)) = event {
            self.deliver(id, event);
        } else if let Some((edit, rect)) = self.edit.borrow_mut().as_mut().zip(self.with(id, |n| self.placed(n))) {
            edit.place(self.caret_at(edit, rect, x), true);
            self.touch(id);
        }
    }

    fn caret_at(&self, edit: &Edit, rect: Rect, x: f32) -> usize {
        let carets = self.canvas.borrow().carets(&edit.text(), Style::Body);
        let x = x - draw::field_text(rect).x;
        let near = |a: &f32, b: &f32| (a - x).abs().total_cmp(&(b - x).abs());
        carets.iter().enumerate().min_by(|a, b| near(a.1, b.1)).map_or(0, |(i, _)| i)
    }

    fn press_at(&self, x: f32, y: f32, double: bool) {
        let previous = self.last_press.take();
        if self.close_popup() {
            return;
        }
        if let Some((track, thumb)) = self.thumb()
            && track.contains(x, y)
            && !self.dialog.get()
        {
            if double && previous != SCROLL {
                return;
            }
            self.last_press.set(SCROLL);
            if thumb.contains(x, y) {
                self.drag.set(Some(y - thumb.y));
                self.capture();
            } else {
                let page = self.viewport.get().h * if y < thumb.y { -0.9 } else { 0.9 };
                self.scroll_to(self.scroll.get() + page);
            }
            return;
        }
        let id = self.hit(x, y);
        if id == 0 || double && previous != id {
            return;
        }
        self.last_press.set(id);
        self.set_focus(id, false);
        let resets = |kind: &Kind| matches!(kind, Kind::Slider { .. } | Kind::Field { numeric: true, .. });
        if double && self.with(id, |n| resets(&n.kind)) == Some(true) {
            self.deliver(id, Event::Reset);
            // The field shows the new value, selected for the next one.
            return self.refresh_edit();
        }
        self.press.set(id);
        self.capture();
        let rect = self.with(id, |n| self.placed(n)).unwrap_or_default();
        if let Some(edit) = self.edit.borrow_mut().as_mut() {
            if double {
                edit.select_all();
            } else {
                let at = self.caret_at(edit, rect, x);
                edit.place(at, key_down(VK_SHIFT));
            }
            return self.touch(id);
        }
        self.drag_to(id, x, y);
    }

    fn capture(&self) {
        // SAFETY: Released on button up or when Windows takes it away.
        unsafe {
            SetCapture(self.hwnd());
        }
    }

    fn release_at(&self, x: f32, y: f32) {
        self.drag.set(None);
        let id = self.press.replace(0);
        // SAFETY: Ends the capture of the press.
        unsafe {
            let _ = ReleaseCapture();
        }
        self.touch(id);
        if id != 0 && self.hit(x, y) == id {
            self.activate_control(id);
        }
        self.point_at(x, y);
    }

    /// What a click, Enter or Space does to a control.
    pub(crate) fn activate_control(&self, id: Id) {
        enum Act {
            Click,
            Open,
            Pick(Color, Color),
            Nothing,
        }
        let act = self.with(id, |n| match n.kind {
            _ if !n.enabled => Act::Nothing,
            Kind::Combo { .. } => Act::Open,
            Kind::Color { color, default } => Act::Pick(color, default),
            Kind::Slider { .. } | Kind::Spectrum { .. } | Kind::Field { .. } => Act::Nothing,
            _ => Act::Click,
        });
        match act {
            Some(Act::Click) => self.deliver(id, Event::Click),
            Some(Act::Open) => self.open_list(id),
            Some(Act::Pick(color, default)) => {
                let (width, height) = picker::SIZE;
                let _ = self.open_flyout(id, Box::new(Picker::new(color, default)), width, height);
            }
            _ => {}
        }
    }

    // Scrolling

    fn scroll_to(&self, to: f32) {
        self.scroll.set(to.clamp(0., self.longest()));
        self.invalidate();
    }

    /// Scrolls without an animation, for movements that follow the hand.
    fn scroll_now(&self, to: f32) {
        let to = to.clamp(0., self.longest());
        self.scroll.set(to);
        self.motion.borrow_mut().start(SCROLL, Slot::Scroll, to);
        self.shown.set(to);
        self.invalidate();
    }

    fn wheel(&self, delta: i32) {
        self.close_popup();
        let view = self.viewport.get().h;
        let notch = (view * 0.15).max(48.).min(view.max(1.)) * 1.2;
        let to = self.scroll.get() - delta as f32 / WHEEL_DELTA as f32 * notch;
        // Touch pads send many small steps that are smooth already.
        if delta.unsigned_abs() < WHEEL_DELTA { self.scroll_now(to) } else { self.scroll_to(to) }
    }

    pub(crate) fn reveal(&self, id: Id) {
        let Some((rect, layer)) = self.with(id, |n| (n.rect, n.layer)) else { return };
        if layer != Layer::Scroll {
            return;
        }
        let view = self.viewport.get();
        let (top, bottom) = (rect.y - view.y - 40., rect.bottom() - view.y + 40.);
        let now = self.scroll.get();
        if top < now {
            self.scroll_to(top);
        } else if bottom > now + view.h {
            self.scroll_to(bottom - view.h);
        }
    }

    // Keyboard

    fn stops(&self) -> Vec<Id> {
        let dialog = self.dialog.get();
        self.nodes
            .borrow()
            .iter()
            // The list of pages is one stop; the arrow keys move inside it.
            .filter(|n| self.usable(n, dialog) && !matches!(n.kind, Kind::Tab { selected: false, .. }))
            .map(|n| n.id)
            .collect()
    }

    fn tab(&self, back: bool) {
        let stops = self.stops();
        if stops.is_empty() {
            return;
        }
        let here = stops.iter().position(|&id| id == self.focus.get());
        let next = match here {
            Some(i) if back => (i + stops.len() - 1) % stops.len(),
            Some(i) => (i + 1) % stops.len(),
            None => 0,
        };
        self.set_focus(stops[next], true);
        self.reveal(stops[next]);
    }

    /// Moves between neighbours of the same kind, such as pages or rows of a list.
    fn neighbour(&self, step: i32, same: impl Fn(&Kind) -> bool) -> Id {
        let nodes = self.nodes.borrow();
        let rows: Vec<Id> = nodes.iter().filter(|n| n.id != 0 && n.enabled && same(&n.kind)).map(|n| n.id).collect();
        let last = rows.len() as i32 - 1;
        if last < 0 {
            return 0;
        }
        let here = rows.iter().position(|&id| id == self.focus.get()).map(|i| i as i32);
        let to = match (here, step) {
            (_, i32::MIN) => 0,
            (_, i32::MAX) => last,
            (None, _) => {
                if step < 0 {
                    last
                } else {
                    0
                }
            }
            // A menu starts over at its end.
            (Some(i), -1 | 1) if self.flyout && matches!(nodes[0].kind, Kind::MenuItem { .. }) => {
                (i + step).rem_euclid(last + 1)
            }
            (Some(i), _) => (i + step).clamp(0, last),
        };
        rows[to as usize]
    }

    /// Returns whether the key had a meaning here.
    fn key(&self, key: VIRTUAL_KEY, repeat: bool) -> bool {
        let popup = self.popup.borrow().clone();
        if let Some(popup) = popup {
            let toggles = key == VK_F4 || (key_down(VK_MENU) && matches!(key, VK_UP | VK_DOWN));
            if key == VK_ESCAPE || toggles {
                self.close_popup();
            } else if key == VK_TAB && popup.stops().len() < 2 {
                self.close_popup();
                self.tab(key_down(VK_SHIFT));
            } else {
                popup.key(key, repeat);
            }
            return true;
        }
        let (shift, control) = (key_down(VK_SHIFT), key_down(VK_CONTROL));
        if key == VK_TAB {
            self.tab(shift);
            return true;
        }
        let id = self.focus.get();
        let kind = self.with(id, |n| n.kind.clone());
        if !matches!(kind, None | Some(Kind::Field { .. })) && !self.ring.get() && !is_modifier(key) {
            self.ring.set(true);
            self.touch(id);
        }
        let taken = match kind {
            Some(Kind::Field { .. }) => self.field_key(key, shift, control, repeat),
            Some(Kind::Slider { step, last, page, .. }) => {
                let to = match key {
                    VK_LEFT | VK_DOWN => step - 1,
                    VK_RIGHT | VK_UP => step + 1,
                    VK_PRIOR => step + page,
                    VK_NEXT => step - page,
                    VK_HOME => 0,
                    VK_END => last,
                    _ => return self.plain_key(key),
                };
                self.deliver(id, Event::Step(to.clamp(0, last)));
                true
            }
            Some(Kind::Spectrum { hue, saturation, .. }) => {
                let by = if control { 0.1 } else { 0.01 };
                let (x, y) = match key {
                    VK_LEFT => (hue - by, saturation),
                    VK_RIGHT => (hue + by, saturation),
                    VK_UP => (hue, saturation + by),
                    VK_DOWN => (hue, saturation - by),
                    _ => return self.plain_key(key),
                };
                self.deliver(id, Event::Point(x.clamp(0., 1.), 1. - y.clamp(0., 1.)));
                true
            }
            Some(Kind::Combo { options, index, .. }) => {
                let last = options.len().saturating_sub(1);
                let to = match key {
                    VK_F4 | VK_RETURN | VK_SPACE => return self.open_by_key(id),
                    VK_UP | VK_DOWN if key_down(VK_MENU) => return self.open_by_key(id),
                    VK_UP | VK_LEFT => index.saturating_sub(1),
                    VK_DOWN | VK_RIGHT => (index + 1).min(last),
                    VK_HOME => 0,
                    VK_END => last,
                    _ => return self.plain_key(key),
                };
                if to != index {
                    self.deliver(id, Event::Choice(to));
                }
                true
            }
            Some(Kind::Toggle { on }) => {
                let click = match key {
                    VK_SPACE => true,
                    VK_LEFT | VK_DOWN | VK_HOME => on,
                    VK_RIGHT | VK_UP | VK_END => !on,
                    _ => return self.plain_key(key),
                };
                if click {
                    self.deliver(id, Event::Click);
                }
                true
            }
            Some(Kind::Tab { .. }) => {
                let step = match key {
                    VK_UP => -1,
                    VK_DOWN => 1,
                    VK_HOME => i32::MIN,
                    VK_END => i32::MAX,
                    VK_RETURN | VK_SPACE => 0,
                    _ => return self.plain_key(key),
                };
                let next = self.neighbour(step, |kind| matches!(kind, Kind::Tab { .. }));
                self.set_focus(next, true);
                self.deliver(next, Event::Click);
                true
            }
            Some(Kind::Row { .. } | Kind::MenuItem { .. }) => {
                let rows = (self.viewport.get().h / 37.).max(2.) as i32 - 1;
                let step = match key {
                    VK_UP => -1,
                    VK_DOWN => 1,
                    VK_PRIOR => -rows,
                    VK_NEXT => rows,
                    VK_HOME => i32::MIN,
                    VK_END => i32::MAX,
                    VK_RETURN | VK_SPACE => {
                        self.deliver(id, Event::Click);
                        return true;
                    }
                    _ => return self.plain_key(key),
                };
                let next = self.neighbour(step, |kind| matches!(kind, Kind::Row { .. } | Kind::MenuItem { .. }));
                self.set_focus(next, true);
                self.reveal(next);
                true
            }
            // Enter can still be down when a button gets the focus back from another window.
            Some(Kind::Button { .. } | Kind::CardButton { .. }) if key == VK_RETURN && repeat => true,
            Some(_) if matches!(key, VK_SPACE | VK_RETURN) => {
                self.activate_control(id);
                true
            }
            _ if self.flyout && matches!(key, VK_UP | VK_DOWN) => {
                self.set_focus(self.neighbour(if key == VK_UP { -1 } else { 1 }, |_| true), true);
                true
            }
            _ => return self.plain_key(key),
        };
        taken || self.plain_key(key)
    }

    fn open_by_key(&self, id: Id) -> bool {
        self.open_list(id);
        if let Some(popup) = &*self.popup.borrow() {
            popup.ring.set(true);
        }
        true
    }

    /// Keys with a meaning for the whole window.
    fn plain_key(&self, key: VIRTUAL_KEY) -> bool {
        let page = self.viewport.get().h * 0.9;
        match key {
            VK_ESCAPE | VK_RETURN if self.dialog.get() => {
                let event = if key == VK_ESCAPE { Event::Cancel } else { Event::Click };
                self.deliver(if key == VK_ESCAPE { 0 } else { self.focus.get() }, event);
            }
            VK_ESCAPE => self.deliver(0, Event::Cancel),
            _ if self.extent.get() <= self.viewport.get().h => return false,
            VK_PRIOR => self.scroll_to(self.scroll.get() - page),
            VK_NEXT => self.scroll_to(self.scroll.get() + page),
            VK_HOME => self.scroll_to(0.),
            VK_END => self.scroll_to(f32::MAX),
            _ => return false,
        }
        true
    }

    fn field_key(&self, key: VIRTUAL_KEY, shift: bool, control: bool, repeat: bool) -> bool {
        let motion = match key {
            VK_LEFT => Some(Move::Left),
            VK_RIGHT => Some(Move::Right),
            VK_HOME => Some(Move::Home),
            VK_END => Some(Move::End),
            _ => None,
        };
        if let Some(motion) = motion {
            self.edit(|edit| {
                edit.step(motion, shift);
                false
            });
            return true;
        }
        let chosen = || self.edit.borrow().as_ref().map(Edit::selected).filter(|text| !text.is_empty());
        match key {
            VK_BACK => self.edit(|edit| edit.delete(false)),
            VK_DELETE => self.edit(|edit| edit.delete(true)),
            VK_A if control => self.edit(|edit| {
                edit.select_all();
                false
            }),
            VK_C | VK_X if control => {
                if let Some(text) = chosen()
                    && self.copy(&text)
                    && key == VK_X
                {
                    self.edit(|edit| edit.delete(false));
                }
            }
            VK_V if control => {
                if let Some(text) = self.paste() {
                    self.edit(|edit| edit.insert(&text));
                }
            }
            VK_RETURN => {
                // Shows the accepted value, selected for the next one.
                self.refresh_edit();
                self.deliver(self.focus.get(), Event::Typed);
                // In a dialog, the highlighted button answers to Enter from every field.
                let default = |n: &&Node| n.enabled && matches!(n.kind, Kind::Button { look: Look::Accent, .. });
                let button = self.nodes.borrow().iter().rfind(default).map(|n| n.id);
                if let Some(id) = button.filter(|_| self.dialog.get() && !repeat) {
                    self.deliver(id, Event::Click);
                }
            }
            _ => return false,
        }
        true
    }

    fn character(&self, unit: u32) {
        let popup = self.popup.borrow().clone();
        if let Some(popup) = popup {
            return popup.character(unit);
        }
        let Some(character) = char::from_u32(unit).filter(|c| !c.is_control()) else { return };
        let id = self.focus.get();
        if self.edit.borrow().is_some() {
            return self.edit(|edit| edit.insert(character.encode_utf8(&mut [0; 4])));
        }
        // Typing a letter jumps to the next entry that starts with it.
        let starts = |text: &str| text.chars().next().is_some_and(|c| c.to_lowercase().eq(character.to_lowercase()));
        let next = |names: &[(Id, &str)], here: Id| {
            let at = names.iter().position(|n| n.0 == here).map_or(0, |i| i + 1);
            names.iter().cycle().skip(at).take(names.len()).find(|n| starts(n.1)).map(|n| n.0)
        };
        let nodes = self.nodes.borrow();
        if let Some(Kind::Combo { options, index, .. }) = nodes.iter().find(|n| n.id == id).map(|n| &n.kind) {
            let names: Vec<_> = options.iter().enumerate().map(|(i, text)| (i as Id, *text)).collect();
            if let Some(to) = next(&names, *index as Id) {
                self.deliver(id, Event::Choice(to as usize));
            }
            return;
        }
        let rows: Vec<_> = nodes
            .iter()
            .filter(|n| n.enabled && matches!(n.kind, Kind::Row { .. } | Kind::MenuItem { .. }))
            .map(|n| (n.id, n.name.as_str()))
            .collect();
        let to = next(&rows, id);
        drop(nodes);
        if let Some(to) = to {
            self.set_focus(to, true);
            self.reveal(to);
        }
    }

    // Flyouts

    /// Closes an open flyout. Returns whether there was one.
    pub(crate) fn close_popup(&self) -> bool {
        let Some(popup) = self.popup.take() else { return false };
        if let Some((_, id)) = &popup.owner {
            access::expanded(self, *id, false);
            self.touch(*id);
        }
        true
    }

    fn screen(&self, rect: Rect) -> RECT {
        let r = pixels(rect, self.scale.get());
        let mut corner = POINT { x: r.left, y: r.top };
        // SAFETY: Converts one local point.
        unsafe {
            let _ = ClientToScreen(self.hwnd(), &mut corner);
        }
        RECT { left: corner.x, top: corner.y, right: corner.x + r.right - r.left, bottom: corner.y + r.bottom - r.top }
    }

    pub(crate) fn screen_rect(&self, node: &Node) -> RECT {
        let mut rect = self.placed(node);
        if node.layer == Layer::Scroll {
            // What is scrolled away has no size.
            let view = self.viewport.get();
            let top = rect.y.clamp(view.y, view.bottom());
            rect = Rect { y: top, h: (rect.bottom().clamp(view.y, view.bottom()) - top).max(0.), ..rect };
        }
        self.screen(rect)
    }

    pub(crate) fn open_list(&self, id: Id) {
        if self.close_popup() {
            return;
        }
        let Some((rect, options, index, groups)) = self
            .with(id, |n| {
                let Kind::Combo { options, index, groups } = &n.kind else { return None };
                Some((self.placed(n), options.clone(), *index, groups.clone()))
            })
            .flatten()
        else {
            return;
        };
        let widest = options.iter().map(|o| self.canvas.borrow().measure(o, Style::Body, None).0).fold(0., f32::max);
        let width = rect.w.max(widest + 46.);
        let list = List::new(options, index, groups);
        let height = list.height();
        // The chosen row opens right over the box.
        let top = rect.y + rect.h / 2. - list.middle(index);
        let _ = self.pop(id, Box::new(list), Rect::new(rect.x, top, width, height), rect.y + rect.h / 2.);
    }

    /// Opens a flyout below the control `id`, or above it if there is more room.
    pub fn open_flyout(&self, id: Id, view: Box<dyn View>, width: f32, height: f32) -> Result<()> {
        if self.close_popup() {
            return Ok(());
        }
        let Some(rect) = self.with(id, |n| self.placed(n)) else { return Ok(()) };
        let anchor = self.screen(rect);
        let work = work_area(&anchor);
        let needed = ((height + 4.) * self.scale.get()) as i32;
        let below = work.bottom - anchor.bottom >= needed || work.bottom - anchor.bottom >= anchor.top - work.top;
        let y = if below { rect.bottom() + 4. } else { rect.y - 4. - height };
        let place = Rect::new(rect.right() - width, y, width, height);
        self.pop(id, view, place, if below { y } else { y + height })
    }

    /// Opens a flyout at `place`, which grows from the height `from`. All in this window's coordinates.
    fn pop(&self, id: Id, view: Box<dyn View>, place: Rect, from: f32) -> Result<()> {
        let window = Self::create(
            FLYOUT,
            "",
            WS_POPUP,
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            Some((self.me.clone(), id)),
            None,
            view,
        )?;
        window.rescale(self.scale.get());
        let from = self.screen(Rect::new(0., from, 0., 0.)).top;
        window.place_flyout(self.screen(place), from);
        window.active.set(true);
        self.popup.replace(Some(window));
        access::expanded(self, id, true);
        Ok(())
    }

    /// Moves a new flyout fully onto its display, builds it and starts its opening animation.
    fn place_flyout(&self, place: RECT, from: i32) {
        let work = work_area(&place);
        let (width, height) = (place.right - place.left, (place.bottom - place.top).min(work.bottom - work.top));
        let left = place.left.min(work.right - width).max(work.left);
        let top = place.top.min(work.bottom - height).max(work.top);
        let to = RECT { left, top, right: left + width, bottom: top + height };
        let middle = from.clamp(to.top, to.bottom);
        let half = |edge: i32| middle + (edge - middle) / 2;
        let start = RECT { top: half(to.top), bottom: half(to.bottom), ..to };
        self.grow.replace(Some(Grow { start: Instant::now(), from: start, to }));
        self.rebuild();
        self.reveal(self.focus.get());
        self.motion.borrow_mut().start(SCROLL, Slot::Scroll, self.scroll.get());
        self.shown.set(self.scroll.get());
        self.step();
        self.show();
    }

    /// Opens a menu of its own, such as the one of the icon in the notification area.
    pub(crate) fn open_menu(
        view: Box<dyn View>,
        size: impl FnOnce(&Canvas) -> (f32, f32),
        anchor: MenuAnchor,
    ) -> Result<Rc<Self>> {
        let ex = WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        let window = Self::create(FLYOUT, "", WS_POPUP, ex, None, None, view)?;
        let MenuAnchor { x, y, above } = anchor;
        let at = RECT { left: x, top: y, right: x + 1, bottom: y + 1 };
        let (mut dpi_x, mut dpi_y) = (96, 96);
        // SAFETY: The nearest monitor always exists. Both outputs are local.
        unsafe {
            let monitor = MonitorFromRect(&at, MONITOR_DEFAULTTONEAREST);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
            // The window must be there before it is scaled, or Windows would send it a change of scale later.
            SetWindowPos(window.hwnd(), None, x, y, 0, 0, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE)?;
        }
        window.rescale(dpi_x as f32 / 96.);
        let scale = window.scale();
        let (width, height) = size(&window.canvas.borrow());
        let (w, h) = ((width * scale).round() as i32, (height * scale).round() as i32);
        let top = if above { y - h } else { y };
        window.place_flyout(RECT { left: x, top, right: x + w, bottom: top + h }, y);
        Ok(window)
    }

    fn message(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let hwnd = self.hwnd();
        let at = || {
            let (x, y) = point(l);
            (x / self.scale.get(), (y + self.skipped() as f32) / self.scale.get())
        };
        match message {
            WM_PAINT => self.paint(),
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_TIMER if w.0 == FRAMES => self.step(),
            WM_TIMER if w.0 == CARET => {
                self.caret.set(!self.caret.get());
                self.touch(self.focus.get());
            }
            WM_SIZE if !self.flyout => {
                self.close_popup();
                self.rebuild();
                self.invalidate();
            }
            WM_MOVE if !self.flyout => {
                self.close_popup();
            }
            WM_GETMINMAXINFO if self.min.is_some() => {
                let (width, height) = self.min.unwrap_or_default();
                let scale = self.scale.get();
                let mut frame =
                    RECT { right: (width * scale) as i32, bottom: (height * scale) as i32, ..Default::default() };
                // SAFETY: Windows passes a valid structure with this message. Another program could send it without one.
                unsafe {
                    let dpi = (scale * 96.) as u32;
                    let _ = AdjustWindowRectExForDpi(&mut frame, WS_OVERLAPPEDWINDOW, false, Default::default(), dpi);
                    if let Some(info) = (l.0 as *mut MINMAXINFO).as_mut() {
                        info.ptMinTrackSize = POINT { x: frame.right - frame.left, y: frame.bottom - frame.top };
                    }
                }
            }
            WM_DPICHANGED => {
                // Windows never goes below 96. Another program could send a zero, which nothing can be divided by.
                self.rescale((w.0 & 0xffff).max(96) as f32 / 96.);
                // SAFETY: Windows suggests a rectangle with this message. Another program could send it without one.
                if let Some(r) = unsafe { (l.0 as *const RECT).as_ref() }.filter(|_| !self.flyout) {
                    // SAFETY: Moves a live window of this thread.
                    unsafe {
                        let flags = SWP_NOZORDER | SWP_NOACTIVATE;
                        let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, flags);
                    }
                }
                self.rebuild();
                self.invalidate();
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
                self.restyle();
                return None;
            }
            WM_ACTIVATE => {
                let active = w.0 & 0xffff != 0;
                self.active.set(active);
                if active && self.edit.borrow().is_none() {
                    self.begin_edit(self.focus.get());
                }
                if !active {
                    self.close_popup();
                    if self.flyout {
                        self.close();
                    }
                    self.end_edit(self.focus.get());
                }
                self.touch(self.focus.get());
                // The default handling gives the window the keyboard.
                return None;
            }
            WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN => {
                self.close_popup();
                return None;
            }
            WM_MOUSEACTIVATE if self.owner.is_some() => return Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_MOUSEMOVE => {
                let (x, y) = at();
                self.point_at(x, y);
            }
            WM_MOUSELEAVE => {
                self.tracking.set(false);
                if self.press.get() == 0 && self.drag.get().is_none() {
                    self.touch(self.hover.replace(0));
                    if self.bar.replace(false) {
                        self.invalidate();
                    }
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let (x, y) = at();
                self.press_at(x, y, message == WM_LBUTTONDBLCLK);
            }
            WM_LBUTTONUP => {
                let (x, y) = at();
                self.release_at(x, y);
            }
            WM_RBUTTONUP if self.flyout && self.owner.is_none() => {
                // Menus of the notification area also take the other button.
                let (x, y) = at();
                let id = self.hit(x, y);
                if id != 0 {
                    self.activate_control(id);
                }
            }
            WM_RBUTTONDOWN => {
                self.close_popup();
            }
            WM_CAPTURECHANGED => {
                self.drag.set(None);
                self.touch(self.press.replace(0));
            }
            WM_MOUSEWHEEL => self.wheel((w.0 >> 16) as i16 as i32),
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let key = VIRTUAL_KEY(w.0 as u16);
                let wanted = message == WM_KEYDOWN || matches!(key, VK_UP | VK_DOWN);
                if !wanted || !self.key(key, l.0 & (1 << 30) != 0) {
                    return None;
                }
            }
            WM_CHAR => self.character(w.0 as u32),
            WM_SETCURSOR if l.0 as u32 & 0xffff == HTCLIENT => {
                let shape = self.with(self.hover.get(), |n| match n.kind {
                    Kind::Field { .. } => IDC_IBEAM,
                    _ => IDC_ARROW,
                });
                // SAFETY: Loads a shared system cursor.
                unsafe {
                    SetCursor(LoadCursorW(None, shape.unwrap_or(IDC_ARROW)).ok());
                }
                return Some(LRESULT(1));
            }
            WM_DROPFILES => {
                let drop = HDROP(w.0 as _);
                let mut buffer = vec![0; 32768];
                // SAFETY: The handle came with this message and is released once.
                let length = unsafe {
                    let length = DragQueryFileW(drop, 0, Some(&mut buffer)) as usize;
                    DragFinish(drop);
                    length
                };
                if (1..buffer.len()).contains(&length) {
                    self.deliver(0, Event::Drop(OsString::from_wide(&buffer[..length]).into()));
                }
            }
            WM_GETOBJECT => return access::object(self, w, l),
            WM_CLOSE => {
                let free = self.view.try_borrow_mut().is_ok_and(|mut view| view.closing(self));
                if free {
                    // SAFETY: A live window of this thread. The object itself stays until its owner lets go.
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                }
            }
            WM_DESTROY => {
                self.close_popup();
                access::gone(hwnd);
                if self.owner.is_none() {
                    // SAFETY: Ends the message loop of this thread.
                    unsafe { PostQuitMessage(0) };
                }
            }
            EVENTS => self.dispatch(),
            WM_APP..EVENTS => {
                if let Ok(mut view) = self.view.try_borrow_mut() {
                    view.message(self, message, w.0);
                }
                self.rebuild();
            }
            _ => return None,
        }
        if self.stale.get() && self.view.try_borrow_mut().is_ok() {
            self.rebuild();
        }
        Some(LRESULT(0))
    }
}

fn is_modifier(key: VIRTUAL_KEY) -> bool {
    matches!(key, VK_SHIFT | VK_CONTROL | VK_MENU | VK_LWIN | VK_RWIN)
}

/// Puts text on the clipboard.
pub fn copy(owner: HWND, text: &str) -> bool {
    let data: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: The block has room for the whole terminated text. Windows owns it once it has accepted it.
    unsafe {
        let Ok(block) = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2) else { return false };
        let mut copied = false;
        let start = GlobalLock(block).cast::<u16>();
        if !start.is_null() {
            start.copy_from_nonoverlapping(data.as_ptr(), data.len());
            let _ = GlobalUnlock(block);
            if OpenClipboard(Some(owner)).is_ok() {
                copied = EmptyClipboard().is_ok() && SetClipboardData(CF_UNICODETEXT, Some(HANDLE(block.0))).is_ok();
                let _ = CloseClipboard();
            }
        }
        if !copied {
            let _ = GlobalFree(Some(block));
        }
        copied
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let hwnd = self.hwnd.replace(HWND::default());
        if !hwnd.is_invalid() {
            // SAFETY: The window belongs to this object and thread. Without the pointer, its last messages no longer
            // reach the object that is going away.
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                access::gone(hwnd);
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

/// The object behind a window of this thread.
pub(crate) fn find(hwnd: HWND) -> Option<Rc<Window>> {
    // SAFETY: The pointer was set by `procedure` and is removed before the object goes away. Both only happen on the
    // thread that created the window, which is checked first.
    unsafe {
        if GetWindowThreadProcessId(hwnd, None) != GetCurrentThreadId() {
            return None;
        }
        (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Window).as_ref().and_then(|window| window.me.upgrade())
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: The creation parameter is the object that creates this window. Keeping a count of it for the duration of
    // the message keeps it alive even if the message closes its window.
    unsafe {
        if message == WM_NCCREATE {
            let window = (*(l.0 as *const CREATESTRUCTW)).lpCreateParams as *const Window;
            // An `isize`, but an `i32` in 32-bit programs such as setup.
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, window as _);
            (*window).hwnd.set(hwnd);
        }
        if let Some(window) = find(hwnd) {
            if message == WM_NCDESTROY {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                window.hwnd.set(HWND::default());
            } else if let Some(result) = window.message(message, w, l) {
                return result;
            }
        }
        DefWindowProcW(hwnd, message, w, l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_double_click_stays_on_the_first_control_and_page() {
        struct Dialog(Rc<Cell<(u32, bool)>>);
        impl View for Dialog {
            fn build(&mut self, ui: &mut Ui) {
                let place = Rect::new(0., 0., 80., 32.);
                let (page, confirm) = self.0.get();
                ui.page(page);
                ui.dialog(1);
                ui.add(0, place, Kind::Dialog { footer: 0. }, if confirm { "Remove?" } else { "Update?" });
                ui.add(1, place, Kind::Button { look: Look::Link, glyph: None }, "Remove the wallpaper");
                ui.add(2, place.offset(80., 0.), Kind::Button { look: Look::Standard, glyph: None }, "Remove");
                ui.add(3, place.offset(0., 36.), Kind::Field { text: "2".into(), numeric: true }, "Value");
                let slider = Kind::Slider {
                    step: 1,
                    last: 2,
                    page: 1,
                    range: (0., 2.),
                    value: 1.,
                    curve: 1.,
                    track: crate::Track::Plain,
                };
                ui.add(4, place.offset(80., 36.), slider, "Speed");
            }
            fn event(&mut self, _: &Window, _: Id, _: Event) {}
        }
        let options = Options { title: "", size: (160., 80.), min: None, files: false };
        let state = Rc::new(Cell::new((0, false)));
        let window = Window::open(&options, Box::new(Dialog(state.clone()))).unwrap();
        let click = |x, y, double| {
            window.press_at(x, y, double);
            window.release_at(x, y);
            window.queue.take()
        };
        assert_eq!(click(79., 12., false).back(), Some(&(1, Event::Click)));
        assert!(click(81., 12., true).is_empty());
        for step in [(0, true), (1, true)] {
            click(10., 12., false);
            state.set(step);
            window.rebuild();
            assert!(click(10., 12., true).is_empty());
        }
        for (x, id) in [(20., 3), (100., 4)] {
            click(x, 48., false);
            assert!(click(x, 48., true).contains(&(id, Event::Reset)));
        }
    }

    #[test]
    fn enter_twice_on_remove_cancels() {
        struct Dialog(Rc<Cell<Id>>);
        impl View for Dialog {
            fn build(&mut self, ui: &mut Ui) {
                let confirming = self.0.get() == 2;
                ui.dialog(if confirming { 3 } else { 1 });
                let button = Kind::Button { look: Look::Standard, glyph: None };
                let place = Rect::new(0., 0., 80., 32.);
                if !confirming {
                    ui.add(2, place, button.clone(), "Remove");
                }
                ui.add(1, place, button.clone(), if confirming { "Delete" } else { "Update" });
                ui.add(3, place, button, "Cancel");
            }

            fn event(&mut self, _: &Window, id: Id, _: Event) {
                self.0.set(id);
            }
        }
        let clicked = Rc::new(Cell::new(0));
        let options = Options { title: "", size: (160., 80.), min: None, files: false };
        let window = Window::open(&options, Box::new(Dialog(clicked.clone()))).unwrap();
        window.focus.set(2);
        window.rebuild();
        for want in [2, 3] {
            window.message(WM_KEYDOWN, WPARAM(VK_RETURN.0.into()), LPARAM(1));
            window.dispatch();
            assert_eq!(clicked.get(), want);
        }
    }

    #[test]
    fn enter_activates_a_button_once_and_space_still_repeats() {
        struct Button;
        impl View for Button {
            fn build(&mut self, ui: &mut Ui) {
                let button = Kind::Button { look: Look::Standard, glyph: None };
                ui.add(1, Rect::new(0., 0., 80., 32.), button, "Align");
            }
            fn event(&mut self, _: &Window, _: Id, _: Event) {}
        }

        let options = Options { title: "", size: (160., 80.), min: None, files: false };
        let window = Window::open(&options, Box::new(Button)).unwrap();
        window.focus.set(1);
        for (key, flags, clicks) in [(VK_RETURN, 1, 1), (VK_RETURN, 1 | (1 << 30), 1), (VK_SPACE, 1 | (1 << 30), 2)] {
            window.message(WM_KEYDOWN, WPARAM(key.0.into()), LPARAM(flags));
            assert_eq!(window.queue.borrow().len(), clicks);
        }
    }
}
