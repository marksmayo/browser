//! Files of sound, made into sound: WAV, MP3, AAC (in MP4 or by itself), FLAC, and Vorbis and Opus
//! in Ogg or WebM. Symphonia reads the files and most of what is in them, opus-decoder the Opus.
//! Files are from anybody: what they say of themselves is checked before room is made for it.

use super::graph::{MOST_CHANNELS, Sound};
use opus_decoder::OpusMultistreamDecoder;
use std::io::Cursor;
use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatReader, SeekMode, SeekTo, Track, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::packet::Packet;
use symphonia::core::units::{Time, TimeBase, Timestamp};

/// The most numbers a file may come to when all of it is wanted: about three quarters
/// of an hour in two channels.
const MOST: usize = 1 << 28;
/// Rates a file may have. A damaged one may say anything.
const RATES: std::ops::RangeInclusive<f64> = 1000.0..=768000.0;
/// Packets that cannot be read, one after the other, before the rest is given up.
const PATIENCE: usize = 64;

enum Voice {
    Usual(Box<dyn AudioDecoder>),
    Opus { dec: OpusMultistreamDecoder, buf: Vec<f32>, order: &'static [usize], skip: usize },
}

pub struct Reader {
    format: Box<dyn FormatReader>,
    track: u32,
    base: Option<TimeBase>,
    voice: Voice,
    pub rate: f64,
    pub channels: usize,
    /// In seconds, if the file says.
    pub duration: Option<f64>,
    bad: usize,
    /// What a seek still has to leave out, in seconds from the start.
    from: Option<f64>,
}

/// The order of channels that the web has, in that of Vorbis and Opus.
fn order(channels: usize) -> &'static [usize] {
    match channels {
        3 => &[0, 2, 1],
        5 => &[0, 2, 1, 3, 4],
        6 => &[0, 2, 1, 5, 3, 4],
        7 => &[0, 2, 1, 6, 5, 3, 4],
        8 => &[0, 2, 1, 7, 5, 6, 3, 4],
        _ => &[],
    }
}

/// What the head of an Opus stream says: channels, frames to leave out, streams, how many of those
/// are pairs, which goes where.
fn opus_head(p: &AudioCodecParameters) -> Option<(usize, usize, usize, usize, Vec<u8>)> {
    let d = p.extra_data.as_deref()?.strip_prefix(b"OpusHead")?;
    let (&channels, skip, &family) = (d.get(1)?, u16::from_le_bytes([*d.get(2)?, *d.get(3)?]), d.get(10)?);
    let n = channels as usize;
    Some(match family {
        0 if (1..=2).contains(&n) => (n, skip as usize, 1, n - 1, vec![0, 1][..n].to_vec()),
        0 => return None,
        _ => (n, skip as usize, *d.get(11)? as usize, *d.get(12)? as usize, d.get(13..13 + n)?.to_vec()),
    })
}

fn voice(t: &Track) -> Result<(Voice, f64, usize), String> {
    let p = t.codec_params.as_ref().and_then(|p| p.audio()).ok_or("there is no sound in this file")?;
    if p.codec == CODEC_ID_OPUS {
        let (n, skip, streams, pairs, map) = opus_head(p).ok_or("the Opus in this file is damaged")?;
        if n == 0 || n > 8 {
            return Err("this many channels of Opus are not known here".into());
        }
        let dec = OpusMultistreamDecoder::new(48000, n, streams, pairs, &map).map_err(|e| e.to_string())?;
        return Ok((Voice::Opus { dec, buf: vec![0.0; 5760 * n], order: order(n), skip }, 48000.0, n));
    }
    let dec = symphonia::default::get_codecs().make_audio_decoder(p, &AudioDecoderOptions::default()).map_err(|e| e.to_string())?;
    let now = dec.codec_params();
    let rate = now.sample_rate.or(p.sample_rate).unwrap_or(0);
    let channels = now.channels.as_ref().or(p.channels.as_ref()).map_or(0, |c| c.count());
    if rate != 0 && !RATES.contains(&(rate as f64)) {
        return Err("no sound has this rate".into());
    }
    Ok((Voice::Usual(dec), rate as f64, channels))
}

