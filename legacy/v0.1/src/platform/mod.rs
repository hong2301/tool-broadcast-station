#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::{apply, clear_residual_lock, run};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{apply, run};
#[cfg(target_os = "macos")]
pub fn clear_residual_lock() {}   // macos run() 里已自愈

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
mod stub {
    use crate::state::Shared;
    pub fn apply(_s: &Shared) {}
    pub fn clear_residual_lock() {}
    pub fn run(_s: std::sync::Arc<Shared>) -> ! {
        crate::log("当前平台未实现（仅 Windows / macOS）");
        std::process::exit(1);
    }
}
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub use stub::*;
