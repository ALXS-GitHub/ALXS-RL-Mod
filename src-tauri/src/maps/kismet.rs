//! Kismet patches: map-specific rewiring of a custom map's level script,
//! applied by the map repair after the import rules (see `repair`).
//!
//! Some maps break because the game changed behaviour, not assets. Example:
//! since the Free Play commands update, the reset button does nothing
//! without a ball on the field (`FreeplayCommands_TA` asserts
//! `Ball != none`) and cars respawn at spawn points computed at load, no
//! longer at the map's `DynamicPlayerStart_TA` that Kismet moves around.
//! Maps like Eversax Olympics rely on both. A patch re-points existing
//! links between existing Kismet objects (no object is created): which ops
//! an output fires, which variables an input reads, which actor an object
//! variable holds.
//!
//! Every edit states the current links (`from`) and the new ones (`to`). A
//! patch applies only when all its edits find exactly their `from` state,
//! so it never touches another map or another version of the same map.
//! Edited exports change size: the following export offsets, inline bulk
//! data offsets and the thumbnail table are shifted, as in the import
//! repair. Deterministic, like the rest of the repair.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use super::repair::{bad, rd_i32, read_imports, read_names, summary, to_usize, wr_i32, Summary};
use crate::base::error::AppResult;

/// A named set of edits that only makes sense together.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Patch {
    /// Short identifier, shown in the repair list (no dots).
    pub id: String,
    /// What the patch restores, shown in the repair list (no dots).
    pub label: String,
    pub edits: Vec<Edit>,
}

/// One link of one Kismet object. Paths are full export paths
/// (`TheWorld.PersistentLevel.Main_Sequence.SeqAct_Teleport_17`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Edit {
    /// Ops fired by output `link` of `export`, as `path#inputIndex`.
    #[serde(rename_all = "camelCase")]
    SetOutput {
        export: String,
        link: String,
        from: Vec<String>,
        to: Vec<String>,
    },
    /// Variables bound to variable link `link` of `export`.
    #[serde(rename_all = "camelCase")]
    SetVariables {
        export: String,
        link: String,
        from: Vec<String>,
        to: Vec<String>,
    },
    /// Object held by a `SeqVar_Object` (`ObjValue`); `from` is empty when
    /// the variable holds nothing.
    #[serde(rename_all = "camelCase")]
    SetObject {
        export: String,
        from: String,
        to: String,
    },
}

impl Edit {
    fn export(&self) -> &str {
        match self {
            Edit::SetOutput { export, .. }
            | Edit::SetVariables { export, .. }
            | Edit::SetObject { export, .. } => export,
        }
    }

    /// Every object path the edit refers to.
    fn paths(&self) -> Vec<&str> {
        match self {
            Edit::SetOutput {
                export, from, to, ..
            }
            | Edit::SetVariables {
                export, from, to, ..
            } => std::iter::once(export.as_str())
                .chain(
                    from.iter()
                        .chain(to)
                        .map(|p| p.split('#').next().unwrap_or(p)),
                )
                .collect(),
            Edit::SetObject { export, from, to } => [export, from, to]
                .into_iter()
                .filter(|p| !p.is_empty())
                .map(String::as_str)
                .collect(),
        }
    }
}

struct ExportEntry {
    /// Position of the entry in the export table.
    entry: usize,
    size: usize,
    offset: usize,
}

/// Header tables needed to resolve paths.
struct Tables {
    names: Vec<String>,
    exports: Vec<ExportEntry>,
    /// Lower-case export path -> object index (1-based).
    by_path: HashMap<String, i32>,
    /// Object index -> path.
    paths: HashMap<i32, String>,
}

