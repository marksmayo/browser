//! Property lists, which is how Safari keeps its bookmarks: the binary kind and the XML kind,
//! read into the same values as JSON. A date becomes the seconds since 1970, and bytes nothing.

use super::port::unescape;
use serde_json::{Map, Value};

/// No list of bookmarks is as deep as this, nor as large as that: a file that is was made to do harm.
const DEEPEST: usize = 200;
const MOST: usize = 2_000_000;
/// The times of Apple begin with 2001.
const EPOCH: f64 = 978_307_200.0;

/// Read a property list of either kind. `None` if it is not one, or makes no sense.
pub fn read(bytes: &[u8]) -> Option<Value> {
    if bytes.starts_with(b"bplist00") {
        return Binary::open(bytes)?.top();
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let mut rest = &text[text.find("<plist")?..];
    tag(&mut rest)?;
    xml(&mut rest, 0)
}

/// A binary list: values one after another, and a table at the end that says where each begins.
struct Binary<'a> {
    bytes: &'a [u8],
    /// How many bytes the number of a value takes.
    wide: usize,
    /// The table: where it is, how many entries it has, and how wide each is.
    table: (usize, usize, usize),
    top: usize,
    left: usize,
}

/// A number written with its largest byte first.
fn number(b: &[u8]) -> u64 {
    b.iter().fold(0, |n, &b| n << 8 | b as u64)
}

impl<'a> Binary<'a> {
    fn open(bytes: &'a [u8]) -> Option<Binary<'a>> {
        let end = bytes.get(bytes.len().checked_sub(32)?..)?;
        let at = |i: usize| usize::try_from(number(&end[i..i + 8])).ok();
        let (entry, wide) = (end[6] as usize, end[7] as usize);
        if !(1..=8).contains(&entry) || !(1..=8).contains(&wide) {
            return None;
        }
        Some(Binary { bytes, wide, table: (at(24)?, at(8)?, entry), top: at(16)?, left: MOST })
    }

    fn top(mut self) -> Option<Value> {
        self.value(self.top, 0)
    }

    fn part(&self, at: usize, n: usize) -> Option<&'a [u8]> {
        self.bytes.get(at..at.checked_add(n)?)
    }

    fn value(&mut self, n: usize, depth: usize) -> Option<Value> {
        let (table, count, entry) = self.table;
        // Values may be shared, so a small file can stand for no end of them.
        self.left = self.left.checked_sub(1)?;
        if n >= count || depth > DEEPEST {
            return None;
        }
        let at = usize::try_from(number(self.part(table.checked_add(n.checked_mul(entry)?)?, entry)?)).ok()?;
        let mark = *self.bytes.get(at)?;
        let (kind, low) = (mark >> 4, (mark & 15) as usize);
        let at = at + 1;
        Some(match kind {
            0 => match low {
                8 => Value::Bool(false),
                9 => Value::Bool(true),
                _ => Value::Null,
            },
            1 if low < 4 => Value::from(number(self.part(at, 1 << low)?) as i64),
            1 => Value::Null,
            2 | 3 => {
                let b = self.part(at, 1 << low.min(4))?;
                let f = match b.len() {
                    4 => f32::from_be_bytes(b.try_into().ok()?) as f64,
                    8 => f64::from_be_bytes(b.try_into().ok()?),
                    _ => return None,
                };
                if kind == 3 { Value::from((f + EPOCH) as i64) } else { Value::from(f) }
            }
            8 => Value::Null,
            _ => {
                // How many there are of what it holds: a long count is a number of its own.
                let (many, at) = if low < 15 {
                    (low, at)
                } else {
                    let mark = *self.bytes.get(at)?;
                    let w = 1usize << (mark & 15).min(3);
                    (usize::try_from(number(self.part(at + 1, w)?)).ok().filter(|_| mark >> 4 == 1)?, at + 1 + w)
                };
                match kind {
                    5 => Value::from(String::from_utf8_lossy(self.part(at, many)?).into_owned()),
                    6 => {
                        let units: Vec<u16> = self.part(at, many.checked_mul(2)?)?.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                        Value::from(String::from_utf16_lossy(&units))
                    }
                    10..=12 => {
                        let refs = self.part(at, many.checked_mul(self.wide)?)?;
                        Value::Array(refs.chunks(self.wide).map(|r| self.value(number(r) as usize, depth + 1)).collect::<Option<_>>()?)
                    }
                    13 => {
                        let refs = self.part(at, many.checked_mul(self.wide)?.checked_mul(2)?)?;
                        let (keys, values) = refs.split_at(refs.len() / 2);
                        let mut out = Map::new();
                        for (k, v) in keys.chunks(self.wide).zip(values.chunks(self.wide)) {
                            let key = self.value(number(k) as usize, depth + 1)?;
                            out.insert(key.as_str()?.to_string(), self.value(number(v) as usize, depth + 1)?);
                        }
                        Value::Object(out)
                    }
                    _ => Value::Null,
                }
            }
        })
    }
}

