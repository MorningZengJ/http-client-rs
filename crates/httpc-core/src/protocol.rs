//! Protocol-level request model shared by the parser, transport, and
//! error layers.

/// The protocol version requested on the request line. A missing token
/// lets reqwest negotiate its default (HTTP/2 over TLS where available).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum HttpVersion {
    #[serde(rename = "HTTP/1.0")]
    Http10,
    #[serde(rename = "HTTP/1.1")]
    Http11,
    #[serde(rename = "HTTP/2")]
    Http2,
    /// `HTTP/2 (Prior Knowledge)` — cleartext h2c, no ALPN upgrade.
    #[serde(rename = "HTTP/2 (Prior Knowledge)")]
    Http2PriorKnowledge,
    #[serde(rename = "HTTP/3")]
    Http3,
}