fn tables(b: &[u8], s: &Summary) -> AppResult<Tables> {
    let (names, _, _) = read_names(b, s)?;
    let imports = read_imports(b, s)?;
    let mut exports = Vec::with_capacity(s.export_count);
    let mut raw = Vec::with_capacity(s.export_count);
    let mut p = s.export_offset;
    for _ in 0..s.export_count {
        let outer = rd_i32(b, p + 8)?;
        let name = rd_i32(b, p + 12)?;
        let number = rd_i32(b, p + 16)?;
        let size = rd_i32(b, p + 32)?;
        let offset = rd_i32(b, p + 36)?;
        exports.push(ExportEntry {
            entry: p,
            size: usize::try_from(size).unwrap_or(0),
            offset: usize::try_from(offset).unwrap_or(0),
        });
        raw.push((outer, name, number));
        let net = to_usize(rd_i32(b, p + 44)?)?;
        p += 48 + 4 * net + 20;
    }
    let text = |i: i32| {
        usize::try_from(i)
            .ok()
            .and_then(|i| names.get(i))
            .cloned()
            .unwrap_or_default()
    };
    let mut paths = HashMap::with_capacity(raw.len());
    let mut by_path = HashMap::with_capacity(raw.len());
    for start in 1..=raw.len() as i32 {
        let mut parts = Vec::new();
        let mut cur = start;
        while cur != 0 && parts.len() < 64 {
            if cur > 0 {
                let Some(&(outer, name, number)) = raw.get((cur - 1) as usize) else {
                    break;
                };
                parts.push(if number > 0 {
                    format!("{}_{}", text(name), number - 1)
                } else {
                    text(name)
                });
                cur = outer;
            } else {
                let Some(imp) = imports.get((-cur - 1) as usize) else {
                    break;
                };
                parts.push(text(imp.name));
                cur = imp.outer;
            }
        }
        parts.reverse();
        let path = parts.join(".");
        by_path.insert(path.to_lowercase(), start);
        paths.insert(start, path);
    }
    Ok(Tables {
        names,
        exports,
        by_path,
        paths,
    })
}

impl Tables {
    fn index(&self, path: &str) -> Option<i32> {
        self.by_path.get(&path.to_lowercase()).copied()
    }

    fn name(&self, i: i32) -> &str {
        usize::try_from(i)
            .ok()
            .and_then(|i| self.names.get(i))
            .map_or("", String::as_str)
    }

    fn name_index(&self, text: &str) -> AppResult<i32> {
        self.names
            .iter()
            .position(|n| n == text)
            .map(|i| i as i32)
            .ok_or_else(|| bad(format!("name '{text}' missing from the package")))
    }
}

/// One tagged property of an export.
struct Prop {
    name: String,
    ty: String,
    /// Position of the size field.
    size_pos: usize,
    /// Value bytes.
    val: usize,
    len: usize,
}

/// Tagged properties from `p` up to their `None` terminator; returns them
/// and the position after the terminator.
fn props(d: &[u8], mut p: usize, end: usize, t: &Tables) -> AppResult<(Vec<Prop>, usize)> {
    let mut out = Vec::new();
    loop {
        if p + 8 > end {
            return Err(bad("unterminated property list"));
        }
        let name = t.name(rd_i32(d, p)?).to_string();
        p += 8;
        if name == "None" {
            return Ok((out, p));
        }
        let ty = t.name(rd_i32(d, p)?).to_string();
        let size_pos = p + 8;
        let size = to_usize(rd_i32(d, size_pos)?)?;
        p += 16;
        if ty == "StructProperty" || ty == "ByteProperty" {
            p += 8;
        }
        let len = if ty == "BoolProperty" { 1 } else { size };
        if ty.is_empty() || p + len > end {
            return Err(bad("unreadable property"));
        }
        out.push(Prop {
            name,
            ty,
            size_pos,
            val: p,
            len,
        });
        p += len;
    }
}

fn fstring(d: &[u8], pos: usize) -> AppResult<String> {
    let len = rd_i32(d, pos)?;
    let text = if len >= 0 {
        let n = to_usize(len)?;
        let raw = d
            .get(pos + 4..pos + 4 + n)
            .ok_or_else(|| bad("truncated string"))?;
        raw.iter().map(|&c| c as char).collect()
    } else {
        let n = to_usize(-len)? * 2;
        let raw = d
            .get(pos + 4..pos + 4 + n)
            .ok_or_else(|| bad("truncated string"))?;
        let units: Vec<u16> = raw
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    };
    Ok(text.trim_end_matches('\0').to_string())
}

