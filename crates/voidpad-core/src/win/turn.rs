//! Takes turns with the other programs that have VoidPad in them, so that one
//! gesture never counts twice. Everything here is waited for, never polled, and
//! Windows passes the turn on by itself if a program crashes.
//!
//! - The mutex `Active` belongs to whoever handles the gestures.
//! - The mutex `App` belongs to the VoidPad app for as long as it runs. An
//!   extension only passes through it, so it waits there until the app is gone.
//! - The event `MakeRoom` asks the active extension to stop.
//!
//! A mutex belongs to a thread, so all of this happens on the input thread.

use super::util::wide;
use crate::Role;
use std::ptr::null;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading::{CreateEventW, CreateMutexW, ReleaseMutex, ResetEvent, SetEvent};

#[derive(Clone, Copy, PartialEq, Eq)]
enum At {
    App,
    Active,
    Mine,
}

pub struct Turn {
    role: Role,
    app: HANDLE,
    active: HANDLE,
    make_room: HANDLE,
    at: At,
}

impl Turn {
    pub fn new(role: Role) -> Option<Turn> {
        let mutex = |name: &str| unsafe { CreateMutexW(null(), 0, wide(name).as_ptr()) };
        let app = mutex(r"Local\VoidPad.Turn.App");
        let active = mutex(r"Local\VoidPad.Turn.Active");
        // Resets itself once someone has seen it.
        let make_room = unsafe { CreateEventW(null(), 0, 0, wide(r"Local\VoidPad.Turn.MakeRoom").as_ptr()) };
        let turn = Turn { role, app, active, make_room, at: At::App };
        if [app, active, make_room].iter().any(|h| h.is_null()) {
            return None;
        }
        turn.ask();
        Some(turn)
    }

    fn ask(&self) {
        if self.role == Role::App {
            unsafe { SetEvent(self.make_room) };
        }
    }

    pub fn mine(&self) -> bool {
        self.at == At::Mine
    }

    /// What to wait for now. Call `next` when it comes.
    pub fn handle(&self) -> Option<HANDLE> {
        match (self.at, self.role) {
            (At::App, _) => Some(self.app),
            (At::Active, _) => Some(self.active),
            (At::Mine, Role::Extension) => Some(self.make_room),
            (At::Mine, Role::App) => None,
        }
    }

    pub fn next(&mut self) {
        self.at = match self.at {
            At::App => {
                // Again, because another extension may have become active meanwhile.
                self.ask();
                At::Active
            }
            At::Active => {
                if self.role == Role::Extension {
                    unsafe {
                        // Left over from an app that is gone: this holds `App`, so none is running.
                        // An app that is waiting for `App` asks again once it has it.
                        ResetEvent(self.make_room);
                        ReleaseMutex(self.app);
                    }
                }
                At::Mine
            }
            At::Mine => {
                unsafe { ReleaseMutex(self.active) };
                At::App
            }
        };
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        unsafe {
            if self.at == At::Mine {
                ReleaseMutex(self.active);
            }
            if self.at == At::Active || (self.at == At::Mine && self.role == Role::App) {
                ReleaseMutex(self.app);
            }
            for h in [self.app, self.active, self.make_room] {
                if !h.is_null() {
                    CloseHandle(h);
                }
            }
        }
    }
}
