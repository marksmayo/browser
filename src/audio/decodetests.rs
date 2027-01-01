//! The tones in `testdata` were made with Chrome, but for two that are the first seconds of files
//! of web-platform-tests (tone.mp3 and sound.oga, 3-Clause BSD License).

use super::*;
use std::f64::consts::TAU;

const FILES: [(&str, &[u8]); 4] = [
    ("mp3", include_bytes!("testdata/tone.mp3")),
    ("opus", include_bytes!("testdata/tone.opus")),
    ("webm", include_bytes!("testdata/tone-opus.webm")),
    ("oga", include_bytes!("testdata/sound.oga")),
];

fn tone(n: usize, rate: f64) -> Vec<f32> {
    (0..n).map(|i| (0.5 * (TAU * 440.0 * i as f64 / rate).sin()) as f32).collect()
}

/// How much of `c` is a tone of this frequency.
fn level(c: &[f32], freq: f64, rate: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for (i, v) in c.iter().enumerate() {
        let a = TAU * freq * i as f64 / rate;
        re += *v as f64 * a.cos();
        im += *v as f64 * a.sin();
    }
    2.0 * re.hypot(im) / c.len() as f64
}

/// FLAC that leaves everything as it is: 16 bits, one channel.
fn flac(samples: &[i16]) -> Vec<u8> {
    let sum = |b: &[u8], poly: u32, bits: u32| b.iter().fold(0u32, |mut c, x| {
        c ^= (*x as u32) << (bits - 8);
        (0..8).for_each(|_| c = if c >> (bits - 1) & 1 == 1 { c << 1 ^ poly } else { c << 1 });
        c & ((1u64 << bits) - 1) as u32
    });
    let mut out = b"fLaC\x80\x00\x00\x22\x10\x00\x10\x00\0\0\0\0\0\0".to_vec();
    out.extend((48000u64 << 44 | 15 << 36 | samples.len() as u64).to_be_bytes());
    out.extend([0; 16]);
    for (i, block) in samples.chunks(4096).enumerate() {
        let mut f = vec![0xFF, 0xF8, 0x7A, 0x08, i as u8];
        f.extend((block.len() as u16 - 1).to_be_bytes());
        f.push(sum(&f, 0x07, 8) as u8);
        f.push(2);
        block.iter().for_each(|s| f.extend(s.to_be_bytes()));
        f.extend((sum(&f, 0x8005, 16) as u16).to_be_bytes());
        out.extend(f);
    }
    out
}

#[test]
fn files_of_each_kind_are_read() {
    for (name, file) in FILES {
        let s = whole(file.to_vec(), 48000.0).unwrap_or_else(|e| panic!("{name}: {e}"));
        let c = &s.ch[0];
        assert!(c.iter().all(|v| v.is_finite()), "{name}");
        if name != "oga" {
            let half = &c[c.len() / 4..c.len() / 4 * 3];
            let (on, off) = (level(half, 440.0, 48000.0), level(half, 1000.0, 48000.0));
            assert!(on > 0.05 && off < on / 20.0, "{name}: {} frames, {on} {off}", c.len());
        }
        eprintln!("{name}: {} channels of {}", s.ch.len(), c.len());
    }
    // What was put in front and behind by what made it is left out.
    let s = whole(FILES[1].1.to_vec(), 48000.0).unwrap();
    assert_eq!((s.ch.len(), s.len()), (2, 14400));
    assert!((level(&s.ch[1][4800..9600], 660.0, 48000.0) - 0.5).abs() < 0.05);
    let worst = s.ch[0][1000..13000].iter().zip(&tone(14400, 48000.0)[1000..]).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(worst < 0.05, "it is where it was: {worst}");
}

#[test]
fn aac_is_not_played() {
    // Frames of AAC as they come by themselves (ADTS: 44100 Hz, two channels, 64 bytes each).
    let frame = [&[0xFF, 0xF1, 0x50, 0x80, 0x08, 0x1F, 0xFC][..], &[0x21; 57]].concat();
    assert!(whole(frame.repeat(50), 48000.0).is_err());
}