/// The inner array (`Links` / `LinkedVariables`) of the link named `desc`
/// in `array` (`OutputLinks` / `VariableLinks`), with its outer array.
fn link_array<'a>(
    d: &[u8],
    top: &'a [Prop],
    array: &str,
    desc: &str,
    inner: &str,
    t: &Tables,
) -> AppResult<(&'a Prop, Prop)> {
    let arr = top
        .iter()
        .find(|p| p.name == array && p.ty == "ArrayProperty")
        .ok_or_else(|| bad(format!("{array} missing")))?;
    let count = to_usize(rd_i32(d, arr.val)?)?;
    let end = arr.val + arr.len;
    let mut p = arr.val + 4;
    for _ in 0..count {
        let (el, next) = props(d, p, end, t)?;
        let matches = el
            .iter()
            .find(|e| e.name == "LinkDesc" && e.ty == "StrProperty")
            .map(|e| fstring(d, e.val))
            .transpose()?
            .is_some_and(|s| s == desc);
        if matches {
            let found = el
                .into_iter()
                .find(|e| e.name == inner && e.ty == "ArrayProperty")
                .ok_or_else(|| bad(format!("{inner} missing in link '{desc}'")))?;
            return Ok((arr, found));
        }
        p = next;
    }
    Err(bad(format!("no link '{desc}' in {array}")))
}

/// Applies one edit to an export's data. Returns `Ok(None)` when the
/// current links are not the edit's `from` (patch does not apply).
fn apply_edit(d: &[u8], edit: &Edit, t: &Tables) -> AppResult<Option<Vec<u8>>> {
    let (top, end) = props(d, 4, d.len(), t)?;
    let (outputs, link, from, to) = match edit {
        Edit::SetOutput { link, from, to, .. } => (true, link, from, to),
        Edit::SetVariables { link, from, to, .. } => (false, link, from, to),
        Edit::SetObject { from, to, .. } => return set_object(d, &top, end, from, to, t),
    };
    let (array, inner) = if outputs {
        ("OutputLinks", "Links")
    } else {
        ("VariableLinks", "LinkedVariables")
    };
    let (outer, arr) = link_array(d, &top, array, link, inner, t)?;
    let count = to_usize(rd_i32(d, arr.val)?)?;
    let resolve = |path: &str| {
        t.index(path)
            .ok_or_else(|| bad(format!("object '{path}' missing")))
    };
    let mut current = Vec::with_capacity(count);
    let mut value = (to.len() as i32).to_le_bytes().to_vec();
    if !outputs {
        for k in 0..count {
            let idx = rd_i32(d, arr.val + 4 + 4 * k)?;
            current.push(t.paths.get(&idx).cloned().unwrap_or_default());
        }
        for path in to {
            value.extend_from_slice(&resolve(path)?.to_le_bytes());
        }
    } else {
        let mut p = arr.val + 4;
        for _ in 0..count {
            let (el, next) = props(d, p, arr.val + arr.len, t)?;
            let get = |n: &str| {
                el.iter()
                    .find(|e| e.name == n)
                    .map(|e| rd_i32(d, e.val))
                    .transpose()
            };
            let op = get("LinkedOp")?.unwrap_or(0);
            let input = get("InputLinkIdx")?.unwrap_or(0);
            current.push(format!(
                "{}#{input}",
                t.paths.get(&op).cloned().unwrap_or_default()
            ));
            p = next;
        }
        let (linked_op, object, input_idx, int, none) = (
            t.name_index("LinkedOp")?,
            t.name_index("ObjectProperty")?,
            t.name_index("InputLinkIdx")?,
            t.name_index("IntProperty")?,
            t.name_index("None")?,
        );
        for target in to {
            let (path, input) = target
                .split_once('#')
                .ok_or_else(|| bad(format!("output target '{target}' needs #input")))?;
            let input: i32 = input
                .parse()
                .map_err(|_| bad(format!("bad input index in '{target}'")))?;
            for (name, ty, v) in [(linked_op, object, resolve(path)?), (input_idx, int, input)] {
                for x in [name, 0, ty, 0, 4, 0, v] {
                    value.extend_from_slice(&x.to_le_bytes());
                }
            }
            value.extend_from_slice(&none.to_le_bytes());
            value.extend_from_slice(&0i32.to_le_bytes());
        }
    }
    let same = current.len() == from.len()
        && current
            .iter()
            .zip(from)
            .all(|(c, f)| c.eq_ignore_ascii_case(f));
    if !same {
        return Ok(None);
    }
    let delta = value.len() as i64 - arr.len as i64;
    let mut out = Vec::with_capacity(d.len() + value.len());
    out.extend_from_slice(&d[..arr.val]);
    out.extend_from_slice(&value);
    out.extend_from_slice(&d[arr.val + arr.len..]);
    // Both size fields sit before the spliced bytes.
    for pos in [arr.size_pos, outer.size_pos] {
        let v = i64::from(rd_i32(&out, pos)?) + delta;
        wr_i32(
            &mut out,
            pos,
            i32::try_from(v).map_err(|_| bad("property too large"))?,
        );
    }
    Ok(Some(out))
}

