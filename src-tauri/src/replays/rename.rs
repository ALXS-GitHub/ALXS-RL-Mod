//! In-game rename: rewrites the `ReplayName` header property and the header
//! CRC, leaving the content section byte-identical.
//!
//! File layout: `u32 header_size, u32 header_crc, header[header_size],
//! u32 content_size, u32 content_crc, content…`. The CRC is Rocket League's
//! own CRC-32 variant (`boxcars::crc::calc_crc`). The header is a property
//! list walked with the same rules as boxcars (the tag sizes are not
//! trusted), so only the bytes of one top-level property change.

use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RenameError {
    #[error("not a replay file or truncated header")]
    Malformed,
    #[error("replay name must be 1 to {MAX_NAME_CHARS} characters, without control characters")]
    InvalidName,
    #[error("the rewritten replay did not verify: {0}")]
    Verify(String),
}

/// Longest name accepted (the game's own text box is shorter).
pub const MAX_NAME_CHARS: usize = 64;

/// A top-level property: raw name, start and end byte offsets.
type PropSpan = (Vec<u8>, usize, usize);

struct Walker<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl Walker<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], RenameError> {
        let end = self.pos.checked_add(n).ok_or(RenameError::Malformed)?;
        let s = self.buf.get(self.pos..end).ok_or(RenameError::Malformed)?;
        self.pos = end;
        Ok(s)
    }
    fn i32(&mut self) -> Result<i32, RenameError> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    /// FString: i32 length incl. NUL, negative = UTF-16 code units. Returns
    /// the raw bytes without the terminator.
    fn fstring(&mut self) -> Result<Vec<u8>, RenameError> {
        let len = self.i32()?;
        if !(-10_000..=10_000).contains(&len) {
            return Err(RenameError::Malformed);
        }
        let bytes = if len < 0 {
            self.take(len.unsigned_abs() as usize * 2)?
        } else {
            self.take(len as usize)?
        };
        let keep = bytes.len().saturating_sub(if len < 0 { 2 } else { 1 });
        Ok(bytes[..keep].to_vec())
    }
    /// Walks one property list up to and including its `None` terminator.
    /// Returns, for each property, `(name, start, end)` byte offsets, and
    /// the offset where the `None` terminator starts.
    fn props(&mut self, depth: usize) -> Result<(Vec<PropSpan>, usize), RenameError> {
        if depth > 8 {
            return Err(RenameError::Malformed);
        }
        let mut out = Vec::new();
        for _ in 0..4096 {
            let start = self.pos;
            let name = self.fstring()?;
            if name == b"None" {
                return Ok((out, start));
            }
            let kind = self.fstring()?;
            self.take(8)?; // size + array index, not trusted (as boxcars)
            match kind.as_slice() {
                b"BoolProperty" => {
                    self.take(1)?;
                }
                b"ByteProperty" => {
                    let k = self.fstring()?;
                    if k == b"None" {
                        self.take(1)?;
                    } else {
                        self.fstring()?;
                    }
                }
                b"FloatProperty" | b"IntProperty" => {
                    self.take(4)?;
                }
                b"QWordProperty" => {
                    self.take(8)?;
                }
                b"NameProperty" | b"StrProperty" => {
                    self.fstring()?;
                }
                b"ArrayProperty" => {
                    let count = self.i32()?;
                    for _ in 0..count.max(0) {
                        self.props(depth + 1)?;
                    }
                }
                b"StructProperty" => {
                    self.fstring()?;
                    self.props(depth + 1)?;
                }
                _ => return Err(RenameError::Malformed),
            }
            out.push((name, start, self.pos));
        }
        Err(RenameError::Malformed)
    }
}

fn push_fstring(out: &mut Vec<u8>, s: &str) {
    if s.is_ascii() {
        out.extend((s.len() as i32 + 1).to_le_bytes());
        out.extend(s.as_bytes());
        out.push(0);
    } else {
        let units: Vec<u16> = s.encode_utf16().chain([0]).collect();
        out.extend((-(units.len() as i32)).to_le_bytes());
        for u in units {
            out.extend(u.to_le_bytes());
        }
    }
}