/// MP4 as Chrome records it leaves out a part (the SLConfigDescriptor) that Symphonia insists on.
/// There is room for it if the length of the part before is written the short way.
fn mend(b: &mut [u8]) {
    if b.get(4..8) != Some(b"ftyp") {
        return;
    }
    let Some(at) = b.windows(4).take(1 << 20).position(|w| w == b"esds") else { return };
    // After the version: 3, a length, a number and flags; 4, a length, and what it is the length of.
    let Some(e) = b.get_mut(at + 8..).filter(|e| e.len() > 64) else { return };
    let long = |l: &[u8]| l.starts_with(&[0x80; 3]);
    if e[0] != 3 || !long(&e[1..]) || e[7] != 0 || e[8] != 4 || !long(&e[9..]) {
        return;
    }
    let (all, inner) = (e[4] as usize, e[12] as usize);
    if all == inner + 8 && 5 + all <= e.len() {
        e[9] = inner as u8;
        e.copy_within(13..13 + inner, 10);
        e[10 + inner..13 + inner].copy_from_slice(&[6, 1, 2]);
    }
}

impl Reader {
    pub fn new(mut bytes: Vec<u8>) -> Result<Reader, String> {
        mend(&mut bytes);
        let stream = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
        let format = symphonia::default::get_probe().probe(&Hint::new(), stream, Default::default(), Default::default()).map_err(|e| e.to_string())?;
        let t = format.default_track(TrackType::Audio).or_else(|| format.first_track_known_codec(TrackType::Audio)).ok_or("there is no sound in this file")?;
        let (voice, rate, channels) = voice(t)?;
        let seconds = |b: TimeBase, n: u64| n as f64 * b.numer.get() as f64 / b.denom.get() as f64;
        let duration = match (t.num_frames, t.time_base, t.duration) {
            (Some(n), ..) if rate > 0.0 => Some(n as f64 / rate),
            (_, Some(b), Some(d)) => Some(seconds(b, d.get())),
            _ => format.media_info().time_base.zip(format.media_info().duration).map(|(b, d)| seconds(b, d.get())),
        };
        let (track, base) = (t.id, t.time_base);
        Ok(Reader { format, track, base, voice, rate, channels, duration: duration.filter(|d| d.is_finite() && *d > 0.0), bad: 0, from: None })
    }

    fn time(&self, t: Timestamp) -> Option<f64> {
        self.base.map(|b| t.get() as f64 * b.numer.get() as f64 / b.denom.get() as f64)
    }

