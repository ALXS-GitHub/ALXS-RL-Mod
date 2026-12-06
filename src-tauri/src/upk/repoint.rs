//! Import re-pointing — makes a cooked package reference other objects than
//! the ones it was cooked against (e.g. an Octane decal pointed at the
//! Venom's body textures, see `docs_rl/cross_body_decals.md`).
//!
//! An import is identified by its full path (`Body_Octane_Textures.Pepe_Body_D`)
//! and moved to another full path (`Body_Venom_Textures.Venom_Body00_D`):
//! its object-name field is pointed at a name entry holding the new leaf
//! name, and its outer at the import whose (new) path is the parent. Every
//! reference to the import (body properties, other imports) follows, since
//! they hold the import's index, which never changes. The file size never
//! changes:
//!
//! - an existing entry with the same text is reused;
//! - otherwise the new text is written into a free entry: one that no
//!   remaining header field references (typically the old names of the
//!   re-pointed imports) and the body does not use, best fit first, longest
//!   names placed first;
//! - when no free entry is long enough, *spare* exports (local objects whose
//!   names nothing looks up, such as a decal's own textures) are renamed
//!   `<Class>_<n>` — the class name entry plus an instance number, like the
//!   names UE3 gives unnamed objects — which frees their entries.

use std::collections::HashSet;

use crate::upk::error::{UpkError, UpkResult};
use crate::upk::names::{self, NameTable};
use crate::upk::package::{Body, Package};
use crate::upk::props;
use crate::upk::reader::read_i32;
use crate::upk::tables;

/// Moves the import at `from` (full dotted path) to `to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRepoint {
    pub from: String,
    pub to: String,
}

