//! The icon in the notification area and its menu.
use crate::{Result, args::Command, settings_ui, startup, win::TRAY};
use crosswave_ui::{Item, MenuAnchor, show_menu};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};
use windows::Win32::{
    Foundation::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Shell::*, WindowsAndMessaging::*},
};

// White crest over blue, legible on either taskbar colour.
fn icon() -> windows::core::Result<HICON> {
    let mut pixels = [0u32; 32 * 32];
    let mut mask = [255u8; 32 * 4];
    for (i, pixel) in pixels.iter_mut().enumerate() {
        let x = (i % 32) as f32 - 15.5;
        let y = (i / 32) as f32 - 15.5;
        if x * x + y * y < 244. {
            mask[i / 8] &= !(128 >> (i % 8));
            *pixel = if (y - 4. * (x * 0.22).sin()).abs() < 2.2 { 0xffffffff } else { 0xff247ae0 };
        }
    }
    // SAFETY: 32 rows each of DWORD-aligned 1-bit AND and 32-bit BGRA
    // XOR data. CreateIcon copies both buffers.
    unsafe { CreateIcon(Some(GetModuleHandleW(None)?.into()), 32, 32, 1, 32, mask.as_ptr(), pixels.as_ptr().cast()) }
}

pub struct Tray {
    data: NOTIFYICONDATAW,
    pub added: bool,
}

impl Tray {
    pub fn new(hwnd: HWND) -> Result<Self> {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: TRAY,
            hIcon: icon()?,
            ..Default::default()
        };
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let mut tray = Self { data, added: false };
        tray.tip("Crosswave");
        Ok(tray)
    }

    /// What the icon says under the mouse.
    pub fn tip(&mut self, text: &str) {
        let Some(room) = self.data.szTip.len().checked_sub(1) else { return };
        self.data.szTip.fill(0);
        for (dest, c) in self.data.szTip[..room].iter_mut().zip(text.encode_utf16()) {
            *dest = c;
        }
        self.install();
    }

    pub fn install(&mut self) {
        // SAFETY: Persistent icon and controller, fully sized structure.
        self.added = unsafe {
            let added =
                Shell_NotifyIconW(NIM_ADD, &self.data).as_bool() || Shell_NotifyIconW(NIM_MODIFY, &self.data).as_bool();
            // Version 4 reports the keyboard and where the menu should open.
            added && Shell_NotifyIconW(NIM_SETVERSION, &self.data).as_bool()
        };
        if !self.added {
            crate::log!("waiting for Explorer's notification area");
        }
    }
}

static MENU_OPEN: AtomicBool = AtomicBool::new(false);

/// What the icon's menu needs to know.
pub struct MenuState {
    pub paused: bool,
    pub folder: PathBuf,
    /// Where the person clicked, or the icon for the keyboard.
    pub at: (i32, i32),
    pub keyboard: bool,
}

/// Shows the icon's menu on a thread of its own, because it would stop the wave while it is open.
pub fn menu(controller: HWND, state: MenuState) {
    if MENU_OPEN.swap(true, Ordering::AcqRel) {
        return;
    }
    let controller = controller.0 as usize;
    let thread = std::thread::Builder::new().spawn(move || {
        match crate::win::Com::init().map_err(Into::into).and_then(|_com| choose(&state)) {
            Ok(Some(command)) => crate::win::send(HWND(controller as _), command),
            Ok(None) if state.keyboard => focus(HWND(controller as _)),
            Ok(None) => {}
            Err(e) => crate::log!("menu: {e}"),
        }
        MENU_OPEN.store(false, Ordering::Release);
    });
    if let Err(e) = thread {
        crate::log!("menu: {e}");
        MENU_OPEN.store(false, Ordering::Release);
    }
}

/// Gives the keyboard back to the notification area.
fn focus(controller: HWND) {
    let data =
        NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: controller, uID: 1, ..Default::default() };
    // SAFETY: Names our icon in a fully sized structure.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_SETFOCUS, &data);
    }
}

fn choose(state: &MenuState) -> Result<Option<Command>> {
    let start = startup::enabled();
    let items = vec![
        Item::new(1, "Settings"),
        Item::new(2, if state.paused { "Resume" } else { "Pause" }),
        Item::checked(3, "Start with Windows", start),
        Item::Divider,
        Item::new(4, "Open settings folder"),
        Item::new(5, "About Crosswave"),
        Item::Divider,
        Item::new(6, "Exit"),
    ];
    let (x, y) = state.at;
    match show_menu(items, MenuAnchor { x, y, above: true }, state.keyboard)? {
        Some(1) => return Ok(Some(Command::Settings)),
        Some(2) => return Ok(Some(if state.paused { Command::Resume } else { Command::Pause })),
        Some(3) => startup::set(!start)?,
        Some(4) => settings_ui::open_path(&state.folder)?,
        Some(5) => return Ok(Some(Command::About)),
        Some(6) => return Ok(Some(Command::Exit)),
        _ => {}
    }
    Ok(None)
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: Remove our icon before releasing it and its callback HWND.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
            let _ = DestroyIcon(self.data.hIcon);
        }
    }
}