/// The next tag of some XML, without its brackets: what comes before it, comments and the like are passed over.
fn tag<'a>(rest: &mut &'a str) -> Option<&'a str> {
    loop {
        let all: &'a str = rest;
        let from = &all[all.find('<')? + 1..];
        if let Some(note) = from.strip_prefix("!--") {
            *rest = &note[note.find("-->")? + 3..];
            continue;
        }
        let end = from.find('>')?;
        *rest = &from[end + 1..];
        if !from.starts_with(['!', '?']) {
            return Some(from[..end].trim());
        }
    }
}

/// The value that comes next. `None` at the end of what holds it as well.
fn xml(rest: &mut &str, depth: usize) -> Option<Value> {
    let name = tag(rest)?;
    if depth > DEEPEST {
        return None;
    }
    let mut text = |name: &str| -> Option<String> {
        let end = rest.find(&format!("</{name}>"))?;
        let inside = unescape(&rest[..end]);
        *rest = &rest[end + name.len() + 3..];
        Some(inside)
    };
    Some(match name {
        "true/" => Value::Bool(true),
        "false/" => Value::Bool(false),
        "string/" => Value::from(""),
        "array/" => Value::Array(Vec::new()),
        "dict/" => Value::Object(Map::new()),
        "string" => Value::from(text(name)?),
        "integer" => text(name)?.trim().parse::<i64>().map_or(Value::Null, Value::from),
        "real" => text(name)?.trim().parse::<f64>().map_or(Value::Null, Value::from),
        "date" => seconds(text(name)?.trim()).map_or(Value::Null, Value::from),
        "data" => text(name).map(|_| Value::Null)?,
        "array" => {
            let mut out = Vec::new();
            while !closes(rest, "array") {
                out.push(xml(rest, depth + 1)?);
            }
            tag(rest)?;
            Value::Array(out)
        }
        "dict" => {
            let mut out = Map::new();
            while !closes(rest, "dict") {
                if tag(rest)? != "key" {
                    return None;
                }
                let end = rest.find("</key>")?;
                let key = unescape(&rest[..end]);
                *rest = &rest[end + 6..];
                out.insert(key, xml(rest, depth + 1)?);
            }
            tag(rest)?;
            Value::Object(out)
        }
        _ => return None,
    })
}

/// Is the next tag the one that ends a list?
fn closes(rest: &str, name: &str) -> bool {
    let mut ahead = rest;
    tag(&mut ahead).is_some_and(|t| t.strip_prefix('/') == Some(name))
}