impl ImportRepoint {
    pub fn new(from: impl Into<String>, to: impl Into<String>) -> Self {
        Self {
            from: from.into(),
            to: to.into(),
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RepointReport {
    /// `(from, to)` of every moved import.
    pub moved: Vec<(String, String)>,
    /// Spare exports renamed to free name slots: `(old name, new name)`.
    pub renamed_exports: Vec<(String, String)>,
}

/// Splits a UE3 name into its base and instance number the way `FName`
/// does: `Foo_12` → (`Foo`, 13); no number → 0. A suffix with a leading
/// zero (`_01`) is part of the base.
pub fn split_fname(text: &str) -> (&str, i32) {
    if let Some((base, digits)) = text.rsplit_once('_') {
        let canonical = !digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
            && (digits == "0" || !digits.starts_with('0'));
        if canonical && !base.is_empty() {
            if let Some(n) = digits.parse::<i32>().ok().and_then(|n| n.checked_add(1)) {
                return (base, n);
            }
        }
    }
    (text, 0)
}

/// Text of an FName (`base` + instance number).
pub fn fname_text(base: &str, number: i32) -> String {
    if number > 0 {
        format!("{base}_{}", number - 1)
    } else {
        base.to_string()
    }
}

/// Header layout the pure step works on: entry offsets inside the decrypted
/// region (see [`tables::entry_offsets`]).
pub struct Layout<'a> {
    pub name_count: usize,
    pub imports: &'a [usize],
    pub exports: &'a [usize],
}

const IMP_OUTER: usize = 16;
const IMP_NAME: usize = 20;
const EXP_CLASS: usize = 0;
const EXP_OUTER: usize = 8;
const EXP_NAME: usize = 12;

#[derive(Debug, Clone, Copy)]
struct Obj {
    name: i32,
    number: i32,
    outer: i32,
}

fn read_obj(plain: &[u8], at: usize, outer: usize, name: usize) -> UpkResult<Obj> {
    let field = |o: usize| read_i32(plain, at + o).ok_or(UpkError::Truncated("object table"));
    Ok(Obj {
        name: field(name)?,
        number: field(name + 4)?,
        outer: field(outer)?,
    })
}

fn put(plain: &mut [u8], at: usize, value: i32) {
    plain[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

struct State {
    table: NameTable,
    imports: Vec<Obj>,
    exports: Vec<Obj>,
}

impl State {
    fn label(&self, o: &Obj) -> String {
        fname_text(self.table.get(o.name), o.number)
    }

    /// Full path of an object index (< 0 import, > 0 export).
    fn path(&self, mut index: i32) -> String {
        let mut parts = Vec::new();
        for _ in 0..64 {
            let obj = match index {
                0 => break,
                i if i < 0 => self.imports.get((-i - 1) as usize),
                i => self.exports.get((i - 1) as usize),
            };
            let Some(obj) = obj else { break };
            parts.push(self.label(obj));
            index = obj.outer;
        }
        parts.reverse();
        parts.join(".")
    }

    fn import_at_path(&self, path: &str, skip: Option<usize>) -> Vec<usize> {
        (0..self.imports.len())
            .filter(|&i| Some(i) != skip)
            .filter(|&i| self.path(-(i as i32) - 1).eq_ignore_ascii_case(path))
            .collect()
    }

    /// Whether `ancestor` (import index) is `index` or one of its outers.
    fn has_ancestor(&self, index: usize, ancestor: usize) -> bool {
        let mut cur = -(index as i32) - 1;
        for _ in 0..64 {
            if cur == -(ancestor as i32) - 1 {
                return true;
            }
            cur = match cur {
                i if i < 0 => match self.imports.get((-i - 1) as usize) {
                    Some(o) => o.outer,
                    None => return false,
                },
                i if i > 0 => match self.exports.get((i - 1) as usize) {
                    Some(o) => o.outer,
                    None => return false,
                },
                _ => return false,
            };
        }
        false
    }
}

/// Name-index fields of the import / export tables, with whether each one
/// is an import object name (`Some(import)`), an export object name, or
/// another field.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Field {
    ImportName(usize),
    ExportName(usize),
    Other,
}

fn name_fields(layout: &Layout<'_>) -> Vec<(usize, Field)> {
    let mut out = Vec::new();
    for (i, &at) in layout.imports.iter().enumerate() {
        out.push((at, Field::Other));
        out.push((at + 8, Field::Other));
        out.push((at + IMP_NAME, Field::ImportName(i)));
    }
    for (i, &at) in layout.exports.iter().enumerate() {
        out.push((at + EXP_NAME, Field::ExportName(i)));
    }
    out
}

/// How the package body uses a name entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Usage {
    Unused,
    /// The raw scan found `(index, 0)` somewhere: maybe an FName, maybe two
    /// plain integers (frequent for small indices). Only names this
    /// operation releases (object names) are recycled from this tier.
    Possible,
    /// Seen in a tagged property (name, type, struct, name value): never
    /// recycled.
    Tagged,
}

/// Pure step on a decrypted header region. `body_uses(index)` says how the
/// package body uses a name. On error the region may be partly modified:
/// discard it.
pub fn apply(
    plain: &mut [u8],
    layout: &Layout<'_>,
    rules: &[ImportRepoint],
    spare_exports: &[&str],
    body_uses: impl Fn(usize) -> Usage,
) -> UpkResult<RepointReport> {
    let table = NameTable::parse(plain, layout.name_count);
    if table.entries.len() != layout.name_count {
        return Err(UpkError::Format("name table does not parse".into()));
    }
    let imports = layout
        .imports
        .iter()
        .map(|&at| read_obj(plain, at, IMP_OUTER, IMP_NAME))
        .collect::<UpkResult<Vec<_>>>()?;
    let exports = layout
        .exports
        .iter()
        .map(|&at| read_obj(plain, at, EXP_OUTER, EXP_NAME))
        .collect::<UpkResult<Vec<_>>>()?;
    let mut st = State {
        table,
        imports,
        exports,
    };
    let mut report = RepointReport::default();

    // 1. Which import each rule moves (paths before any change).
    let mut moved: Vec<usize> = Vec::with_capacity(rules.len());
    for rule in rules {
        if rule.to.split('.').any(str::is_empty) {
            return Err(UpkError::Format(format!("bad import path {:?}", rule.to)));
        }
        let found = st.import_at_path(&rule.from, None);
        let index = match found[..] {
            [i] => i,
            [] => return Err(UpkError::NameNotFound(format!("import {}", rule.from))),
            _ => {
                return Err(UpkError::Format(format!(
                    "{} imports at {}",
                    found.len(),
                    rule.from
                )))
            }
        };
        if moved.contains(&index) {
            return Err(UpkError::Format(format!(
                "import {} moved twice",
                rule.from
            )));
        }
        moved.push(index);
    }

    // 2. Name entries for the new leaf names.
    let fields = name_fields(layout);
    // Fields that keep their current value (the moved imports' names are
    // rewritten, spare exports' names once renamed).
    let mut released: HashSet<Field> = moved.iter().map(|&i| Field::ImportName(i)).collect();
    let in_use = |released: &HashSet<Field>, plain: &[u8]| -> HashSet<usize> {
        fields
            .iter()
            .filter(|(_, f)| !released.contains(f))
            .filter_map(|&(at, _)| read_i32(plain, at))
            .filter_map(|v| usize::try_from(v).ok())
            .collect()
    };
    let leaves: Vec<(String, i32)> = rules
        .iter()
        .map(|r| {
            let leaf = r.to.rsplit('.').next().unwrap_or(&r.to);
            let (base, number) = split_fname(leaf);
            (base.to_string(), number)
        })
        .collect();
    let mut assigned: Vec<(String, usize)> = Vec::new();
    let mut reserved: HashSet<usize> = HashSet::new();
    for (base, _) in &leaves {
        if assigned.iter().any(|(b, _)| b == base) {
            continue;
        }
        let existing = st
            .table
            .find(base)
            .or_else(|| st.table.find_ci(base))
            .filter(|e| !e.wide);
        if let Some(e) = existing {
            reserved.insert(e.index);
            assigned.push((base.clone(), e.index));
        }
    }
    let mut needs: Vec<&String> = leaves
        .iter()
        .map(|(b, _)| b)
        .filter(|b| !assigned.iter().any(|(a, _)| a == *b))
        .collect();
    needs.sort_by_key(|b| std::cmp::Reverse(b.len()));
    needs.dedup();
    // Old names of the moved imports / renamed spares: object names, which
    // the body has no reason to hold as FNames (see `Usage::Possible`).
    let mut released_names: HashSet<usize> = moved
        .iter()
        .filter_map(|&i| usize::try_from(st.imports[i].name).ok())
        .collect();
    let mut spares = spare_exports.iter();
    let mut class_numbers: Vec<(i32, i32)> = Vec::new();
    for base in needs {
        let needed = base.len() + 1;
        loop {
            let used = in_use(&released, plain);
            let pick = |relaxed: bool| {
                st.table
                    .entries
                    .iter()
                    .filter(|e| !e.wide && e.slot_len >= needed)
                    .filter(|e| !used.contains(&e.index) && !reserved.contains(&e.index))
                    .filter(|e| match body_uses(e.index) {
                        Usage::Unused => true,
                        Usage::Possible => relaxed && released_names.contains(&e.index),
                        Usage::Tagged => false,
                    })
                    .min_by_key(|e| (e.slot_len, e.index))
                    .map(|e| e.index)
            };
            let spare = || {
                spares.clone().position(|s| {
                    st.exports.iter().enumerate().any(|(i, e)| {
                        st.label(e).eq_ignore_ascii_case(s)
                            && !released.contains(&Field::ExportName(i))
                            && body_uses(e.name as usize) != Usage::Tagged
                    })
                })
            };
            // Free slots first, then spare exports, then released names the
            // raw body scan flags (small indices collide with plain ints).
            let (index, spare_at) = match pick(false) {
                Some(i) => (Some(i), None),
                None => match spare() {
                    Some(k) => (None, Some(k)),
                    None => (pick(true), None),
                },
            };
            if let Some(index) = index {
                let entry = st.table.entries[index].clone();
                names::write_slot(plain, &entry, base);
                reserved.insert(index);
                assigned.push((base.clone(), index));
                break;
            }
            let Some(spare) = spare_at.and_then(|k| spares.nth(k)) else {
                return Err(UpkError::NoFit {
                    target: base.clone(),
                    needed,
                    largest: st
                        .table
                        .entries
                        .iter()
                        .filter(|e| !used.contains(&e.index) && !reserved.contains(&e.index))
                        .filter(|e| body_uses(e.index) != Usage::Tagged)
                        .map(|e| e.slot_len)
                        .max()
                        .unwrap_or(0),
                });
            };
            for i in 0..st.exports.len() {
                let e = st.exports[i];
                if !st.label(&e).eq_ignore_ascii_case(spare)
                    || released.contains(&Field::ExportName(i))
                {
                    continue;
                }
                let at = layout.exports[i];
                let class = read_i32(plain, at + EXP_CLASS).unwrap_or(0);
                let Some(class_name) = (class < 0)
                    .then(|| st.imports.get((-class - 1) as usize))
                    .flatten()
                    .filter(|c| c.number == 0)
                    .map(|c| c.name)
                else {
                    continue;
                };
                // Next instance number free under this outer.
                let mut number = class_numbers
                    .iter()
                    .find(|(n, _)| *n == class_name)
                    .map_or(1, |(_, k)| *k);
                while st
                    .exports
                    .iter()
                    .any(|o| o.outer == e.outer && o.name == class_name && o.number == number)
                {
                    number += 1;
                }
                class_numbers.retain(|(n, _)| *n != class_name);
                class_numbers.push((class_name, number + 1));
                put(plain, at + EXP_NAME, class_name);
                put(plain, at + EXP_NAME + 4, number);
                let old = st.label(&e);
                if let Ok(n) = usize::try_from(e.name) {
                    released_names.insert(n);
                }
                st.exports[i].name = class_name;
                st.exports[i].number = number;
                released.insert(Field::ExportName(i));
                report
                    .renamed_exports
                    .push((old, fname_text(st.table.get(class_name), number)));
            }
        }
    }
    st.table = NameTable::parse(plain, layout.name_count);

    // 3. Names, then outers, shallowest target first (parents settle before
    // their children are looked up).
    let mut order: Vec<usize> = (0..rules.len()).collect();
    order.sort_by_key(|&k| rules[k].to.matches('.').count());
    for &k in &order {
        let (base, number) = &leaves[k];
        let index = moved[k];
        let Some(&(_, name_index)) = assigned.iter().find(|(b, _)| b == base) else {
            return Err(UpkError::NameNotFound(base.clone()));
        };
        st.imports[index].name = name_index as i32;
        st.imports[index].number = *number;
        let outer = match rules[k].to.rsplit_once('.') {
            None => 0,
            Some((parent, _)) => {
                let candidates = st.import_at_path(parent, Some(index));
                // Prefer a moved import (the parent the rules set up).
                let parent_index = candidates
                    .iter()
                    .copied()
                    .find(|c| moved.contains(c))
                    .or_else(|| candidates.first().copied())
                    .filter(|&p| !st.has_ancestor(p, index))
                    .ok_or_else(|| UpkError::NameNotFound(format!("import {parent}")))?;
                -(parent_index as i32) - 1
            }
        };
        st.imports[index].outer = outer;
    }

    // 4. Write and verify.
    for &index in &moved {
        let at = layout.imports[index];
        let o = st.imports[index];
        put(plain, at + IMP_NAME, o.name);
        put(plain, at + IMP_NAME + 4, o.number);
        put(plain, at + IMP_OUTER, o.outer);
    }
    for (rule, &index) in rules.iter().zip(&moved) {
        let now = st.path(-(index as i32) - 1);
        if !now.eq_ignore_ascii_case(&rule.to) {
            return Err(UpkError::Format(format!(
                "import {} ended at {now}, expected {}",
                rule.from, rule.to
            )));
        }
        report.moved.push((rule.from.clone(), now));
    }
    Ok(report)
}

/// Raw scan: names appearing as `(index, number = 0)` anywhere in the
/// decompressed body are [`Usage::Possible`].
pub fn raw_name_usage(body: &[u8], name_count: usize) -> Vec<Usage> {
    let mut seen = vec![Usage::Unused; name_count];
    for w in body.windows(8) {
        if w[4..] == [0, 0, 0, 0] {
            let v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]) as usize;
            if let Some(s) = seen.get_mut(v) {
                *s = Usage::Possible;
            }
        }
    }
    seen
}

