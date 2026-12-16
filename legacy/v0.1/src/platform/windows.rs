//! Windows 实现：低级鼠标/键盘钩子 + ClipCursor 锁光标。
//!
//! 为什么不用 BlockInput：那是系统全局状态，进程被强杀也不解除（实测过，只能重启）；
//! 低级钩子是本进程内的，进程一死钩子自动摘除，键鼠立刻恢复。

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, GetAsyncKeyState, KEYEVENTF_KEYUP};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, ClipCursor, GetCursorPos, GetMessageW, SetWindowsHookExW, KBDLLHOOKSTRUCT,
    LLKHF_UP, MSG, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_LBUTTONDOWN, WM_RBUTTONDOWN, WM_RBUTTONUP,
};

use crate::bus;
use crate::state::Shared;
use crate::SHARED;
use crate::CONFIG;

/// 本机触发状态变化后广播给其他机器（钩子回调里扔线程做）
fn broadcast_lock(state: &Shared) {
    if let Some(cfg) = CONFIG.get() {
        bus::send(cfg, &state.host, "lock", "set", state.is_locked());
    }
}

/// 连击窗口：右键按住后，700ms 内左键三次
const CLICK_WINDOW: Duration = Duration::from_millis(700);
/// 锁状态应用点：真正的光标限制（无回弹）。
///
/// `ClipCursor(1×1)` 是系统级限制，光标根本出不去，比定时拉回干净。
/// 代价：进程被强杀后不释放——所以 `run()` 启动时先无条件 `ClipCursor(NULL)` 自愈。
pub fn apply(state: &Shared) {
    unsafe {
        if state.is_locked() {
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let r = RECT {
                left: p.x,
                top: p.y,
                right: p.x + 1,
                bottom: p.y + 1,
            };
            let _ = ClipCursor(Some(&r));
        } else {
            let _ = ClipCursor(None);
            // 解锁时补一次修饰键 keyup，防止锁定期间丢掉的 keyup 让 Alt/Ctrl 卡住
            release_modifiers();
        }
    }
}

/// 启动自愈：清掉上次可能残留的 ClipCursor（强杀会留，正常退出不会）。
pub fn clear_residual_lock() {
    unsafe {
        let _ = ClipCursor(None);
    }
}

unsafe extern "system" fn mouse_proc(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        if let Some(state) = SHARED.get() {
            match w.0 as u32 {
                x if x == WM_RBUTTONDOWN => {
                    state.rbutton_down.store(true, Ordering::SeqCst);
                }
                x if x == WM_RBUTTONUP => {
                    state.rbutton_down.store(false, Ordering::SeqCst);
                    if let Ok(mut c) = state.clicks.lock() {
                        c.clear();
                    }
                }
                x if x == WM_LBUTTONDOWN => {
                    if state.rbutton_down.load(Ordering::SeqCst) {
                        let now = Instant::now();
                        let fire = {
                            let Ok(mut c) = state.clicks.lock() else {
                                return CallNextHookEx(None, code, w, l);
                            };
                            c.retain(|t| now.duration_since(*t) <= CLICK_WINDOW);
                            c.push(now);
                            if c.len() >= 3 {
                                c.clear();
                                true
                            } else {
                                false
                            }
                        };
                        if fire {
                            let locked = state.toggle();
                            crate::log(&format!(
                                "触发：{}",
                                if locked { "锁定" } else { "解锁" }
                            ));
                            apply(state);
                            // 钩子回调里不能慢慢做网络，扔给线程
                            let st = state.clone();
                            std::thread::spawn(move || broadcast_lock(&st));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}

/// 释放所有修饰键。锁定期间修饰键的 keyup 可能被吞掉，系统会一直认为它按着，
/// 表现为 Alt 卡住（按一下 A 就变 Alt+A）、Ctrl 卡住等。解锁时主动补一次 keyup。
pub fn release_modifiers() {
    const MODS: [u8; 8] = [
        0xA0, // LShift
        0xA1, // RShift
        0xA2, // LCtrl
        0xA3, // RCtrl
        0xA4, // LAlt
        0xA5, // RAlt
        0x5B, // LWin
        0x5C, // RWin
    ];
    unsafe {
        for vk in MODS {
            keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
        }
    }
}

unsafe extern "system" fn keyboard_proc(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        if let Some(state) = SHARED.get() {
            if state.is_locked() {
                let kb = unsafe { &*((l.0) as *const KBDLLHOOKSTRUCT) };
                let vk = kb.vkCode as u8;
                let is_up = (kb.flags.0 & LLKHF_UP.0) != 0;

                // 1) 逃生口：锁定时放行 Ctrl+Alt+Shift+L，按下就强制本机解锁。
                //    键盘全吞的时候这是唯一的键盘自救方式。
                if vk == 0x4C && !is_up {
                    let ctrl = unsafe { GetAsyncKeyState(0x11) } as u16 & 0x8000 != 0;
                    let alt = unsafe { GetAsyncKeyState(0x12) } as u16 & 0x8000 != 0;
                    let shift = unsafe { GetAsyncKeyState(0x10) } as u16 & 0x8000 != 0;
                    if ctrl && alt && shift {
                        state.set_locked(false);
                        apply(state);
                        crate::log("逃生解锁：Ctrl+Alt+Shift+L");
                        let st = state.clone();
                        std::thread::spawn(move || broadcast_lock(&st));
                        return unsafe { CallNextHookEx(None, code, w, l) };
                    }
                }

                // 2) Shift/Ctrl/Alt 全部放行（keydown + keyup）：
                //    · 系统修饰键状态保持一致，不会卡住
                //    · 逃生组合里的 GetAsyncKeyState 才能读到
                //    · 单按修饰键不产生字符，放行无害
                let is_mod = matches!(vk, 0xA0..=0xA5);
                if is_mod {
                    return unsafe { CallNextHookEx(None, code, w, l) };
                }
                // Win 键：keydown 吞（不弹开始菜单），keyup 放行（防卡住）
                let is_win = matches!(vk, 0x5B | 0x5C);
                if is_win && is_up {
                    return unsafe { CallNextHookEx(None, code, w, l) };
                }

                // 3) 其余全吞。鼠标钩子仍在跑，所以右键+三击左键能解锁。
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}

/// 装钩子并进入消息循环（阻塞，永不返回）。
pub fn run(_state: std::sync::Arc<Shared>) -> ! {
    clear_residual_lock();
    crate::log("启动自愈：已清除可能残留的光标限制");
    unsafe {
        let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), HINSTANCE::default(), 0);
        let kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), HINSTANCE::default(), 0);
        match (&mouse, &kb) {
            (Ok(_), Ok(_)) => crate::log("钩子安装成功（鼠标 + 键盘）"),
            _ => {
                crate::log("钩子安装失败，退出");
                std::process::exit(1);
            }
        }

        let mut msg = MSG::default();
        // GetMessageW 对钩子线程必须有消息泵，否则回调收不到
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = windows::Win32::UI::WindowsAndMessaging::TranslateMessage(&msg);
            windows::Win32::UI::WindowsAndMessaging::DispatchMessageW(&msg);
        }
    }
    crate::log("消息循环结束，退出");
    std::process::exit(0);
}

/// 不用，但留着方便调试：查某个 VK 是否按下
#[allow(dead_code)]
pub fn key_down(vk: i32) -> bool {
    unsafe { GetAsyncKeyState(vk) as u16 & 0x8000 != 0 }
}
