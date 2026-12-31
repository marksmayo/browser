//! WebRTC's network side, written here on `std::net` and `ring`: STUN and ICE to find a way to the
//! other peer, DTLS to make it private, SCTP on that for data channels. Each layer is a module that
//! does no I/O and reads no clock; `peer` joins them on a socket, on a thread per peer connection.
//! `sdp` reads and writes session descriptions; `api` is what the page's scripts are given.
//!
//! Audio and video are not here: no SRTP, no RTP, no codecs, no capture.

pub mod api;
pub mod cert;
pub mod dcep;
pub mod dtls;
pub mod ice;
pub mod peer;
pub mod sctp;
pub mod sdp;
pub mod stun;

/// The names that stand for this machine's addresses in the candidates pages are given
/// (RFC 8828; as in draft-ietf-mmusic-mdns-ice-candidates, but they are not announced on the
/// network: only this browser can tell whose they are).
pub mod names {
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

    pub fn drop(name: &str) {
        if let Some(names) = NAMES.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            names.remove(name);
        }
    }
}