/// Marks the names of a tagged-property block (and of nested structs and
/// arrays of structs) as [`Usage::Tagged`].
fn mark_tagged(buf: &[u8], at: usize, names: &NameTable, usage: &mut [Usage], depth: usize) {
    if depth > 6 {
        return;
    }
    let Ok((list, _)) = props::walk(buf, at, names) else {
        return;
    };
    let mut mark = |text: &str| {
        if let Some(e) = names.find(text) {
            if let Some(u) = usage.get_mut(e.index) {
                *u = Usage::Tagged;
            }
        }
    };
    mark("None");
    for p in &list {
        mark(&p.name);
        mark(&p.type_name);
        if let Some(inner) = &p.inner {
            mark(inner);
        }
        if let Some(value) = p.as_name(buf, names) {
            mark(value);
        }
    }
    for p in &list {
        match p.type_name.as_str() {
            "StructProperty" => mark_tagged(buf, p.value_pos, names, usage, depth + 1),
            "ArrayProperty" => {
                // Arrays of structs: one property block per element.
                let count = read_i32(buf, p.value_pos).unwrap_or(0).clamp(0, 4096);
                let mut el = p.value_pos + 4;
                for _ in 0..count {
                    let Ok((_, next)) = props::walk(buf, el, names) else {
                        break;
                    };
                    mark_tagged(buf, el, names, usage, depth + 1);
                    el = next;
                }
            }
            _ => {}
        }
    }
}