/// `ObjValue` of a `SeqVar_Object`: replaced in place, or inserted before
/// the property terminator (`end` is the position after it) when unset.
fn set_object(
    d: &[u8],
    top: &[Prop],
    end: usize,
    from: &str,
    to: &str,
    t: &Tables,
) -> AppResult<Option<Vec<u8>>> {
    let current = top
        .iter()
        .find(|p| p.name == "ObjValue" && p.ty == "ObjectProperty");
    let held = match current {
        Some(p) => t.paths.get(&rd_i32(d, p.val)?).cloned().unwrap_or_default(),
        None => String::new(),
    };
    if !held.eq_ignore_ascii_case(from) {
        return Ok(None);
    }
    let target = t
        .index(to)
        .ok_or_else(|| bad(format!("object '{to}' missing")))?;
    let mut out = d.to_vec();
    match current {
        Some(p) => wr_i32(&mut out, p.val, target),
        None => {
            let mut tag = Vec::with_capacity(28);
            for x in [
                t.name_index("ObjValue")?,
                0,
                t.name_index("ObjectProperty")?,
                0,
                4,
                0,
                target,
            ] {
                tag.extend_from_slice(&x.to_le_bytes());
            }
            let at = end - 8;
            out.splice(at..at, tag);
        }
    }
    Ok(Some(out))
}

/// Ids of the patches that can apply, judged from the header (export
/// paths); [`apply`] also checks every `from` state.
pub fn candidates<'a>(header: &[u8], patches: &'a [Patch]) -> AppResult<Vec<&'a Patch>> {
    if patches.is_empty() {
        return Ok(Vec::new());
    }
    let s = summary(header)?;
    let t = tables(header, &s)?;
    Ok(patches
        .iter()
        .filter(|p| {
            p.edits
                .iter()
                .all(|e| e.paths().iter().all(|path| t.index(path).is_some()))
        })
        .collect())
}

