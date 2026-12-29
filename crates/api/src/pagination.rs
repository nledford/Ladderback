//! The REST API's one pagination contract (decision 259, #2048): a strict
//! page-size parser, an opaque cursor bound to its list and filters, the
//! `{ items, next }` envelope, and the `since`/`until` window every export
//! list takes.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// A list's stated page-size default and maximum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageLimits {
    default: usize,
    maximum: usize,
}

impl PageLimits {
    /// A list's `default` and maximum page size. Both are positive and the
    /// default is at most the maximum, as the contract tests require.
    pub const fn new(default: usize, maximum: usize) -> Self {
        Self { default, maximum }
    }

    /// The page size for a request's `limit`: the default when absent, and
    /// otherwise a whole number from 1 to the maximum. Nothing is clamped.
    pub fn parse(self, given: Option<&str>) -> Result<usize, LimitProblem> {
        let Some(text) = given else {
            return Ok(self.default);
        };
        let Ok(value) = text.parse::<usize>() else {
            return Err(LimitProblem::NotANumber);
        };
        if value == 0 || value > self.maximum {
            return Err(LimitProblem::OutOfRange);
        }
        Ok(value)
    }
}

/// Operations history keeps the 50-operation default and 200-operation cap
/// it had before the shared contract (#2048).
pub const OPERATIONS_LIMITS: PageLimits = PageLimits::new(50, 200);

/// A repository's snapshot list pages like operations: 50 by default, at
/// most 200 (#2048).
pub const SNAPSHOTS_LIMITS: PageLimits = PageLimits::new(50, 200);

/// Why a `limit` was refused. The route reports both as
/// `400 invalid-arguments` naming `limit` with problem `invalid`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitProblem {
    /// The value is not a non-negative whole number.
    NotANumber,
    /// The value is zero or above the list's maximum.
    OutOfRange,
}

/// The `since`/`until` export window: `since` is inclusive and `until` is
/// exclusive, both RFC 3339 instants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimeWindow {
    pub since: Option<Timestamp>,
    pub until: Option<Timestamp>,
}

/// Which RFC 3339 bound of a [`TimeWindow`] could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeBoundError {
    Since,
    Until,
}

impl TimeBoundError {
    /// The query parameter's name, for `400 invalid-arguments`.
    pub const fn field(self) -> &'static str {
        match self {
            Self::Since => "since",
            Self::Until => "until",
        }
    }
}

impl TimeWindow {
    /// Parses the query's `since` and `until`; each must be RFC 3339 when
    /// present. The window includes its `since` instant and excludes its
    /// `until` instant.
    pub fn parse(since: Option<&str>, until: Option<&str>) -> Result<Self, TimeBoundError> {
        let since = since
            .map(|text| text.parse::<Timestamp>().map_err(|_| TimeBoundError::Since))
            .transpose()?;
        let until = until
            .map(|text| text.parse::<Timestamp>().map_err(|_| TimeBoundError::Until))
            .transpose()?;
        Ok(Self { since, until })
    }

    /// Whether `at` falls in `[since, until)`.
    pub fn contains(self, at: Timestamp) -> bool {
        self.since.is_none_or(|since| at >= since) && self.until.is_none_or(|until| at < until)
    }

    /// The canonical filter pairs this window contributes to a cursor. The
    /// parsed instants are written in UTC, so equivalent RFC 3339 spellings
    /// keep one cursor scope.
    pub fn filters(self) -> Vec<(&'static str, String)> {
        let mut filters = Vec::new();
        if let Some(since) = self.since {
            filters.push(("since", since.to_string()));
        }
        if let Some(until) = self.until {
            filters.push(("until", until.to_string()));
        }
        filters
    }
}

/// One page of any list: its items, and the opaque cursor for the page after
/// it, absent on the last page (decision 259).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub struct PageDto<T> {
    pub items: Vec<T>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

impl<T> Default for PageDto<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            next: None,
        }
    }
}

/// The most UTF-8 bytes a cursor token may carry. It is input from outside
/// the daemon, so decoding rejects a longer one before allocating its payload.
const MAX_TOKEN_BYTES: usize = 8 * 1024;

/// The most UTF-8 bytes a decoded cursor key may carry.
const MAX_KEY_BYTES: usize = 2 * 1024;