#[test]
fn files_that_lose_nothing_come_back_as_they_were() {
    let t = tone(5000, 48000.0);
    let s = whole(wav(&t, 1, 48000), 48000.0).unwrap();
    assert_eq!((s.ch.len(), &s.ch[0]), (1, &t));
    let whole16: Vec<i16> = t.iter().map(|v| (v * 32768.0) as i16).collect();
    let s = whole(flac(&whole16), 48000.0).unwrap();
    assert_eq!(s.len(), 5000);
    assert!(s.ch[0].iter().zip(&whole16).all(|(a, b)| *a == *b as f32 / 32768.0));
    // At another rate it is as long in time.
    let s = whole(wav(&t, 2, 48000), 24000.0).unwrap();
    assert_eq!((s.ch.len(), s.len()), (2, 1250));
}

#[test]
fn a_file_is_read_from_anywhere() {
    for (name, file) in FILES.iter().chain(&[("wav", &*wav(&tone(48000, 48000.0), 1, 48000))]) {
        let mut r = Reader::new(file.to_vec()).unwrap();
        let all: usize = std::iter::from_fn(|| r.next()).map(|(_, c)| c[0].len()).sum();
        let mut r = Reader::new(file.to_vec()).unwrap();
        if !r.seek(0.1) {
            eprintln!("{name}: no seeking");
            continue;
        }
        let first = r.next().unwrap();
        let rest = first.1[0].len() + std::iter::from_fn(|| r.next()).map(|(_, c)| c[0].len()).sum::<usize>();
        let want = all as f64 - 0.1 * r.rate;
        eprintln!("{name}: {:?} {:?} {rest} of {all}", r.duration, first.0);
        assert!(first.0.is_none_or(|t| (t - 0.1).abs() < 0.03) && (rest as f64 - want).abs() < 0.03 * r.rate, "{name}: {rest} of {all}");
    }
}

#[test]
fn damaged_files_do_no_harm() {
    assert!(whole(Vec::new(), 48000.0).is_err());
    assert!(whole(b"<!doctype html><p>not found".to_vec(), 48000.0).is_err());
    assert!(whole(wav(&[0.5; 100], 1, 900_000_000), 48000.0).is_err() && whole(wav(&[0.5; 100], 1, 1), 48000.0).is_err(), "rates that would fill the memory");
    let mut dice = 88172645463325252u64;
    let mut roll = |n: usize| {
        dice ^= dice << 13;
        dice ^= dice >> 7;
        dice ^= dice << 17;
        (dice % n.max(1) as u64) as usize
    };
    let own = [("wav", wav(&tone(500, 48000.0), 1, 48000)), ("flac", flac(&[100; 5000]))];
    let times = std::env::var("SWISH_FUZZ").ok().and_then(|n| n.parse().ok()).unwrap_or(40);
    for (name, file) in FILES.iter().map(|(n, f)| (*n, f.to_vec())).chain(own) {
        for i in 0..times {
            let mut f = file.clone();
            for _ in 0..1 + roll(6) {
                // The head of a file matters more than the rest of it.
                let at = if roll(2) == 0 { roll(200.min(f.len())) } else { roll(f.len()) };
                f[at] = [roll(256) as u8, 0, 0xFF, f[at] ^ 1 << roll(8)][roll(4)];
            }
            if i % 4 == 0 {
                f.truncate(roll(f.len()));
            }
            if let Err(e) = std::panic::catch_unwind(|| drop(whole(f.clone(), 48000.0))) {
                let p = std::env::temp_dir().join(format!("swish-damaged.{name}"));
                std::fs::write(&p, &f).unwrap();
                panic!("{} breaks the reader: {:?}", p.display(), e.downcast_ref::<String>());
            }
        }
    }
}