/// Applies every patch whose `from` states all match. Returns the new
/// package (unchanged if nothing applied) and the applied patches.
pub fn apply<'a>(b: &[u8], patches: &'a [Patch]) -> AppResult<(Vec<u8>, Vec<&'a Patch>)> {
    let candidates = candidates(b, patches)?;
    if candidates.is_empty() {
        return Ok((b.to_vec(), Vec::new()));
    }
    let s = summary(b)?;
    let t = tables(b, &s)?;
    let header_end = to_usize(rd_i32(b, 8)?)?;
    // New data per edited export (1-based index), built patch by patch.
    let mut edited: BTreeMap<i32, Vec<u8>> = BTreeMap::new();
    let mut applied = Vec::new();
    for patch in candidates {
        let mut trial = edited.clone();
        let mut ok = true;
        for edit in &patch.edits {
            let Some(idx) = t.index(edit.export()) else {
                ok = false;
                break;
            };
            let e = &t.exports[(idx - 1) as usize];
            if e.offset < header_end || e.offset + e.size > b.len() {
                return Err(bad("export data outside the package body"));
            }
            let data = trial
                .get(&idx)
                .cloned()
                .unwrap_or_else(|| b[e.offset..e.offset + e.size].to_vec());
            match apply_edit(&data, edit, &t)? {
                Some(new) => {
                    trial.insert(idx, new);
                }
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            edited = trial;
            applied.push(patch);
        } else {
            tracing::info!(patch = %patch.id, "kismet patch does not match this map, skipped");
        }
    }
    if applied.is_empty() {
        return Ok((b.to_vec(), Vec::new()));
    }
    Ok((rebuild(b, &s, &t, &edited)?, applied))
}

/// Writes the package with the edited exports' new data, shifting every
/// absolute offset that follows them.
fn rebuild(
    b: &[u8],
    s: &Summary,
    t: &Tables,
    edited: &BTreeMap<i32, Vec<u8>>,
) -> AppResult<Vec<u8>> {
    // (old start, old end, delta) sorted by position.
    let mut spans: Vec<(usize, usize, i64, i32)> = edited
        .iter()
        .map(|(&idx, data)| {
            let e = &t.exports[(idx - 1) as usize];
            (
                e.offset,
                e.offset + e.size,
                data.len() as i64 - e.size as i64,
                idx,
            )
        })
        .collect();
    spans.sort_unstable();
    if spans.windows(2).any(|w| w[0].1 > w[1].0) {
        return Err(bad("overlapping export data"));
    }
    let shift = |v: usize| -> usize {
        let d: i64 = spans.iter().filter(|sp| sp.1 <= v).map(|sp| sp.2).sum();
        (v as i64 + d) as usize
    };

    let mut out =
        Vec::with_capacity((b.len() as i64 + spans.iter().map(|s| s.2).sum::<i64>()) as usize);
    let mut cursor = 0;
    for &(start, end, _, idx) in &spans {
        out.extend_from_slice(&b[cursor..start]);
        out.extend_from_slice(&edited[&idx]);
        cursor = end;
    }
    out.extend_from_slice(&b[cursor..]);
    let first = spans[0].0;

    // Export table (in the header, before any export data).
    for (i, e) in t.exports.iter().enumerate() {
        let idx = i as i32 + 1;
        if let Some(data) = edited.get(&idx) {
            wr_i32(&mut out, e.entry + 32, data.len() as i32);
        }
        if e.size == 0 || e.offset < first {
            continue;
        }
        let new_off = shift(e.offset);
        wr_i32(&mut out, e.entry + 36, new_off as i32);
        if edited.contains_key(&idx) || new_off == e.offset {
            continue;
        }
        // Inline bulk data stores its own absolute offset (see `repair`).
        let moved = new_off - e.offset;
        let end = (new_off + e.size).min(out.len());
        let mut q = new_off;
        while q + 16 <= end {
            let size_on_disk = rd_i32(&out, q + 8)?;
            let offset_in_file = rd_i32(&out, q + 12)?;
            if usize::try_from(offset_in_file).ok() == Some(q - moved + 16)
                && size_on_disk >= 0
                && (size_on_disk as usize) <= end - (q + 16)
            {
                wr_i32(&mut out, q + 12, (q + 16) as i32);
                q += 16 + size_on_disk as usize;
                continue;
            }
            q += 1;
        }
    }

    // Summary offsets that may point past the edited data.
    for pos in [s.depends, s.import_export_guids, s.thumbnails] {
        let v = rd_i32(&out, pos)?;
        if v > 0 && to_usize(v)? >= first {
            wr_i32(&mut out, pos, shift(to_usize(v)?) as i32);
        }
    }
    // Thumbnail table: (class FString, path FString, file offset).
    let thumbs = rd_i32(&out, s.thumbnails)?;
    if thumbs > 0 {
        let mut q = to_usize(thumbs)?;
        let n = to_usize(rd_i32(&out, q)?)?;
        q += 4;
        for _ in 0..n {
            for _ in 0..2 {
                let l = rd_i32(&out, q)?;
                q += 4 + if l >= 0 {
                    to_usize(l)?
                } else {
                    to_usize(-l)? * 2
                };
            }
            let v = rd_i32(&out, q)?;
            if v > 0 && to_usize(v)? >= first {
                wr_i32(&mut out, q, shift(to_usize(v)?) as i32);
            }
            q += 4;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 17] = [
        "None",
        "ArrayProperty",
        "StrProperty",
        "ObjectProperty",
        "IntProperty",
        "OutputLinks",
        "VariableLinks",
        "Links",
        "LinkedVariables",
        "LinkDesc",
        "LinkedOp",
        "InputLinkIdx",
        "OpA",
        "OpB",
        "Var",
        "Data",
        "ObjValue",
    ];

    fn n(name: &str) -> i32 {
        NAMES.iter().position(|x| *x == name).unwrap() as i32
    }

    fn i(v: i32) -> Vec<u8> {
        v.to_le_bytes().to_vec()
    }

    fn fstring(s: &str) -> Vec<u8> {
        let mut v = i(s.len() as i32 + 1);
        v.extend_from_slice(s.as_bytes());
        v.push(0);
        v
    }

    fn prop(name: &str, ty: &str, value: Vec<u8>) -> Vec<u8> {
        let mut v = Vec::new();
        for x in [n(name), 0, n(ty), 0, value.len() as i32, 0] {
            v.extend(i(x));
        }
        v.extend(value);
        v
    }

    fn none() -> Vec<u8> {
        [i(n("None")), i(0)].concat()
    }

    /// Kismet op: one output "Out" (links), one variable link "Target".
    fn op(links: &[(i32, i32)], vars: &[i32]) -> Vec<u8> {
        let mut inner = i(links.len() as i32);
        for &(target, input) in links {
            inner.extend(prop("LinkedOp", "ObjectProperty", i(target)));
            inner.extend(prop("InputLinkIdx", "IntProperty", i(input)));
            inner.extend(none());
        }
        let out_el = [
            prop("Links", "ArrayProperty", inner),
            prop("LinkDesc", "StrProperty", fstring("Out")),
            none(),
        ]
        .concat();
        let mut var_inner = i(vars.len() as i32);
        for &v in vars {
            var_inner.extend(i(v));
        }
        let var_el = [
            prop("LinkedVariables", "ArrayProperty", var_inner),
            prop("LinkDesc", "StrProperty", fstring("Target")),
            none(),
        ]
        .concat();
        [
            i(0), // NetIndex
            prop("OutputLinks", "ArrayProperty", [i(1), out_el].concat()),
            prop("VariableLinks", "ArrayProperty", [i(1), var_el].concat()),
            none(),
        ]
        .concat()
    }

    /// UDK package: exports OpA (1), OpB (2), Var (3), Var_1 (4), Data (5,
    /// inline bulk block after the ops).
    fn package() -> Vec<u8> {
        let mut b = Vec::new();
        b.extend(0x9E2A_83C1u32.to_le_bytes());
        b.extend(867u16.to_le_bytes());
        b.extend(0u16.to_le_bytes());
        b.extend(i(0)); // total header (patched)
        b.extend(fstring("None"));
        b.extend(i(0)); // flags
        let counts = b.len();
        b.extend([0u8; 24]);
        b.extend(i(0)); // depends
        b.extend([0u8; 12]);
        b.extend(i(0)); // thumbnails
        b.extend([0u8; 16]);
        b.extend(i(1));
        b.extend([0u8; 12]);
        b.extend([0u8; 16]); // engine/cooker, compression, chunks
        let name_off = b.len();
        for name in NAMES {
            b.extend(fstring(name));
            b.extend([0, 0, 0, 0, 0x10, 0, 0x07, 0]);
        }
        let imp_off = b.len();
        b.extend([0u8; 28]); // one import (the summary expects names < imports < exports)
        let exp_off = b.len();
        let entries: [(i32, i32); 5] = [
            (n("OpA"), 0),
            (n("OpB"), 0),
            (n("Var"), 0),
            (n("Var"), 2),
            (n("Data"), 0),
        ];
        b.extend(vec![0u8; 68 * entries.len()]);
        let total = b.len();
        let var = [i(0), none()].concat();
        let mut datas = vec![op(&[], &[3]), op(&[], &[]), var.clone(), var];
        let data_pos = total + datas.iter().map(Vec::len).sum::<usize>();
        let mut bulk = vec![0xAA; 3];
        let hdr = data_pos + bulk.len();
        bulk.extend([i(0), i(4), i(4), i((hdr + 16) as i32)].concat());
        bulk.extend([1, 2, 3, 4]);
        datas.push(bulk);
        let mut pos = total;
        for (k, (name, number)) in entries.iter().enumerate() {
            let e = exp_off + 68 * k;
            wr_i32(&mut b, e + 12, *name);
            wr_i32(&mut b, e + 16, *number);
            wr_i32(&mut b, e + 32, datas[k].len() as i32);
            wr_i32(&mut b, e + 36, pos as i32);
            pos += datas[k].len();
        }
        for d in datas {
            b.extend(d);
        }
        wr_i32(&mut b, 8, total as i32);
        for (k, v) in [NAMES.len(), name_off, entries.len(), exp_off, 1, imp_off]
            .iter()
            .enumerate()
        {
            wr_i32(&mut b, counts + 4 * k, *v as i32);
        }
        b
    }

    fn links(b: &[u8], path: &str, array: &str, desc: &str, inner: &str) -> Vec<i32> {
        let s = summary(b).unwrap();
        let t = tables(b, &s).unwrap();
        let e = &t.exports[(t.index(path).unwrap() - 1) as usize];
        let d = &b[e.offset..e.offset + e.size];
        let (top, _) = props(d, 4, d.len(), &t).unwrap();
        let (_, arr) = link_array(d, &top, array, desc, inner, &t).unwrap();
        let count = rd_i32(d, arr.val).unwrap() as usize;
        if inner == "LinkedVariables" {
            (0..count)
                .map(|k| rd_i32(d, arr.val + 4 + 4 * k).unwrap())
                .collect()
        } else {
            let mut p = arr.val + 4;
            let mut out = Vec::new();
            for _ in 0..count {
                let (el, next) = props(d, p, arr.val + arr.len, &t).unwrap();
                out.push(rd_i32(d, el[0].val).unwrap());
                out.push(rd_i32(d, el[1].val).unwrap());
                p = next;
            }
            out
        }
    }

    fn patch(from_out: &[&str], from_var: &[&str]) -> Patch {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        Patch {
            id: "Test".into(),
            label: "test".into(),
            edits: vec![
                Edit::SetOutput {
                    export: "OpA".into(),
                    link: "Out".into(),
                    from: s(from_out),
                    to: s(&["OpB#1", "OpB#0"]),
                },
                Edit::SetVariables {
                    export: "OpA".into(),
                    link: "Target".into(),
                    from: s(from_var),
                    to: s(&["Var_1"]),
                },
            ],
        }
    }

    #[test]
    fn rewires_links_and_shifts_following_data() {
        let original = package();
        let patches = [patch(&[], &["Var"])];
        let (out, applied) = apply(&original, &patches).unwrap();
        assert_eq!(applied.len(), 1);
        assert_eq!(
            links(&out, "OpA", "OutputLinks", "Out", "Links"),
            vec![2, 1, 2, 0]
        );
        assert_eq!(
            links(&out, "OpA", "VariableLinks", "Target", "LinkedVariables"),
            vec![4]
        );
        // OpB untouched, Data moved with its bulk block still self-pointing.
        assert!(links(&out, "OpB", "OutputLinks", "Out", "Links").is_empty());
        let s = summary(&out).unwrap();
        let t = tables(&out, &s).unwrap();
        let data = &t.exports[4];
        let d = &out[data.offset..data.offset + data.size];
        assert_eq!(&d[..3], &[0xAA; 3]);
        assert_eq!(rd_i32(d, 3 + 12).unwrap() as usize, data.offset + 3 + 16);
        assert_eq!(&d[19..23], &[1, 2, 3, 4]);
        assert_eq!(data.offset + data.size, out.len());
        // Deterministic, and a second pass finds nothing in its `from` state.
        assert_eq!(apply(&original, &patches).unwrap().0, out);
        assert!(apply(&out, &patches).unwrap().1.is_empty());
    }

    #[test]
    fn skips_patches_whose_from_state_differs() {
        let original = package();
        let patches = [patch(&[], &["OpB"])];
        let (out, applied) = apply(&original, &patches).unwrap();
        assert!(applied.is_empty());
        assert_eq!(out, original);
    }

    #[test]
    fn candidates_need_every_object() {
        let original = package();
        let mut p = patch(&[], &["Var"]);
        assert_eq!(
            candidates(&original, std::slice::from_ref(&p))
                .unwrap()
                .len(),
            1
        );
        if let Edit::SetVariables { to, .. } = &mut p.edits[1] {
            to[0] = "Missing".into();
        }
        assert!(candidates(&original, &[p]).unwrap().is_empty());
    }

    fn held_object(b: &[u8], path: &str) -> Option<i32> {
        let s = summary(b).unwrap();
        let t = tables(b, &s).unwrap();
        let e = &t.exports[(t.index(path).unwrap() - 1) as usize];
        let d = &b[e.offset..e.offset + e.size];
        let (top, _) = props(d, 4, d.len(), &t).unwrap();
        top.iter()
            .find(|p| p.name == "ObjValue")
            .map(|p| rd_i32(d, p.val).unwrap())
    }

    #[test]
    fn sets_an_object_variable() {
        let original = package();
        let set = |from: &str, to: &str| Patch {
            id: "Obj".into(),
            label: "obj".into(),
            edits: vec![Edit::SetObject {
                export: "Var".into(),
                from: from.into(),
                to: to.into(),
            }],
        };
        let first = [set("", "OpB")];
        let (once, applied) = apply(&original, &first).unwrap();
        assert_eq!(applied.len(), 1);
        assert_eq!(held_object(&once, "Var"), Some(2));
        assert_eq!(held_object(&once, "Var_1"), None);
        // Replaced in place the second time; a wrong `from` changes nothing.
        let second = [set("OpB", "OpA")];
        let (twice, applied) = apply(&once, &second).unwrap();
        assert_eq!(applied.len(), 1);
        assert_eq!(held_object(&twice, "Var"), Some(1));
        assert_eq!(twice.len(), once.len());
        assert!(apply(&once, &[set("", "OpA")]).unwrap().1.is_empty());
        // Following data still self-pointing.
        let s = summary(&once).unwrap();
        let t = tables(&once, &s).unwrap();
        let data = &t.exports[4];
        let d = &once[data.offset..data.offset + data.size];
        assert_eq!(rd_i32(d, 3 + 12).unwrap() as usize, data.offset + 3 + 16);
    }

    #[test]
    fn bundled_patches_are_well_formed() {
        for m in super::super::repair::mappings() {
            for p in &m.kismet {
                assert!(!p.id.contains('.') && !p.label.contains('.'), "{}", p.id);
                for e in &p.edits {
                    if let Edit::SetOutput { from, to, .. } = e {
                        assert!(from.iter().chain(to).all(|x| x.contains('#')));
                    }
                }
            }
        }
    }
}
