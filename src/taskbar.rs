//! Průběh na ikoně v hlavním panelu Windows (ITaskbarList3).

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::{
    ITaskbarList3, TaskbarList, TBPF_ERROR, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TaskbarState {
    None,
    Normal,
    Indeterminate,
    Error,
}

pub struct Taskbar {
    hwnd: HWND,
    list: Option<ITaskbarList3>,
    last: Option<(TaskbarState, u64)>,
}

impl Taskbar {
    pub fn new(hwnd: Option<isize>) -> Self {
        let hwnd = HWND(hwnd.unwrap_or(0) as *mut _);
        let list = if hwnd.0.is_null() {
            None
        } else {
            unsafe {
                // Hlavní vlákno už má COM inicializovaný (winit volá OleInitialize).
                let _ = windows::Win32::System::Com::CoInitializeEx(
                    None,
                    windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
                );
                CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER)
                    .ok()
                    .filter(|l| l.HrInit().is_ok())
            }
        };
        Taskbar { hwnd, list, last: None }
    }

    pub fn set(&mut self, state: TaskbarState, fraction: f32) {
        let Some(list) = &self.list else { return };
        let permille = (fraction.clamp(0.0, 1.0) * 1000.0) as u64;
        if self.last == Some((state, permille)) {
            return;
        }
        self.last = Some((state, permille));
        unsafe {
            let flag = match state {
                TaskbarState::None => TBPF_NOPROGRESS,
                TaskbarState::Normal => TBPF_NORMAL,
                TaskbarState::Indeterminate => TBPF_INDETERMINATE,
                TaskbarState::Error => TBPF_ERROR,
            };
            let _ = list.SetProgressState(self.hwnd, flag);
            if matches!(state, TaskbarState::Normal | TaskbarState::Error) {
                let _ = list.SetProgressValue(self.hwnd, permille, 1000);
            }
        }
    }
}