/// The cursor's wire version. A token whose version is not this one is
/// invalid, never read as a newer format.
const CURSOR_VERSION: u8 = 1;

/// A page cursor's decoded or decoded-to-be payload. The list name and the
/// canonical filters bind it to the request that issued it; changing either
/// makes it `invalid-cursor`.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CursorPayload {
    v: u8,
    list: String,
    filters: Vec<(String, String)>,
    key: String,
}

/// An opaque keyset cursor: its list, the filters it was issued under, and
/// the unique key of the last item on its page (decision 259).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageCursor {
    list: String,
    filters: Vec<(String, String)>,
    key: String,
}

/// Why a cursor token was refused. Every case is `400 invalid-cursor`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorError {
    /// Not a `v1.` token, over-long, or not decodable.
    Malformed,
    /// Decoded, but issued for another list or another set of filters.
    AnotherScope,
}

impl PageCursor {
    /// A cursor for `list` under `filters`, whose last item had `key`.
    pub fn new(list: &str, filters: &[(&str, &str)], key: &str) -> Self {
        Self {
            list: list.to_owned(),
            filters: canonical_filters(filters),
            key: key.to_owned(),
        }
    }

    /// The keyset key the next page continues after.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// The cursor's opaque token: `v1.` followed by the lower-case hex of
    /// its JSON payload.
    pub fn token(&self) -> String {
        let payload = CursorPayload {
            v: CURSOR_VERSION,
            list: self.list.clone(),
            filters: self.filters.clone(),
            key: self.key.clone(),
        };
        format!("v1.{}", hex_encode(&cursor_payload(&payload)))
    }

    /// Decodes `token` for `list` under `filters`, refusing a malformed token
    /// and one issued for another list or filters.
    pub fn decode(token: &str, list: &str, filters: &[(&str, &str)]) -> Result<Self, CursorError> {
        if token.len() > MAX_TOKEN_BYTES {
            return Err(CursorError::Malformed);
        }
        let Some(encoded) = token.strip_prefix("v1.") else {
            return Err(CursorError::Malformed);
        };
        let bytes = hex_decode(encoded).ok_or(CursorError::Malformed)?;
        let payload: CursorPayload =
            serde_json::from_slice(&bytes).map_err(|_| CursorError::Malformed)?;
        if payload.v != CURSOR_VERSION
            || payload.key.is_empty()
            || payload.key.len() > MAX_KEY_BYTES
        {
            return Err(CursorError::Malformed);
        }
        let filters = canonical_filters(filters);
        if payload.list != list || payload.filters != filters {
            return Err(CursorError::AnotherScope);
        }
        Ok(Self {
            list: payload.list,
            filters: payload.filters,
            key: payload.key,
        })
    }
}

/// Serializes a cursor payload. The payload holds strings, pairs of them and
/// one integer, all of which JSON always writes.
#[expect(
    clippy::expect_used,
    reason = "the cursor payload holds only strings, pairs and one integer, which JSON always writes"
)]
fn cursor_payload(payload: &CursorPayload) -> Vec<u8> {
    serde_json::to_vec(payload).expect("a cursor payload is always JSON")
}

/// The filters with keys and values sorted, so their order on the request
/// does not change the cursor scope.
fn canonical_filters(filters: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut canonical: Vec<(String, String)> = filters
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();
    canonical.sort();
    canonical
}

/// `bytes` as lower-case hex.
fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        let high = usize::from(byte >> 4);
        let low = usize::from(byte & 0x0f);
        if let (Some(high), Some(low)) = (HEX.get(high), HEX.get(low)) {
            text.push(char::from(*high));
            text.push(char::from(*low));
        }
    }
    text
}

/// The bytes lower-case `text` writes in hex, or `None` when it is not an
/// even number of hex digits.
fn hex_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.len() % 2 != 0 {
        return None;
    }
    let mut decoded = Vec::with_capacity(bytes.len() / 2);
    for &[high_byte, low_byte] in bytes.as_chunks::<2>().0 {
        let high = nibble(high_byte)?;
        let low = nibble(low_byte)?;
        decoded.push((high << 4) | low);
    }
    Some(decoded)
}

/// One lower-case hex digit's value.
fn nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
