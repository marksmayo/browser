//! Loudspeakers and microphones of Linux, by way of ALSA, behind which PipeWire and PulseAudio
//! stand where there are those. Its library is looked for when a page first plays, so that the
//! browser starts, and builds, without it.

use super::{Device, Hub, Open, Ring};
use std::ffi::{CStr, CString, c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::ptr::null_mut;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};

#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(name: *const c_char, how: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}
#[link(name = "c")]
unsafe extern "C" {
    fn free(p: *mut c_void);
}

type Pcm = *mut c_void;

macro_rules! library {
    ($($field:ident = $name:literal: fn($($t:ty),*) $(-> $r:ty)?;)*) => {
        struct Alsa { $($field: unsafe extern "C" fn($($t),*) $(-> $r)?),* }
        fn load() -> Option<Alsa> {
            // SAFETY: the names end in nought, and the functions have the types asoundlib.h gives them.
            unsafe {
                let lib = dlopen(c"libasound.so.2".as_ptr(), 2);
                if lib.is_null() {
                    return None;
                }
                Some(Alsa { $($field: {
                    let f = dlsym(lib, $name.as_ptr());
                    if f.is_null() {
                        return None;
                    }
                    std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($t),*) $(-> $r)?>(f)
                }),* })
            }
        }
    };
}
library! {
    open = c"snd_pcm_open": fn(*mut Pcm, *const c_char, c_int, c_int) -> c_int;
    set = c"snd_pcm_set_params": fn(Pcm, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int;
    write = c"snd_pcm_writei": fn(Pcm, *const c_void, c_ulong) -> c_long;
    read = c"snd_pcm_readi": fn(Pcm, *mut c_void, c_ulong) -> c_long;
    recover = c"snd_pcm_recover": fn(Pcm, c_int, c_int) -> c_int;
    drop = c"snd_pcm_drop": fn(Pcm) -> c_int;
    close = c"snd_pcm_close": fn(Pcm) -> c_int;
    hints = c"snd_device_name_hint": fn(c_int, *const c_char, *mut *mut *mut c_void) -> c_int;
    hint = c"snd_device_name_get_hint": fn(*const c_void, *const c_char) -> *mut c_char;
    unhint = c"snd_device_name_free_hint": fn(*mut *mut c_void) -> c_int;
}

fn alsa() -> Result<&'static Alsa, String> {
    static LIB: OnceLock<Option<Alsa>> = OnceLock::new();
    LIB.get_or_init(load).as_ref().ok_or_else(|| "there is no ALSA library (libasound2) here".to_string())
}

struct Held(&'static Alsa, Pcm);
impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: the device is this one's alone.
        unsafe {
            (self.0.drop)(self.1);
            (self.0.close)(self.1);
        }
    }
}

fn begin(id: &str, input: bool, rate: f64, channels: usize, latency: f64) -> Result<Held, String> {
    let a = alsa()?;
    let name = CString::new(if id.is_empty() { "default" } else { id }).map_err(|_| "there is no such device")?;
    let mut pcm = null_mut();
    // SAFETY: the name ends in nought and the place for the answer is there. 14 is 32 bits with a
    // fraction, the lowest byte first; 3 is a frame after the other, by writing.
    unsafe {
        if (a.open)(&mut pcm, name.as_ptr(), input as c_int, 0) < 0 {
            return Err("the sound device does not open".into());
        }
        let held = Held(a, pcm);
        if (a.set)(pcm, 14, 3, channels as c_uint, rate as c_uint, 1, (latency * 1e6) as c_uint) < 0 {
            return Err("the sound device does not take this rate".into());
        }
        Ok(held)
    }
}

pub fn devices(inputs: bool) -> Vec<Device> {
    let Ok(a) = alsa() else { return Vec::new() };
    let mut out = Vec::new();
    // SAFETY: the list ends in nought and is given back; so is each text.
    unsafe {
        let mut list = null_mut();
        if (a.hints)(-1, c"pcm".as_ptr(), &mut list) < 0 {
            return out;
        }
        let get = |h: *mut c_void, what: &CStr| {
            let p = (a.hint)(h, what.as_ptr());
            if p.is_null() {
                return None;
            }
            let s = CStr::from_ptr(p).to_string_lossy().into_owned();
            free(p as *mut c_void);
            Some(s)
        };
        let mut at = list;
        while !(*at).is_null() {
            let other = if inputs { "Output" } else { "Input" };
            let way = get(*at, c"IOID");
            if let Some(id) = get(*at, c"NAME").filter(|n| n != "null" && way.as_deref() != Some(other)) {
                // The devices themselves, not each way of mixing for them.
                if ["sysdefault:", "hw:", "pulse", "pipewire"].iter().any(|p| id.starts_with(p)) {
                    out.push(Device { name: get(*at, c"DESC").map_or(id.clone(), |d| d.replace('\n', ", ")), id });
                }
            }
            at = at.add(1);
        }
        (a.unhint)(list);
    }
    out
}

pub fn rate() -> Option<f64> {
    // The usual device takes any, and most run at this.
    None
}

pub fn play(id: &str, ring: Arc<Ring>, wake: impl Fn() + Send + 'static) -> Result<Open, String> {
    let id = id.to_string();
    Open::start(move |stop, ready| {
        let held = match begin(&id, false, ring.rate, ring.channels, 0.03) {
            Ok(h) => h,
            Err(e) => return ready(Err(e)),
        };
        ready(Ok(()));
        let frames = (ring.rate * 0.005) as usize;
        let mut block = vec![0.0f32; frames * ring.channels];
        let mut lost = false;
        while !stop.load(Ordering::Relaxed) {
            ring.take(&mut block);
            wake();
            let mut at = 0;
            while at < frames && !lost {
                // SAFETY: as many frames are written as are left of the block.
                let n = unsafe { (held.0.write)(held.1, block[at * ring.channels..].as_ptr() as *const c_void, (frames - at) as c_ulong) };
                if n < 0 {
                    // SAFETY: a plain call on a device that is open. What cannot be mended is gone.
                    lost = unsafe { (held.0.recover)(held.1, n as c_int, 1) } < 0;
                } else {
                    at += n as usize;
                }
            }
            if lost {
                // Time goes by all the same.
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    })
}

pub fn listen(id: &str, feed: Arc<Hub>, lost: impl Fn(String) + Send + 'static) -> Result<Open, String> {
    let id = id.to_string();
    Open::start(move |stop, ready| {
        let held = match begin(&id, true, 48000.0, 1, 0.03) {
            Ok(h) => h,
            Err(e) => return ready(Err(e)),
        };
        ready(Ok(()));
        while !stop.load(Ordering::Relaxed) {
            let mut block = vec![0.0f32; 480];
            // SAFETY: there is room for as many frames as are asked for.
            let n = unsafe { (held.0.read)(held.1, block.as_mut_ptr() as *mut c_void, 480) };
            if n < 0 {
                // SAFETY: a plain call on a device that is open.
                if unsafe { (held.0.recover)(held.1, n as c_int, 1) } < 0 {
                    return lost("the microphone is gone".into());
                }
                continue;
            }
            block.truncate(n as usize);
            feed.push(&[block]);
        }
    })
}
