//! The names that stand for this machine's addresses in the candidates pages are given
//! (RFC 8828; as in draft-ietf-mmusic-mdns-ice-candidates, but they are not announced on the
//! network: only this browser can tell whose they are). The names other browsers make up and do
//! announce are asked of the system, which knows how.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;

static NAMES: Mutex<Option<HashMap<String, IpAddr>>> = Mutex::new(None);
const MOST: usize = 1024;

pub fn put(name: &str, at: IpAddr) {
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    let names = names.get_or_insert_with(HashMap::new);
    if names.len() < MOST {
        names.insert(name.to_string(), at);
    }
}

pub fn get(name: &str) -> Option<IpAddr> {
    NAMES.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(name).copied()
}

/// Is this a name as browsers make them up: a UUID, and `.local`? No other name is looked up, so
/// that a page cannot ask what else is called what on the network.
pub fn made_up(name: &str) -> bool {
    let Some(id) = name.strip_suffix(".local") else { return false };
    let parts: Vec<&str> = id.split('-').collect();
    parts.iter().map(|p| p.len()).eq([8, 4, 4, 4, 12]) && parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub fn drop(name: &str) {
    if let Some(names) = NAMES.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        names.remove(name);
    }
}
