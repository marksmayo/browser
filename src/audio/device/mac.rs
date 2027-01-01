//! Loudspeakers and microphones of a Mac, by way of the audio queues of AudioToolbox, which turn
//! one rate or number of channels into another, and CoreAudio for what devices there are.

use super::{Device, Hub, Open, Ring};
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// AudioStreamBasicDescription.
#[repr(C)]
struct Format {
    rate: f64,
    id: u32,
    flags: u32,
    bytes_a_packet: u32,
    frames_a_packet: u32,
    bytes_a_frame: u32,
    channels: u32,
    bits: u32,
    none: u32,
}

/// AudioQueueBuffer.
#[repr(C)]
struct Buffer {
    capacity: u32,
    data: *mut c_void,
    size: u32,
    user: *mut c_void,
    packets_capacity: u32,
    packets: *const c_void,
    packets_count: u32,
}

/// AudioObjectPropertyAddress.
#[repr(C)]
struct Address {
    what: u32,
    scope: u32,
    element: u32,
}

type Queue = *mut c_void;
type Output = extern "C" fn(*mut c_void, Queue, *mut Buffer);
type Input = extern "C" fn(*mut c_void, Queue, *mut Buffer, *const c_void, u32, *const c_void);

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioQueueNewOutput(format: *const Format, f: Output, user: *mut c_void, run_loop: *const c_void, mode: *const c_void, flags: u32, out: *mut Queue) -> i32;
    fn AudioQueueNewInput(format: *const Format, f: Input, user: *mut c_void, run_loop: *const c_void, mode: *const c_void, flags: u32, out: *mut Queue) -> i32;
    fn AudioQueueAllocateBuffer(q: Queue, size: u32, out: *mut *mut Buffer) -> i32;
    fn AudioQueueEnqueueBuffer(q: Queue, b: *mut Buffer, count: u32, packets: *const c_void) -> i32;
    fn AudioQueueSetProperty(q: Queue, what: u32, data: *const c_void, size: u32) -> i32;
    fn AudioQueueStart(q: Queue, when: *const c_void) -> i32;
    fn AudioQueueDispose(q: Queue, now: u8) -> i32;
}
#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(object: u32, at: *const Address, qualifier_size: u32, qualifier: *const c_void, size: *mut u32, data: *mut c_void) -> i32;
    fn AudioObjectGetPropertyDataSize(object: u32, at: *const Address, qualifier_size: u32, qualifier: *const c_void, size: *mut u32) -> i32;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(allocator: *const c_void, text: *const c_char, encoding: u32) -> *const c_void;
    fn CFStringGetCString(text: *const c_void, to: *mut c_char, size: isize, encoding: u32) -> u8;
    fn CFRelease(p: *const c_void);
}
const UTF8: u32 = 0x0800_0100;
const SYSTEM: u32 = 1;

const fn code(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

fn format(rate: f64, channels: usize) -> Format {
    let n = channels as u32;
    // Numbers with a fraction, packed.
    Format { rate, id: code(b"lpcm"), flags: 9, bytes_a_packet: 4 * n, frames_a_packet: 1, bytes_a_frame: 4 * n, channels: n, bits: 32, none: 0 }
}

/// A property that is a plain value.
fn get<T: Copy>(object: u32, what: &[u8; 4], start: T) -> Option<T> {
    let at = Address { what: code(what), scope: code(b"glob"), element: 0 };
    let (mut v, mut size) = (start, size_of::<T>() as u32);
    // SAFETY: the value has room for as many bytes as `size` says.
    let ok = unsafe { AudioObjectGetPropertyData(object, &at, 0, null(), &mut size, &mut v as *mut T as *mut c_void) } == 0;
    (ok && size as usize == size_of::<T>()).then_some(v)
}

fn text(object: u32, what: &[u8; 4]) -> Option<String> {
    let s: *const c_void = get(object, what, null())?;
    if s.is_null() {
        return None;
    }
    let mut buf = [0 as c_char; 512];
    // SAFETY: the text was handed out to be let go of, and is written, ended, into the room there is.
    unsafe {
        let ok = CFStringGetCString(s, buf.as_mut_ptr(), buf.len() as isize, UTF8) != 0;
        CFRelease(s);
        ok.then(|| CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned())
    }
}

pub fn devices(inputs: bool) -> Vec<Device> {
    let at = Address { what: code(b"dev#"), scope: code(b"glob"), element: 0 };
    let streams = Address { what: code(b"stm#"), scope: code(if inputs { b"inpt" } else { b"outp" }), element: 0 };
    let mut size = 0u32;
    // SAFETY: as much room is made as the system says it takes, and only what it filled is read.
    let ids = unsafe {
        if AudioObjectGetPropertyDataSize(SYSTEM, &at, 0, null(), &mut size) != 0 {
            return Vec::new();
        }
        let mut ids = vec![0u32; size as usize / 4];
        if AudioObjectGetPropertyData(SYSTEM, &at, 0, null(), &mut size, ids.as_mut_ptr() as *mut c_void) != 0 {
            return Vec::new();
        }
        ids.truncate(size as usize / 4);
        ids
    };
    let has = |id: u32| {
        let mut size = 0u32;
        // SAFETY: only a size is asked for.
        unsafe { AudioObjectGetPropertyDataSize(id, &streams, 0, null(), &mut size) == 0 && size > 0 }
    };
    ids.into_iter().filter(|&id| has(id)).filter_map(|id| Some(Device { id: text(id, b"uid ")?, name: text(id, b"lnam").unwrap_or_default() })).collect()
}

pub fn rate() -> Option<f64> {
    get(get(SYSTEM, b"dOut", 0u32).filter(|d| *d != 0)?, b"nsrt", 0f64)
}

/// A queue, which is let go of with everything in it.
struct Held(Queue);
impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: the queue is this one's alone. Once this returns nothing of it is called any more.
        unsafe { AudioQueueDispose(self.0, 1) };
    }
}

