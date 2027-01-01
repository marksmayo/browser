//! Loudspeakers and microphones of Windows, by way of WASAPI, which shares them between programs
//! and turns one rate or number of channels into another. Its interfaces are called through the
//! tables mmdeviceapi.h and audioclient.h describe.

use super::{Device, Hub, Open, Ring};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);
const ENUMERATOR: Guid = Guid(0xBCDE0395, 0xE52F, 0x467C, [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E]);
const I_ENUMERATOR: Guid = Guid(0xA95664D2, 0x9614, 0x4F35, [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6]);
const I_CLIENT: Guid = Guid(0x1CB9AD4C, 0xDBFA, 0x4C32, [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2]);
const I_RENDER: Guid = Guid(0xF294ACFC, 0x3146, 0x4483, [0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2]);
const I_CAPTURE: Guid = Guid(0xC8ADBD64, 0xE71E, 0x48A0, [0xA4, 0xDE, 0x18, 0x5C, 0x39, 0x5C, 0xD3, 0x17]);
const FLOATS: Guid = Guid(3, 0, 0x10, [0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
/// PKEY_Device_FriendlyName.
const NAME: (Guid, u32) = (Guid(0xA45C254E, 0xDF1C, 0x4EFD, [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0]), 14);

/// WAVEFORMATEXTENSIBLE, which is packed.
#[repr(C, packed)]
struct Format {
    tag: u16,
    channels: u16,
    rate: u32,
    bytes_a_second: u32,
    bytes_a_frame: u16,
    bits: u16,
    more: u16,
    valid: u16,
    places: u32,
    kind: Guid,
}

/// PROPVARIANT, as far as it holds a text.
#[repr(C)]
struct Prop {
    kind: u16,
    _no: [u16; 3],
    text: *mut u16,
    _more: usize,
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(no: *const c_void, how: u32) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(class: *const Guid, outer: *const c_void, context: u32, iid: *const Guid, out: *mut *mut c_void) -> i32;
    fn CoTaskMemFree(p: *const c_void);
    fn PropVariantClear(p: *mut Prop) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateEventW(security: *const c_void, manual: i32, set: i32, name: *const u16) -> isize;
    fn WaitForSingleObject(handle: isize, ms: u32) -> u32;
    fn CloseHandle(handle: isize) -> i32;
}

/// Call the nth entry of an object's table.
macro_rules! call {
    ($com:expr, $n:expr, fn($($t:ty),*) -> $r:ty $(, $arg:expr)*) => {{
        let this = $com.0;
        let table = *(this as *const *const *const c_void);
        let f: unsafe extern "system" fn(*mut c_void, $($t),*) -> $r = std::mem::transmute(*table.add($n));
        f(this, $($arg),*)
    }};
}
/// An object of the system's. It is let go of when this is dropped.
struct Com(*mut c_void);

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: the third entry of every table lets go, and this holds what was handed out once.
        unsafe { call!(self, 2, fn() -> u32) };
    }
}

fn checked(code: i32, what: &str) -> Result<(), String> {
    if code >= 0 { Ok(()) } else { Err(format!("{what} ({:#010x})", code as u32)) }
}

/// The system's objects can be used on this thread for as long as this is here.
struct Ready(bool);

impl Ready {
    fn new() -> Ready {
        // SAFETY: a plain call; it is undone when this is dropped if it did anything.
        Ready(unsafe { CoInitializeEx(null(), 0) } >= 0)
    }
}
impl Drop for Ready {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: goes with the call above, on the same thread.
            unsafe { CoUninitialize() };
        }
    }
}

fn object(f: impl FnOnce(*mut *mut c_void) -> i32, what: &str) -> Result<Com, String> {
    let mut p = null_mut();
    checked(f(&mut p), what)?;
    if p.is_null() { Err(what.to_string()) } else { Ok(Com(p)) }
}

fn enumerator() -> Result<Com, String> {
    // SAFETY: the constants name the class and the interface, and the place for the answer is there.
    object(|p| unsafe { CoCreateInstance(&ENUMERATOR, null(), 23, &I_ENUMERATOR, p) }, "no sound system")
}

/// The device of this name, or the one that is the usual one now.
fn device(id: &str, input: bool) -> Result<Com, String> {
    let all = enumerator()?;
    // SAFETY: entries 4 and 5 are GetDefaultAudioEndpoint and GetDevice; the text ends in nought.
    unsafe {
        if id.is_empty() {
            return object(|p| call!(all, 4, fn(u32, u32, *mut *mut c_void) -> i32, input as u32, 0, p), "there is no such device");
        }
        let wide: Vec<u16> = id.encode_utf16().chain([0]).collect();
        object(|p| call!(all, 5, fn(*const u16, *mut *mut c_void) -> i32, wide.as_ptr(), p), "there is no such device")
    }
}