/// The serialized `ReplayName` property: tag (name, type, value size,
/// array index) then the FString value.
pub fn name_property(name: &str) -> Vec<u8> {
    let mut value = Vec::new();
    push_fstring(&mut value, name);
    let mut out = Vec::new();
    push_fstring(&mut out, "ReplayName");
    push_fstring(&mut out, "StrProperty");
    out.extend((value.len() as u32).to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend(value);
    out
}

/// Trimmed name, or `InvalidName`.
pub fn validate_name(raw: &str) -> Result<String, RenameError> {
    let name = raw.trim();
    let chars = name.chars().count();
    if chars == 0 || chars > MAX_NAME_CHARS || name.chars().any(char::is_control) {
        return Err(RenameError::InvalidName);
    }
    Ok(name.to_owned())
}

/// Returns the whole file with `ReplayName` set to `name` (replaced, or
/// inserted before the header's `None` terminator when the replay is
/// unnamed) and the header size + CRC updated.
pub fn rename_bytes(data: &[u8], name: &str) -> Result<Vec<u8>, RenameError> {
    let name = validate_name(name)?;
    let read_u32 = |at: usize| -> Result<u32, RenameError> {
        let b = data.get(at..at + 4).ok_or(RenameError::Malformed)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let header_size = read_u32(0)? as usize;
    let header_end = 8usize
        .checked_add(header_size)
        .filter(|e| *e <= data.len())
        .ok_or(RenameError::Malformed)?;
    let header = &data[8..header_end];

    let mut w = Walker {
        buf: header,
        pos: 0,
    };
    let major = w.i32()?;
    let minor = w.i32()?;
    if major > 865 && minor > 17 {
        w.i32()?; // net version
    }
    let game_type = w.fstring()?;
    if !game_type.starts_with(b"TAGame.") {
        return Err(RenameError::Malformed);
    }
    let (props, none_at) = w.props(0)?;

    let replacement = name_property(&name);
    let (cut_start, cut_end) = props
        .iter()
        .find(|(n, _, _)| n == b"ReplayName")
        .map(|(_, s, e)| (*s, *e))
        .unwrap_or((none_at, none_at));

    let mut new_header = Vec::with_capacity(header.len() + replacement.len());
    new_header.extend(&header[..cut_start]);
    new_header.extend(&replacement);
    new_header.extend(&header[cut_end..]);

    let crc = boxcars::crc::calc_crc(&new_header);
    let mut out = Vec::with_capacity(data.len() + replacement.len());
    out.extend((new_header.len() as u32).to_le_bytes());
    out.extend(crc.to_le_bytes());
    out.extend(&new_header);
    out.extend(&data[header_end..]);
    Ok(out)
}

/// Re-parses the rewritten bytes with every CRC checked and confirms the
/// name. Guards against writing a replay the game would call corrupt.
pub fn verify(bytes: &[u8], expected: &str) -> Result<(), RenameError> {
    let replay = boxcars::ParserBuilder::new(bytes)
        .always_check_crc()
        .never_parse_network_data()
        .parse()
        .map_err(|e| RenameError::Verify(e.to_string()))?;
    let name = replay
        .properties
        .iter()
        .find(|(k, _)| k == "ReplayName")
        .and_then(|(_, v)| v.as_string());
    if name == Some(expected.trim()) {
        Ok(())
    } else {
        Err(RenameError::Verify(format!("name reads back as {name:?}")))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn fstr(out: &mut Vec<u8>, s: &str) {
        push_fstring(out, s);
    }

    fn tag(out: &mut Vec<u8>, name: &str, kind: &str, size: u32) {
        fstr(out, name);
        fstr(out, kind);
        out.extend(size.to_le_bytes());
        out.extend(0u32.to_le_bytes());
    }

    /// A small but complete replay: header with nested arrays/structs, and
    /// an empty-ish content section, both CRCs valid.
    pub(crate) fn synthetic_replay(name: Option<&str>) -> Vec<u8> {
        let mut h = Vec::new();
        h.extend(868i32.to_le_bytes());
        h.extend(32i32.to_le_bytes());
        h.extend(10i32.to_le_bytes());
        fstr(&mut h, "TAGame.Replay_Soccar_TA");
        tag(&mut h, "TeamSize", "IntProperty", 4);
        h.extend(2i32.to_le_bytes());
        tag(&mut h, "bForfeit", "BoolProperty", 0);
        h.push(1);
        // Array of one struct-bearing element.
        tag(&mut h, "PlayerStats", "ArrayProperty", 0);
        h.extend(1i32.to_le_bytes());
        tag(&mut h, "PlayerID", "StructProperty", 0);
        fstr(&mut h, "UniqueNetId");
        tag(&mut h, "Uid", "QWordProperty", 8);
        h.extend(7u64.to_le_bytes());
        tag(&mut h, "Platform", "ByteProperty", 0);
        fstr(&mut h, "OnlinePlatform");
        fstr(&mut h, "OnlinePlatform_Epic");
        fstr(&mut h, "None");
        tag(&mut h, "Name", "StrProperty", 0);
        fstr(&mut h, "Player");
        tag(&mut h, "Team", "IntProperty", 4);
        h.extend(0i32.to_le_bytes());
        fstr(&mut h, "None");
        if let Some(n) = name {
            h.extend(name_property(n));
        }
        tag(&mut h, "RecordFPS", "FloatProperty", 4);
        h.extend(30f32.to_le_bytes());
        tag(&mut h, "MapName", "NameProperty", 0);
        fstr(&mut h, "Stadium_P");
        fstr(&mut h, "None");

        // Content: levels, keyframes, network data, debug info, tick marks,
        // packages, objects, names, class indices, net cache — all empty.
        let mut c = Vec::new();
        c.extend(0i32.to_le_bytes()); // levels
        c.extend(0i32.to_le_bytes()); // keyframes
        c.extend(0i32.to_le_bytes()); // network data size
        for _ in 0..7 {
            c.extend(0i32.to_le_bytes());
        }

        let mut out = Vec::new();
        out.extend((h.len() as u32).to_le_bytes());
        out.extend(boxcars::crc::calc_crc(&h).to_le_bytes());
        out.extend(&h);
        out.extend((c.len() as u32).to_le_bytes());
        out.extend(boxcars::crc::calc_crc(&c).to_le_bytes());
        out.extend(&c);
        out
    }

    fn parse(bytes: &[u8]) -> boxcars::Replay {
        boxcars::ParserBuilder::new(bytes)
            .always_check_crc()
            .never_parse_network_data()
            .parse()
            .expect("valid replay")
    }

    fn content(bytes: &[u8]) -> &[u8] {
        let size = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
        &bytes[8 + size..]
    }

    #[test]
    fn synthetic_replay_is_valid() {
        let r = parse(&synthetic_replay(Some("Old")));
        assert!(r.properties.iter().any(|(k, _)| k == "PlayerStats"));
    }

    #[test]
    fn replaces_an_existing_name() {
        let src = synthetic_replay(Some("Old name"));
        let out = rename_bytes(&src, "  Clutch save  ").unwrap();
        verify(&out, "Clutch save").unwrap();
        assert_eq!(content(&src), content(&out), "content untouched");
        let r = parse(&out);
        let names: Vec<_> = r.properties.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(names.iter().filter(|k| **k == "ReplayName").count(), 1);
        // Property order is kept.
        assert_eq!(
            names,
            [
                "TeamSize",
                "bForfeit",
                "PlayerStats",
                "ReplayName",
                "RecordFPS",
                "MapName"
            ]
        );
    }

    #[test]
    fn inserts_a_name_in_unnamed_replays() {
        let src = synthetic_replay(None);
        let out = rename_bytes(&src, "Première").unwrap();
        verify(&out, "Première").unwrap();
        assert_eq!(content(&src), content(&out));
    }

    #[test]
    fn rename_is_idempotent_and_reversible() {
        let src = synthetic_replay(Some("Same"));
        assert_eq!(rename_bytes(&src, "Same").unwrap(), src);
        let there = rename_bytes(&src, "Another, longer name").unwrap();
        assert_eq!(rename_bytes(&there, "Same").unwrap(), src);
    }

    #[test]
    fn rejects_bad_names_and_garbage() {
        let src = synthetic_replay(None);
        assert_eq!(rename_bytes(&src, "   "), Err(RenameError::InvalidName));
        assert_eq!(rename_bytes(&src, "a\nb"), Err(RenameError::InvalidName));
        assert_eq!(
            rename_bytes(&src, &"x".repeat(MAX_NAME_CHARS + 1)),
            Err(RenameError::InvalidName)
        );
        assert_eq!(rename_bytes(b"nope", "x"), Err(RenameError::Malformed));
        assert_eq!(rename_bytes(&src[..40], "x"), Err(RenameError::Malformed));
    }

    #[test]
    fn verify_catches_a_bad_crc() {
        let mut out = rename_bytes(&synthetic_replay(None), "Name").unwrap();
        out[4] ^= 0xFF;
        assert!(matches!(verify(&out, "Name"), Err(RenameError::Verify(_))));
    }
}
