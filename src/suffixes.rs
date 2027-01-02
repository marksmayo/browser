//! Whose name is whose: the suffixes under which anyone can register a name of their own, such as "co.uk" and
//! "github.io". What one owner holds under them is a site.
//!
//! The list is the Public Suffix List (<https://publicsuffix.org>), which is under the Mozilla Public License 2.0
//! (<https://mozilla.org/MPL/2.0/>), and so is `suffixes/list.bin`, which `scripts/suffixes.py` makes of it: that
//! says where the list is to be had and how it is written there. Both of its parts count, what registries
//! have set down and what others, who let anyone have a name under theirs, have asked for.

use std::sync::LazyLock;

/// What is said of a name: it is a suffix, whatever is one label longer is, or it is none though that is said.
const SUFFIX: u8 = 1;
const UNDER: u8 = 2;
const NOT: u8 = 4;

/// Unpacked when it is first asked about something.
static LIST: LazyLock<List> = LazyLock::new(|| {
    let text = miniz_oxide::inflate::decompress_to_vec_with_limit(include_bytes!("suffixes/list.bin"), 1 << 20).unwrap_or_default();
    List::read(std::str::from_utf8(&text).unwrap_or(""))
});

#[derive(Default)]
struct List {
    /// All the names, one after another, and where each of them is, in the order of the alphabet.
    names: String,
    at: Vec<(u32, u8, u8)>,
}

impl List {
    /// Read the tree that the script has written.
    fn read(text: &str) -> List {
        let tree = text.split_once('\n').map_or("", |t| t.1);
        let mut list = List { names: String::with_capacity(tree.len() * 2), at: Vec::new() };
        // The names that what is being read is under, by where they are.
        let mut above: Vec<usize> = Vec::new();
        for word in tree.split_inclusive([',', '(', ')']) {
            let (word, end) = match word.as_bytes().last() {
                Some(&c @ (b',' | b'(' | b')')) => (&word[..word.len() - 1], c),
                _ => (word, b','),
            };
            let name = word.trim_end_matches(['*', '!', '-']);
            if !name.is_empty() {
                let marks = &word[name.len()..];
                let kind = if marks.contains('!') { NOT } else if marks.contains('-') { 0 } else { SUFFIX };
                let what = kind | if marks.contains('*') { UNDER } else { 0 };
                let from = list.names.len();
                list.names.push_str(name);
                if let Some(&i) = above.last() {
                    let (start, len, _) = list.at[i];
                    list.names.push('.');
                    list.names.extend_from_within(start as usize..start as usize + len as usize);
                }
                list.at.push((from as u32, (list.names.len() - from) as u8, what));
            }
            match end {
                b'(' => above.push(list.at.len().saturating_sub(1)),
                b')' => drop(above.pop()),
                _ => {}
            }
        }
        let List { names, at } = &mut list;
        at.sort_unstable_by(|a, b| said(names, a).cmp(said(names, b)));
        names.shrink_to_fit();
        at.shrink_to_fit();
        list
    }

    fn of(&self, name: &str) -> Option<u8> {
        self.at.binary_search_by(|a| said(&self.names, a).cmp(name)).ok().map(|i| self.at[i].2)
    }
}

fn said<'a>(names: &'a str, &(from, len, _): &(u32, u8, u8)) -> &'a str {
    &names[from as usize..from as usize + len as usize]
}

/// The part of a host that one owner has registered: "example.co.uk" of "www.example.co.uk". None if it is only
/// a suffix itself, or no name at all. The host is as it stands in an address: in small letters and ASCII.
pub fn registered(host: &str) -> Option<&str> {
    let bare = host.strip_suffix('.').unwrap_or(host);
    if bare.split('.').any(str::is_empty) {
        return None;
    }
    // Where each label begins, from the last one on. What nobody has a rule for is a suffix if it is one label.
    let begins: Vec<usize> = bare.rmatch_indices('.').map(|m| m.0 + 1).chain([0]).collect();
    let mut labels = 1;
    for (i, &at) in begins.iter().enumerate() {
        // (Names that only lead to longer ones are in the list as well.)
        let Some(what) = LIST.of(&bare[at..]) else { break };
        if what & NOT != 0 {
            labels = i;
            break;
        }
        if what & SUFFIX != 0 {
            labels = labels.max(i + 1);
        }
        if what & UNDER != 0 {
            labels = labels.max(i + 2);
        }
    }
    begins.get(labels).map(|&at| &host[at..])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name as an address has it.
    fn ascii(name: &str) -> String {
        url::Url::parse(&format!("http://{name}/")).unwrap().host_str().unwrap().to_string()
    }

    #[test]
    fn the_cases_that_come_with_the_list() {
        // tests/test_psl.txt of the list: checkPublicSuffix(name, what is registered of it)
        let mut n = 0;
        for line in include_str!("suffixes/cases.txt").lines().filter_map(|l| l.strip_prefix("checkPublicSuffix(")?.strip_suffix(");")) {
            let (name, want) = line.split_once(", ").unwrap();
            let text = |s: &str| (s != "null").then(|| ascii(s.trim_matches('\'')));
            let Some(name) = text(name) else { continue };
            assert_eq!(registered(&name).map(str::to_string), text(want), "{name}");
            n += 1;
        }
        assert!(n > 70, "{n}");
    }

    #[test]
    fn the_list_is_whole_and_as_addresses_have_it() {
        let l = &*LIST;
        let rules: usize = l.at.iter().map(|a| a.2.count_ones() as usize).sum();
        assert!(rules > 10_000, "{rules}");
        assert!(l.at.is_sorted_by(|a, b| said(&l.names, a) < said(&l.names, b)), "each is there once");
        // In capitals or other letters they would never be found.
        let odd: Vec<&str> = l.at.iter().map(|a| said(&l.names, a)).filter(|n| ascii(n) != *n).collect();
        assert!(odd.is_empty(), "{odd:?}");
    }

    #[test]
    fn stars_exceptions_and_what_others_asked_for() {
        for (name, want) in [
            ("one.github.io", Some("one.github.io")),
            ("github.io", None),
            ("a.b.one.github.io", Some("one.github.io")),
            // A rule for a longer name says nothing of the shorter ones on the way to it.
            ("amazonaws.com", Some("amazonaws.com")),
            ("bucket.s3.amazonaws.com", Some("bucket.s3.amazonaws.com")),
            ("s3.amazonaws.com", None),
            ("x.ck", None),
            ("www.ck", Some("www.ck")),
            ("a.www.ck", Some("www.ck")),
            ("localhost", None),
            ("app.localhost", Some("app.localhost")),
            // A closing dot is no label, and stays.
            ("www.example.co.uk.", Some("example.co.uk.")),
            ("co.uk.", None),
            ("", None),
            (".", None),
            ("..", None),
            ("a..com", None),
        ] {
            assert_eq!(registered(name), want, "{name}");
        }
        let long = "a.".repeat(5000) + "example.com";
        assert_eq!(registered(&long), Some("example.com"));
    }
}