fn client(id: &str, input: bool) -> Result<Com, String> {
    let d = device(id, input)?;
    // SAFETY: entry 3 is Activate.
    object(|p| unsafe { call!(d, 3, fn(*const Guid, u32, *const c_void, *mut *mut c_void) -> i32, &I_CLIENT, 23, null(), p) }, "the sound device does not open")
}

unsafe fn text(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: the caller has it from the system, which ends its texts with nought.
    unsafe { String::from_utf16_lossy(std::slice::from_raw_parts(p, (0..).take_while(|&i| *p.add(i) != 0).count())) }
}

pub fn devices(inputs: bool) -> Vec<Device> {
    let _ready = Ready::new();
    let list = || -> Result<Vec<Device>, String> {
        let all = enumerator()?;
        let mut out = Vec::new();
        // SAFETY: entry 3 is EnumAudioEndpoints; of a collection 3 and 4 are GetCount and Item; of a
        // device 4 and 5 are OpenPropertyStore and GetId; of a store 5 is GetValue. What the system
        // hands out is given back.
        unsafe {
            let found = object(|p| call!(all, 3, fn(u32, u32, *mut *mut c_void) -> i32, inputs as u32, 1, p), "no devices")?;
            let mut n = 0u32;
            checked(call!(found, 3, fn(*mut u32) -> i32, &mut n), "no devices")?;
            for i in 0..n {
                let Ok(d) = object(|p| call!(found, 4, fn(u32, *mut *mut c_void) -> i32, i, p), "gone") else { continue };
                let mut id = null_mut::<u16>();
                if call!(d, 5, fn(*mut *mut u16) -> i32, &mut id) < 0 {
                    continue;
                }
                let key = text(id);
                CoTaskMemFree(id as _);
                let mut name = Prop { kind: 0, _no: [0; 3], text: null_mut(), _more: 0 };
                if let Ok(store) = object(|p| call!(d, 4, fn(u32, *mut *mut c_void) -> i32, 0, p), "no name") {
                    call!(store, 5, fn(*const (Guid, u32), *mut Prop) -> i32, &NAME, &mut name);
                }
                out.push(Device { id: key, name: if name.kind == 31 { text(name.text) } else { String::new() } });
                PropVariantClear(&mut name);
            }
        }
        Ok(out)
    };
    list().unwrap_or_default()
}

pub fn rate() -> Option<f64> {
    let _ready = Ready::new();
    let c = client("", false).ok()?;
    let mut f = null_mut::<Format>();
    // SAFETY: entry 8 is GetMixFormat; what it hands out is read where it is and given back.
    unsafe {
        if call!(c, 8, fn(*mut *mut Format) -> i32, &mut f) < 0 || f.is_null() {
            return None;
        }
        let rate = (*f).rate;
        CoTaskMemFree(f as _);
        Some(rate as f64)
    }
}

struct Event(isize);
impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the handle is this one's alone.
        unsafe { CloseHandle(self.0) };
    }
}

/// An open device, its event, the number of frames it holds, and what data goes through.
fn begin(id: &str, input: bool, rate: f64, channels: usize) -> Result<(Com, Event, u32, Com), String> {
    let c = client(id, input)?;
    let n = channels as u16;
    let places = match channels { 1 => 4, 2 => 3, 4 => 0x33, 6 => 0x3F, 8 => 0x63F, _ => 0 };
    let f = Format { tag: 0xFFFE, channels: n, rate: rate as u32, bytes_a_second: rate as u32 * n as u32 * 4, bytes_a_frame: n * 4, bits: 32, more: 22, valid: 32, places, kind: FLOATS };
    // Told by an event when there is room; any rate and number of channels are made into the device's.
    const HOW: u32 = 0x0004_0000 | 0x8000_0000 | 0x0800_0000;
    // SAFETY: of a client 3, 4, 10, 13 and 14 are Initialize, GetBufferSize, Start, SetEventHandle and
    // GetService. The format and the event outlive the calls, and the event the client.
    unsafe {
        checked(call!(c, 3, fn(u32, u32, i64, i64, *const Format, *const c_void) -> i32, 0, HOW, 0, 0, &f, null()), "the sound device does not open")?;
        let event = Event(CreateEventW(null(), 0, 0, null()));
        if event.0 == 0 {
            return Err("the sound device does not open".into());
        }
        checked(call!(c, 13, fn(isize) -> i32, event.0), "the sound device does not open")?;
        let mut size = 0u32;
        checked(call!(c, 4, fn(*mut u32) -> i32, &mut size), "the sound device does not open")?;
        let data = object(|p| call!(c, 14, fn(*const Guid, *mut *mut c_void) -> i32, if input { &I_CAPTURE } else { &I_RENDER }, p), "the sound device does not open")?;
        checked(call!(c, 10, fn() -> i32), "the sound device does not start")?;
        Ok((c, event, size, data))
    }
}

