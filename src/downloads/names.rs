//! What files are called. The name a server gives is not to be trusted: it may be a path, or be
//! made to look like the name of another kind of file.
use super::disposition;
use url::Url;

/// The bytes that `%41` and the like stand for.
pub(crate) fn unpercent(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |k: usize| b.get(k).and_then(|c| (*c as char).to_digit(16));
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(hi), Some(lo)) => {
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A parameter of a header value: `filename="a b.txt"` or `filename=a.txt`.
fn param(header: &str, name: &str) -> Option<String> {
    let lower = header.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find(name) {
        let (start, end) = (from + at, from + at + name.len());
        from = end;
        // The whole name, not the end of another, and an equals sign after it.
        if start > 0 && !matches!(lower.as_bytes()[start - 1], b';' | b' ' | b'\t') {
            continue;
        }
        let rest = header[end..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        return Some(match rest.strip_prefix('"') {
            Some(quoted) => {
                let mut out = String::new();
                let mut chars = quoted.chars();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => out.extend(chars.next()),
                        c => out.push(c),
                    }
                }
                out
            }
            None => rest.split(';').next().unwrap_or("").trim().to_string(),
        });
    }
    None
}

/// Letters that show nothing, or turn what follows them around: they make a name look like another.
fn misleads(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
}

/// Is this a name that Windows gives to a device, whatever ending it has?
fn device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim().to_uppercase();
    let numbered = ["COM", "LPT"].iter().find_map(|d| stem.strip_prefix(d)).is_some_and(|n| {
        let mut n = n.chars();
        matches!((n.next(), n.next()), (Some('0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}'), None))
    });
    numbered || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$")
}

/// A name that is safe to give a file in any folder: no path, nothing a system forbids, and
/// nothing that makes it look like another.
pub(super) fn safe(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let bad = |c: char| c.is_control() || misleads(c) || "<>:\"|?*".contains(c);
    let plain: String = last.chars().map(|c| if bad(c) { '_' } else { c }).collect();
    // A long gap would push the ending out of sight.
    let mut out = plain.split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches(['.', ' ']).trim_start_matches(['.', ' ']).to_string();
    // What is before such an ending is all that Windows shows, or it says itself what opens the file.
    let ext = out.rsplit_once('.').map(|n| n.1.to_ascii_lowercase()).unwrap_or_default();
    if matches!(ext.as_str(), "lnk" | "local" | "scf" | "url" | "pif") || (ext.starts_with('{') && ext.ends_with('}')) {
        out.push_str(".download");
    }
    // Systems count letters or bytes, and a number or a temporary ending may have to be added.
    if out.chars().count() > 150 || out.len() > 200 {
        // Keep the ending, which says what the file is.
        let ext: String = out.rsplit('.').next().filter(|e| e.len() < 12 && out.contains('.')).map(|e| format!(".{e}")).unwrap_or_default();
        let (mut stem, room) = (String::new(), 200 - ext.len());
        for c in out.chars().take(150 - ext.chars().count()) {
            if stem.len() + c.len_utf8() > room {
                break;
            }
            stem.push(c);
        }
        out = stem.trim_end().to_string() + &ext;
    }
    if device(&out) {
        out.insert(0, '_');
    }
    out
}

/// Is this a file that only shows something, and does nothing when it is opened? Of any other
/// the user is asked first.
pub(super) fn harmless(name: &str) -> bool {
    const SHOWN: &str = " txt md csv tsv log pdf epub png jpg jpeg jpe gif webp bmp ico tif tiff avif heic psd mp3 m4a aac ogg oga opus wav flac mid midi mp4 m4v mov webm mkv avi mpg mpeg ogv srt vtt ttf otf woff woff2 zip 7z rar gz tgz bz2 xz tar zst docx xlsx pptx odt ods odp rtf json ics vcf ";
    name.rsplit_once('.').is_some_and(|(_, e)| !e.is_empty() && !e.contains(' ') && SHOWN.contains(&format!(" {} ", e.to_ascii_lowercase())))
}

/// Does Swish show such a file itself? (Not pages: one from the disk may read what is there.)
pub(super) fn ours(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| matches!(e.to_ascii_lowercase().as_str(), "pdf" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "txt"))
}

/// The ending files of a type usually have.
pub(super) fn ending(content_type: &str) -> &'static str {
    match content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "application/pdf" => "pdf",
        "application/zip" => "zip",
        "application/gzip" | "application/x-gzip" => "gz",
        "application/json" => "json",
        "application/msword" => "doc",
        "application/x-msdownload" => "exe",
        "application/x-tar" => "tar",
        "application/x-7z-compressed" => "7z",
        "audio/mpeg" => "mp3",
        "audio/ogg" => "ogg",
        "audio/wav" | "audio/x-wav" => "wav",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "text/html" => "html",
        "text/plain" => "txt",
        "text/css" => "css",
        "text/csv" => "csv",
        _ => "",
    }
}

/// What to call the file: the name its server gives it, or the end of its address.
pub fn name_for(url: &Url, headers: &[(String, String)], content_type: &str) -> String {
    let given = disposition(headers).and_then(|d| {
        // The form that says its encoding wins: filename*=UTF-8''na%C3%AFve.txt
        let star = param(d, "filename*").and_then(|v| {
            let mut parts = v.splitn(3, '\'');
            let (charset, _, value) = (parts.next()?, parts.next()?, parts.next()?);
            charset.eq_ignore_ascii_case("utf-8").then(|| unpercent(value))
        });
        star.or_else(|| param(d, "filename"))
    });
    let mut name = given.map(|n| safe(&n)).filter(|n| !n.is_empty()).unwrap_or_else(|| {
        let last = url.path_segments().and_then(|s| s.filter(|p| !p.is_empty()).next_back()).map(unpercent).unwrap_or_default();
        let last = safe(&last);
        if last.is_empty() { safe(url.host_str().unwrap_or("download")) } else { last }
    });
    if name.is_empty() {
        name = "download".to_string();
    }
    let ext = ending(content_type);
    if !name.contains('.') && !ext.is_empty() {
        name = format!("{name}.{ext}");
    }
    name
}
