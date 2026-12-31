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
pub mod names;
pub mod peer;
pub mod sctp;
pub mod sdp;
pub mod stun;

#[cfg(test)]
mod pages;