fn checked(code: i32, what: &str) -> Result<(), String> {
    if code == 0 { Ok(()) } else { Err(format!("{what} ({code})")) }
}

fn choose(q: &Held, id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Ok(());
    }
    let id = CString::new(id).map_err(|_| "there is no such device")?;
    // SAFETY: the text is made for this call and let go of after it; the property is a pointer to it.
    unsafe {
        let s = CFStringCreateWithCString(null(), id.as_ptr(), UTF8);
        if s.is_null() {
            return Err("there is no such device".into());
        }
        let done = AudioQueueSetProperty(q.0, code(b"aqcd"), &s as *const _ as *const c_void, size_of::<*const c_void>() as u32);
        CFRelease(s);
        checked(done, "there is no such device")
    }
}

struct Player {
    ring: Arc<Ring>,
    wake: Box<dyn Fn() + Send>,
}

extern "C" fn fill(user: *mut c_void, q: Queue, b: *mut Buffer) {
    // SAFETY: `user` is the player, which outlives the queue; the buffer is one of the queue's, and
    // is written within its capacity.
    unsafe {
        let p = &*(user as *const Player);
        let b = &mut *b;
        p.ring.take(std::slice::from_raw_parts_mut(b.data as *mut f32, b.capacity as usize / 4));
        b.size = b.capacity;
        AudioQueueEnqueueBuffer(q, b, 0, null());
        (p.wake)();
    }
}

pub fn play(id: &str, ring: Arc<Ring>, wake: impl Fn() + Send + 'static) -> Result<Open, String> {
    let id = id.to_string();
    Open::start(move |stop, ready| {
        // Before the queue, so that it is let go of after it.
        let p = Box::new(Player { ring, wake: Box::new(wake) });
        let start = || -> Result<Held, String> {
            let (rate, channels) = (p.ring.rate, p.ring.channels);
            let (f, mut q) = (format(rate, channels), null_mut());
            let user = &*p as *const Player as *mut c_void;
            // SAFETY: the format is read at once; three buffers are filled before the queue starts.
            unsafe {
                checked(AudioQueueNewOutput(&f, fill, user, null(), null(), 0, &mut q), "the sound device does not open")?;
                let held = Held(q);
                choose(&held, &id)?;
                let frames = ((rate * 0.006) as u32).max(128);
                for _ in 0..3 {
                    let mut b = null_mut();
                    checked(AudioQueueAllocateBuffer(q, frames * channels as u32 * 4, &mut b), "the sound device does not open")?;
                    fill(user, q, b);
                }
                checked(AudioQueueStart(q, null()), "the sound device does not start")?;
                Ok(held)
            }
        };
        match start() {
            Ok(_held) => {
                ready(Ok(()));
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            Err(e) => ready(Err(e)),
        }
    })
}

extern "C" fn heard(user: *mut c_void, q: Queue, b: *mut Buffer, _: *const c_void, _: u32, _: *const c_void) {
    // SAFETY: as in `fill`; as many bytes are read as the buffer says it holds.
    unsafe {
        let feed = &*(user as *const Arc<Hub>);
        let n = (*b).size as usize / 4;
        let v = std::slice::from_raw_parts((*b).data as *const f32, n).to_vec();
        feed.push(&[v]);
        AudioQueueEnqueueBuffer(q, b, 0, null());
    }
}

pub fn listen(id: &str, feed: Arc<Hub>, _lost: impl Fn(String) + Send + 'static) -> Result<Open, String> {
    let id = id.to_string();
    Open::start(move |stop, ready| {
        let feed = Box::new(feed);
        let start = || -> Result<Held, String> {
            let (f, mut q) = (format(48000.0, 1), null_mut());
            // SAFETY: as in `play`.
            unsafe {
                checked(AudioQueueNewInput(&f, heard, &*feed as *const Arc<Hub> as *mut c_void, null(), null(), 0, &mut q), "the microphone does not open")?;
                let held = Held(q);
                choose(&held, &id)?;
                for _ in 0..4 {
                    let mut b = null_mut();
                    checked(AudioQueueAllocateBuffer(q, 480 * 4, &mut b), "the microphone does not open")?;
                    checked(AudioQueueEnqueueBuffer(q, b, 0, null()), "the microphone does not open")?;
                }
                checked(AudioQueueStart(q, null()), "the microphone does not start")?;
                Ok(held)
            }
        };
        match start() {
            Ok(_held) => {
                ready(Ok(()));
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            Err(e) => ready(Err(e)),
        }
    })
}
