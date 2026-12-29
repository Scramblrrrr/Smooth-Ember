//! Optional NVIDIA counters on Smooth's existing stats thread. No helper processes.
use std::ffi::c_void;
use windows::{
    core::*,
    Win32::{Foundation::*, System::LibraryLoader::*},
};
type Device = *mut c_void;
type Get = unsafe extern "C" fn(u32, *mut Device) -> i32;
type Sample = unsafe extern "C" fn(Device, *mut [u32; 2]) -> i32;
type Temp = unsafe extern "C" fn(Device, u32, *mut u32) -> i32;
type Op = unsafe extern "C" fn() -> i32;
pub struct Gpu {
    lib: HMODULE,
    dev: Device,
    query: Sample,
    heat: Temp,
    exit: Op,
}
impl Gpu {
    pub fn open() -> Option<Self> {
        unsafe {
            let lib = LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let result = (|| {
                macro_rules! get {
                    ($n:literal,$t:ty) => {
                        std::mem::transmute::<unsafe extern "system" fn() -> isize, $t>(GetProcAddress(lib, s!($n))?)
                    };
                }
                let init = get!("nvmlInit_v2", Op);
                let exit = get!("nvmlShutdown", Op);
                let device = get!("nvmlDeviceGetHandleByIndex_v2", Get);
                let query = get!("nvmlDeviceGetUtilizationRates", Sample);
                let heat = get!("nvmlDeviceGetTemperature", Temp);
                let mut dev = std::ptr::null_mut();
                if init() != 0 {
                    return None;
                }
                if device(0, &mut dev) != 0 {
                    exit();
                    return None;
                }
                Some(Self { lib, dev, query, heat, exit })
            })();
            if result.is_none() {
                let _ = FreeLibrary(lib);
            }
            result
        }
    }
    pub fn sample(&self) -> Option<(u32, u32)> {
        let mut loads = [0, 0];
        let mut temp = 0;
        unsafe { ((self.query)(self.dev, &mut loads) == 0 && (self.heat)(self.dev, 0, &mut temp) == 0).then_some((loads[0], temp)) }
    }
}
impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe {
            (self.exit)();
            let _ = FreeLibrary(self.lib);
        }
    }
}