/// "2024-02-29T12:30:05Z" in seconds since 1970.
fn seconds(date: &str) -> Option<i64> {
    let mut n = date.split(['-', 'T', ':', 'Z']).filter(|p| !p.is_empty()).map(|p| p.parse::<i64>());
    let mut next = || n.next()?.ok();
    let (y, m, d, hour, min, sec) = (next()?, next()?, next()?, next()?, next()?, next()?);
    if !(1..=9999).contains(&y) || !(1..=12).contains(&m) {
        return None;
    }
    // Days since 1970, by the usual reckoning from the first of March.
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d - 1 - 719_468;
    Some(days * 86400 + hour * 3600 + min * 60 + sec)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Write a value as a binary list, as Safari would have it on the disk.
    pub fn binary(v: &Value) -> Vec<u8> {
        fn put(v: &Value, out: &mut Vec<Vec<u8>>) -> u16 {
            let n = out.len();
            out.push(Vec::new());
            let head = |kind: u8, many: usize| {
                if many < 15 { vec![kind << 4 | many as u8] } else { vec![kind << 4 | 15, 0x11, (many >> 8) as u8, many as u8] }
            };
            let refs = |r: Vec<u16>| r.into_iter().flat_map(u16::to_be_bytes).collect::<Vec<u8>>();
            out[n] = match v {
                Value::Null => vec![0],
                Value::Bool(b) => vec![8 + *b as u8],
                Value::Number(i) if i.is_i64() => [vec![0x13], i.as_i64().unwrap().to_be_bytes().to_vec()].concat(),
                // Numbers with a fraction stand for dates here.
                Value::Number(f) => [vec![0x33], f.as_f64().unwrap().to_be_bytes().to_vec()].concat(),
                Value::String(s) if s.is_ascii() => [head(5, s.len()), s.as_bytes().to_vec()].concat(),
                Value::String(s) => {
                    let units: Vec<u16> = s.encode_utf16().collect();
                    [head(6, units.len()), refs(units)].concat()
                }
                Value::Array(a) => {
                    let kids = a.iter().map(|k| put(k, out)).collect::<Vec<_>>();
                    [head(10, a.len()), refs(kids)].concat()
                }
                Value::Object(o) => {
                    let mut kids: Vec<u16> = o.keys().map(|k| put(&Value::from(k.as_str()), out)).collect();
                    kids.extend(o.values().map(|k| put(k, out)).collect::<Vec<_>>());
                    [head(13, o.len()), refs(kids)].concat()
                }
            };
            n as u16
        }
        let mut all = Vec::new();
        put(v, &mut all);
        let (mut out, mut table) = (b"bplist00".to_vec(), Vec::new());
        for one in &all {
            table.extend((out.len() as u32).to_be_bytes());
            out.extend(one);
        }
        let at = out.len() as u64;
        out.extend(table);
        out.extend([0, 0, 0, 0, 0, 0, 4, 2]);
        for n in [all.len() as u64, 0, at] {
            out.extend(n.to_be_bytes());
        }
        out
    }

    #[test]
    fn lists_of_both_kinds_are_read_and_bad_ones_refused() {
        let long = "a long name, longer than fifteen letters";
        let v = serde_json::json!({ "Title": "caf\u{e9} \u{1F600}", "Long": long, "Kids": (0..20).collect::<Vec<i32>>(), "Yes": true, "None": null, "When": 0.5 });
        let got = read(&binary(&v)).unwrap();
        assert_eq!((&got["Title"], &got["Long"], &got["Kids"], &got["Yes"], &got["None"]), (&v["Title"], &v["Long"], &v["Kids"], &v["Yes"], &v["None"]));
        assert_eq!(got["When"], 978_307_200);
        let text = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n\
            <key>A &amp; B</key><string>x &lt;y&gt;</string><!-- a <note> --><key>N</key><array><integer>-5</integer><true/><string/><dict/><data>AAAA</data></array>\n<key>D</key><date>2024-02-29T12:30:05Z</date></dict></plist>";
        assert_eq!(read(text.as_bytes()).unwrap(), serde_json::json!({ "A & B": "x <y>", "N": [-5, true, "", {}, null], "D": 1709209805 }));
        assert_eq!(seconds("1970-01-01T00:00:00Z"), Some(0));
        // Cut short anywhere, or with any byte of it changed, a list is read or refused, and nothing worse.
        let whole = binary(&v);
        for cut in 0..whole.len() {
            let _ = read(&whole[..cut]);
            let mut bent = whole.clone();
            bent[cut] ^= 0xFF;
            let _ = read(&bent);
        }
        for cut in (0..text.len()).filter(|&i| text.is_char_boundary(i)) {
            assert_eq!(read(&text.as_bytes()[..cut]).is_some(), cut > text.rfind("</dict>").unwrap() + 6, "{cut}");
        }
        // A list that holds itself comes to an end, and so does one whose parts are shared over and over.
        let mut own = b"bplist00\xA1\x00\x08".to_vec();
        own.extend([0, 0, 0, 0, 0, 0, 1, 1]);
        for n in [1u64, 0, 10] {
            own.extend(n.to_be_bytes());
        }
        assert_eq!(read(&own), None);
        let mut twice = b"bplist00".to_vec();
        for i in 1..=60u8 {
            twice.extend([0xA2, i, i]);
        }
        twice.push(9);
        twice.extend((0..=60u8).map(|i| 8 + 3 * i));
        twice.extend([0, 0, 0, 0, 0, 0, 1, 1]);
        for n in [61u64, 0, 8 + 181] {
            twice.extend(n.to_be_bytes());
        }
        assert_eq!(read(&twice), None);
    }
}