/// Play until told to stop, or until the device is gone.
fn playing(id: &str, ring: &Ring, wake: &dyn Fn(), stop: &AtomicBool, ready: &dyn Fn()) -> Result<(), String> {
    let (c, event, size, data) = begin(id, false, ring.rate, ring.channels)?;
    ready();
    while !stop.load(Ordering::Relaxed) {
        // SAFETY: of a client 6 is GetCurrentPadding; of what renders 3 and 4 are GetBuffer and
        // ReleaseBuffer, and as many frames are written as were asked for.
        unsafe {
            WaitForSingleObject(event.0, 200);
            let mut full = 0u32;
            checked(call!(c, 6, fn(*mut u32) -> i32, &mut full), "the sound device is gone")?;
            let n = size.saturating_sub(full);
            if n == 0 {
                continue;
            }
            let mut to = null_mut::<f32>();
            checked(call!(data, 3, fn(u32, *mut *mut f32) -> i32, n, &mut to), "the sound device is gone")?;
            if !to.is_null() {
                ring.take(std::slice::from_raw_parts_mut(to, n as usize * ring.channels));
            }
            checked(call!(data, 4, fn(u32, u32) -> i32, n, 0), "the sound device is gone")?;
        }
        wake();
    }
    // SAFETY: entry 11 is Stop.
    unsafe { call!(c, 11, fn() -> i32) };
    Ok(())
}

pub fn play(id: &str, ring: Arc<Ring>, wake: impl Fn() + Send + 'static) -> Result<Open, String> {
    let id = id.to_string();
    Open::start(move |stop, ready| {
        let _ready = Ready::new();
        let first = std::cell::Cell::new(true);
        let began = || if first.replace(false) { ready(Ok(())) };
        loop {
            let Err(e) = playing(&id, &ring, &wake, stop, &began) else { return };
            if first.replace(false) {
                return ready(Err(e));
            }
            // It was unplugged, or another became the usual one. Time goes by until there is one again.
            let mut lost = vec![0.0; (ring.rate * 0.1) as usize * ring.channels];
            for _ in 0..5 {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
                ring.take(&mut lost);
                wake();
            }
        }
    })
}

pub fn listen(id: &str, feed: Arc<Hub>, lost: impl Fn(String) + Send + 'static) -> Result<Open, String> {
    let id = id.to_string();
    Open::start(move |stop, ready| {
        let _ready = Ready::new();
        let hearing = || -> Result<(), String> {
            let (c, event, _, data) = begin(&id, true, 48000.0, 1)?;
            ready(Ok(()));
            while !stop.load(Ordering::Relaxed) {
                // SAFETY: of what captures 3 and 4 are GetBuffer and ReleaseBuffer; as many frames are
                // read as it says there are, before they are given back.
                unsafe {
                    WaitForSingleObject(event.0, 200);
                    loop {
                        let (mut from, mut n, mut flags) = (null_mut::<f32>(), 0u32, 0u32);
                        checked(call!(data, 3, fn(*mut *mut f32, *mut u32, *mut u32, *mut u64, *mut u64) -> i32, &mut from, &mut n, &mut flags, null_mut(), null_mut()), "the microphone is gone")?;
                        if n == 0 {
                            break;
                        }
                        let silent = flags & 2 != 0 || from.is_null();
                        let heard = if silent { vec![0.0; n as usize] } else { std::slice::from_raw_parts(from, n as usize).to_vec() };
                        checked(call!(data, 4, fn(u32) -> i32, n), "the microphone is gone")?;
                        feed.push(&[heard]);
                    }
                }
            }
            // SAFETY: entry 11 is Stop.
            unsafe { call!(c, 11, fn() -> i32) };
            Ok(())
        };
        if let Err(e) = hearing() {
            ready(Err(e.clone()));
            lost(e);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_system_is_handed_has_the_shape_it_expects() {
        assert_eq!((size_of::<Format>(), size_of::<Guid>(), size_of::<(Guid, u32)>()), (40, 16, 20));
        assert_eq!(size_of::<Prop>(), if cfg!(target_pointer_width = "64") { 24 } else { 16 });
    }
}
