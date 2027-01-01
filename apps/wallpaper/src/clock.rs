use crosswave_core::clock::LocalTime;
use windows::Win32::System::SystemInformation::GetLocalTime;

pub fn now() -> LocalTime {
    // SAFETY: No preconditions.
    let t = unsafe { GetLocalTime() };
    let seconds = f32::from(t.wHour) * 3600.0 + f32::from(t.wMinute) * 60.0 + f32::from(t.wSecond);
    LocalTime::new(t.wYear.into(), t.wMonth.into(), t.wDay.into(), seconds / 3600.0)
}