/// How the body of `pkg` uses each name: raw scan, refined by walking the
/// tagged properties of every export.
pub fn body_usage(pkg: &Package, body: &Body) -> Vec<Usage> {
    let mut usage = raw_name_usage(&body.data, pkg.names.entries.len());
    for e in pkg.exports.iter().filter(|e| e.serial_size > 0) {
        if let Some(pos) = body.export_pos(e) {
            mark_tagged(&body.data, pos + 4, &pkg.names, &mut usage, 0);
        }
    }
    usage
}

/// [`apply`] on an opened package (`body` = its decompressed body). The
/// package's name table, imports and exports are refreshed.
pub fn repoint_imports(
    pkg: &mut Package,
    body: &Body,
    rules: &[ImportRepoint],
    spare_exports: &[&str],
) -> UpkResult<RepointReport> {
    let (imports, exports) = tables::entry_offsets(&pkg.header, &pkg.summary)?;
    let layout = Layout {
        name_count: pkg.summary.name_count,
        imports: &imports,
        exports: &exports,
    };
    let usage = body_usage(pkg, body);
    let report = apply(&mut pkg.header.plain, &layout, rules, spare_exports, |i| {
        usage.get(i).copied().unwrap_or(Usage::Tagged)
    })?;
    pkg.refresh_names();
    pkg.imports = tables::parse_imports(&pkg.header, &pkg.summary, &pkg.names);
    pkg.exports = tables::parse_exports(&pkg.header, &pkg.summary, &pkg.names);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upk::names::tests::build;

    /// A header region: names, then imports `(class, name, number, outer)`,
    /// then exports `(class, outer, name, number)` (fixed 68-byte entries).
    struct Fake {
        plain: Vec<u8>,
        names: Vec<String>,
        imports: Vec<usize>,
        exports: Vec<usize>,
    }

    impl Fake {
        fn new(
            names: &[&str],
            imports: &[(&str, &str, i32, i32)],
            exports: &[(i32, i32, &str, i32)],
        ) -> Self {
            let idx = |n: &str| names.iter().position(|x| *x == n).unwrap() as i32;
            let mut plain = build(names);
            let mut imp = Vec::new();
            for &(class, name, number, outer) in imports {
                imp.push(plain.len());
                for v in [idx("Core"), 0, idx(class), 0, outer, idx(name), number] {
                    plain.extend(v.to_le_bytes());
                }
            }
            let mut exp = Vec::new();
            for &(class, outer, name, number) in exports {
                exp.push(plain.len());
                for v in [class, 0, outer, idx(name), number] {
                    plain.extend(v.to_le_bytes());
                }
                plain.extend([0u8; 48]);
            }
            Fake {
                plain,
                names: names.iter().map(|s| s.to_string()).collect(),
                imports: imp,
                exports: exp,
            }
        }

        fn run(
            &mut self,
            rules: &[ImportRepoint],
            spares: &[&str],
            body: impl Fn(usize) -> Usage,
        ) -> UpkResult<RepointReport> {
            let layout = Layout {
                name_count: self.names.len(),
                imports: &self.imports,
                exports: &self.exports,
            };
            apply(&mut self.plain, &layout, rules, spares, body)
        }

        fn state(&self) -> (NameTable, Vec<Obj>, Vec<Obj>) {
            let t = NameTable::parse(&self.plain, self.names.len());
            let i = self
                .imports
                .iter()
                .map(|&a| read_obj(&self.plain, a, IMP_OUTER, IMP_NAME).unwrap())
                .collect();
            let e = self
                .exports
                .iter()
                .map(|&a| read_obj(&self.plain, a, EXP_OUTER, EXP_NAME).unwrap())
                .collect();
            (t, i, e)
        }

        fn import_path(&self, index: usize) -> String {
            let (table, imports, exports) = self.state();
            State {
                table,
                imports,
                exports,
            }
            .path(-(index as i32) - 1)
        }
    }

    fn never(_: usize) -> Usage {
        Usage::Unused
    }

    /// Octane decal: package import + 2 textures + a texture class import.
    fn octane() -> Fake {
        Fake::new(
            &[
                "Core",
                "Package",
                "Texture2D",
                "Body_Octane_Textures",
                "Pepe_Body_D",
                "Curvature_Long_Name_Slot",
                "skin_octane_classylady",
                "Skin_Octane_ClassyLady_RGB_Painted",
            ],
            &[
                ("Package", "Body_Octane_Textures", 0, 0),
                ("Texture2D", "Pepe_Body_D", 0, -1),
                ("Texture2D", "Curvature_Long_Name_Slot", 0, -1),
                ("Package", "Texture2D", 0, 0),
            ],
            &[
                (0, 0, "skin_octane_classylady", 0),
                (-4, 1, "Skin_Octane_ClassyLady_RGB_Painted", 0),
            ],
        )
    }

    #[test]
    fn splits_names_like_fname() {
        assert_eq!(split_fname("Foo_12"), ("Foo", 13));
        assert_eq!(split_fname("Foo_0"), ("Foo", 1));
        assert_eq!(split_fname("Foo_01"), ("Foo_01", 0));
        assert_eq!(split_fname("Venom_Body00_D"), ("Venom_Body00_D", 0));
        assert_eq!(split_fname("Body_Rhino2"), ("Body_Rhino2", 0));
        assert_eq!(split_fname("_3"), ("_3", 0));
        assert_eq!(fname_text("Foo", 13), "Foo_12");
        assert_eq!(fname_text("Foo", 0), "Foo");
    }

    #[test]
    fn moves_imports_into_freed_slots() {
        let mut f = octane();
        let report = f
            .run(
                &[
                    ImportRepoint::new("Body_Octane_Textures", "Body_Venom_Textures"),
                    ImportRepoint::new(
                        "Body_Octane_Textures.Pepe_Body_D",
                        "Body_Venom_Textures.Venom_D",
                    ),
                    ImportRepoint::new(
                        "Body_Octane_Textures.Curvature_Long_Name_Slot",
                        "Body_Venom_Textures.Body_Venom_Curvature",
                    ),
                ],
                &[],
                never,
            )
            .unwrap();
        assert_eq!(report.moved.len(), 3);
        assert!(report.renamed_exports.is_empty());
        assert_eq!(f.import_path(0), "Body_Venom_Textures");
        assert_eq!(f.import_path(1), "Body_Venom_Textures.Venom_D");
        assert_eq!(f.import_path(2), "Body_Venom_Textures.Body_Venom_Curvature");
        // Class name and package names untouched.
        let (t, imports, _) = f.state();
        assert_eq!(t.get(imports[3].name), "Texture2D");
        assert_eq!(t.get(1), "Package");
    }

    #[test]
    fn frees_spare_exports_when_no_slot_fits() {
        let mut f = octane();
        // "Body_Venom_Textures" fits the old package slot; the long texture
        // name needs the spare export's slot.
        let report = f
            .run(
                &[ImportRepoint::new(
                    "Body_Octane_Textures.Pepe_Body_D",
                    "Body_Octane_Textures.A_Really_Long_Texture_Name_X",
                )],
                &["Skin_Octane_ClassyLady_RGB_Painted"],
                never,
            )
            .unwrap();
        assert_eq!(
            report.renamed_exports,
            vec![(
                "Skin_Octane_ClassyLady_RGB_Painted".to_string(),
                "Texture2D_0".to_string()
            )]
        );
        assert_eq!(
            f.import_path(1),
            "Body_Octane_Textures.A_Really_Long_Texture_Name_X"
        );
        let (t, _, exports) = f.state();
        assert_eq!(
            fname_text(t.get(exports[1].name), exports[1].number),
            "Texture2D_0"
        );
    }

    #[test]
    fn re_parents_to_a_new_chain() {
        // Esper: textures live under Body_NeoBike.Anim — a package import
        // becomes the child of another one.
        let mut f = Fake::new(
            &[
                "Core",
                "Package",
                "Texture2D",
                "Body_Octane",
                "Body_Octane_Textures",
                "Pepe_Body_D",
                "Spare_Long_Enough",
            ],
            &[
                ("Package", "Body_Octane", 0, 0),
                ("Package", "Body_Octane_Textures", 0, 0),
                ("Texture2D", "Pepe_Body_D", 0, -2),
            ],
            &[],
        );
        f.run(
            &[
                ImportRepoint::new("Body_Octane", "Body_NeoBike"),
                ImportRepoint::new("Body_Octane_Textures", "Body_NeoBike.Anim"),
                ImportRepoint::new(
                    "Body_Octane_Textures.Pepe_Body_D",
                    "Body_NeoBike.Anim.NeoBike_Car_D",
                ),
            ],
            &[],
            never,
        )
        .unwrap();
        assert_eq!(f.import_path(1), "Body_NeoBike.Anim");
        assert_eq!(f.import_path(2), "Body_NeoBike.Anim.NeoBike_Car_D");
    }

    #[test]
    fn reuses_existing_names_and_numbers() {
        let mut f = Fake::new(
            &["Core", "Package", "Texture2D", "Pkg", "Old", "Shared"],
            &[("Package", "Pkg", 0, 0), ("Texture2D", "Old", 0, -1)],
            &[],
        );
        f.run(&[ImportRepoint::new("Pkg.Old", "Pkg.Shared_4")], &[], never)
            .unwrap();
        let (t, imports, _) = f.state();
        assert_eq!(t.get(imports[1].name), "Shared");
        assert_eq!(imports[1].number, 5);
        assert_eq!(t.get(4), "Old", "no slot written when the name exists");
    }

    #[test]
    fn never_recycles_names_in_use() {
        // "Pepe_Body_D" is also the object name of another import, and the
        // only other long slot is used by the body: nothing fits.
        let mut f = Fake::new(
            &[
                "Core",
                "Package",
                "Texture2D",
                "Pkg",
                "Pepe_Body_D",
                "Body_Used_Long_Slot",
            ],
            &[
                ("Package", "Pkg", 0, 0),
                ("Texture2D", "Pepe_Body_D", 0, -1),
                ("Texture2D", "Pepe_Body_D", 0, 0),
            ],
            &[],
        );
        let err = f.run(
            &[ImportRepoint::new("Pkg.Pepe_Body_D", "Pkg.Venom_Body0_D")],
            &[],
            |i| {
                if i == 5 {
                    Usage::Possible
                } else {
                    Usage::Unused
                }
            },
        );
        assert!(matches!(err, Err(UpkError::NoFit { .. })), "{err:?}");
    }

    #[test]
    fn errors_on_unknown_or_ambiguous_sources() {
        let mut f = octane();
        assert!(matches!(
            f.run(&[ImportRepoint::new("Nope.Thing", "A.B")], &[], never),
            Err(UpkError::NameNotFound(_))
        ));
        let mut f = octane();
        assert!(matches!(
            f.run(
                &[ImportRepoint::new(
                    "Body_Octane_Textures.Pepe_Body_D",
                    "Missing.Parent"
                )],
                &[],
                never
            ),
            Err(UpkError::NameNotFound(_))
        ));
    }

    #[test]
    fn released_names_flagged_by_the_raw_scan_come_last() {
        // Only slot for the new name: the moved import's own old name,
        // flagged "possible" by the raw scan; a tagged one is never taken.
        let names = [
            "Core",
            "Package",
            "Texture2D",
            "Pkg",
            "Pepe_Body_Long",
            "Tagged_Long_Name",
        ];
        let mut f = Fake::new(
            &names,
            &[
                ("Package", "Pkg", 0, 0),
                ("Texture2D", "Pepe_Body_Long", 0, -1),
            ],
            &[],
        );
        f.run(
            &[ImportRepoint::new(
                "Pkg.Pepe_Body_Long",
                "Pkg.Venom_Body0_D",
            )],
            &[],
            |i| match i {
                4 => Usage::Possible,
                5 => Usage::Tagged,
                _ => Usage::Unused,
            },
        )
        .unwrap();
        let (t, imports, _) = f.state();
        assert_eq!(imports[1].name, 4);
        assert_eq!(t.get(4), "Venom_Body0_D");
        assert_eq!(t.get(5), "Tagged_Long_Name");

        let mut f = Fake::new(
            &names,
            &[
                ("Package", "Pkg", 0, 0),
                ("Texture2D", "Pepe_Body_Long", 0, -1),
            ],
            &[],
        );
        let err = f.run(
            &[ImportRepoint::new(
                "Pkg.Pepe_Body_Long",
                "Pkg.Venom_Body0_D",
            )],
            &[],
            |i| {
                if i >= 4 {
                    Usage::Tagged
                } else {
                    Usage::Unused
                }
            },
        );
        assert!(matches!(err, Err(UpkError::NoFit { .. })));
    }

    #[test]
    fn raw_scan_matches_fname_pairs() {
        let body = [0u8, 7, 1, 0, 0, 0, 0, 0, 0, 9];
        let usage = raw_name_usage(&body, 0x200);
        assert_eq!(usage[0x107], Usage::Possible);
        assert_eq!(usage[0x108], Usage::Unused);
    }
}