    /// The next piece of sound, one list for each channel, and when it is, if that is known.
    /// `None` at the end, or where nothing more can be read.
    pub fn next(&mut self) -> Option<(Option<f64>, Vec<Vec<f32>>)> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return None,
                // Another stream follows in the same file: it is to go on as the one before did.
                Err(Error::ResetRequired) => {
                    let t = self.format.default_track(TrackType::Audio)?;
                    let (v, rate, channels) = voice(t).ok()?;
                    if (rate, channels) != (self.rate, self.channels) {
                        return None;
                    }
                    (self.track, self.base, self.voice) = (t.id, t.time_base, v);
                    continue;
                }
                Err(_) => return None,
            };
            if packet.track_id != self.track {
                continue;
            }
            let Some(mut ch) = self.packet(&packet) else {
                self.bad += 1;
                if self.bad > PATIENCE {
                    return None;
                }
                continue;
            };
            self.bad = 0;
            let mut at = self.time(packet.pts);
            if let (Some(from), Some(t)) = (self.from, at) {
                let early = ((from - t) * self.rate).round().max(0.0) as usize;
                let n = ch.first().map_or(0, Vec::len);
                if early >= n {
                    continue;
                }
                ch.iter_mut().for_each(|c| drop(c.drain(..early)));
                (at, self.from) = (Some(t + early as f64 / self.rate), None);
            }
            if ch.first().is_some_and(|c| !c.is_empty()) {
                return Some((at, ch));
            }
        }
    }

    fn packet(&mut self, p: &Packet) -> Option<Vec<Vec<f32>>> {
        match &mut self.voice {
            Voice::Usual(dec) => {
                let got = dec.decode(p).ok()?;
                let (rate, n) = (got.spec().rate() as f64, got.spec().channels().count());
                if n == 0 || n > MOST_CHANNELS || !RATES.contains(&rate) {
                    return None;
                }
                // Some files only say here what they are, or said something else before.
                if self.channels == 0 || self.rate == 0.0 {
                    (self.rate, self.channels) = (rate, n);
                }
                let mut ch: Vec<Vec<f32>> = Vec::new();
                got.copy_to_vecs_planar(&mut ch);
                ch.resize_with(self.channels.min(MOST_CHANNELS), Vec::new);
                let len = ch[0].len();
                ch.iter_mut().for_each(|c| c.resize(len, 0.0));
                Some(ch)
            }
            Voice::Opus { dec, buf, order, skip } => {
                let (n, channels) = (dec.decode_float(&p.data, buf, false).ok()?, self.channels);
                let (trim, end) = (p.trim_start.get() as usize, p.trim_end.get() as usize);
                // What the container leaves out itself is not left out again.
                let from = (if trim > 0 { *skip = skip.saturating_sub(trim); trim } else { let s = (*skip).min(n); *skip -= s; s }).min(n);
                let to = n.saturating_sub(end).max(from);
                Some((0..channels).map(|c| {
                    let c = order.get(c).copied().unwrap_or(c);
                    (from..to).map(|i| buf.get(i * channels + c).copied().unwrap_or(0.0)).collect()
                }).collect())
            }
        }
    }

    /// Go to a time, in seconds.
    pub fn seek(&mut self, to: f64) -> bool {
        let Some(time) = Time::try_from_secs_f64(to.max(0.0)) else { return false };
        let went = self.format.seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(self.track) }).is_ok();
        if went {
            match &mut self.voice {
                Voice::Usual(d) => d.reset(),
                Voice::Opus { dec, .. } => dec.reset(),
            }
            self.from = Some(to);
            self.bad = 0;
        }
        went
    }
}

/// All of a file, at the rate it is wanted at.
pub fn whole(bytes: Vec<u8>, rate: f64) -> Result<Sound, String> {
    let mut r = Reader::new(bytes)?;
    let mut all: Vec<Vec<f32>> = Vec::new();
    let mut numbers = 0;
    while let Some((_, ch)) = r.next() {
        if all.is_empty() {
            all = vec![Vec::new(); ch.len()];
        }
        numbers += ch.iter().map(Vec::len).sum::<usize>();
        if numbers as f64 * (rate / r.rate).max(1.0) > MOST as f64 {
            return Err("this file is too long to be held in memory".into());
        }
        all.iter_mut().zip(ch).for_each(|(a, c)| a.extend(c));
    }
    if all.first().is_none_or(Vec::is_empty) {
        return Err("no sound could be read from this file".into());
    }
    let ch = all.into_iter().map(|c| super::resample::resample(&c, r.rate, rate)).collect();
    Ok(Sound { rate, ch })
}

/// A WAV file of numbers with a fraction.
pub fn wav(frames: &[f32], channels: usize, rate: u32) -> Vec<u8> {
    let (n, c) = (frames.len() as u32 * 4, channels as u16);
    let mut out = Vec::with_capacity(44 + n as usize);
    out.extend(b"RIFF");
    out.extend((36 + n).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    for v in [3u16, c] {
        out.extend(v.to_le_bytes());
    }
    for v in [rate, rate * c as u32 * 4] {
        out.extend(v.to_le_bytes());
    }
    for v in [c * 4, 32] {
        out.extend(v.to_le_bytes());
    }
    out.extend(b"data");
    out.extend(n.to_le_bytes());
    frames.iter().for_each(|f| out.extend(f.to_le_bytes()));
    out
}

#[cfg(test)]
#[path = "decodetests.rs"]
mod tests;
