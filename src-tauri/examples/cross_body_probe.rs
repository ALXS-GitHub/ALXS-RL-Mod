//! Dev probe (ARM-11, cross-body decals): what a decal package references
//! that is specific to a car body — MIC texture parameters, the body
//! product id (`ProductAssetReferenceBody_TA.ProductID`), `BodySettings`.
//! `cargo run --release --example cross_body_probe -- <keys.txt> <pkg>...`

use alxs_rl_mod_lib::upk::{keys::KeyRing, material, props, reader::read_i32, Package};

fn path_of(pkg: &Package, mut index: i32) -> String {
    let mut parts = Vec::new();
    for _ in 0..64 {
        if index == 0 {
            break;
        }
        if index < 0 {
            let Some(i) = pkg.imports.get((-index - 1) as usize) else {
                break;
            };
            parts.push(format!("{}<imp>", i.object_name));
            index = i.outer;
        } else {
            let Some(e) = pkg.exports.get((index - 1) as usize) else {
                break;
            };
            parts.push(e.object_name.clone());
            index = e.outer;
        }
    }
    parts.reverse();
    parts.join(".")
}

fn dump_props(pkg: &Package, buf: &[u8], at: usize, depth: usize) -> usize {
    let Ok((list, end)) = props::walk(buf, at, &pkg.names) else {
        println!("{:depth$}(unreadable)", "", depth = depth);
        return at;
    };
    for p in &list {
        let val = match p.type_name.as_str() {
            "IntProperty" => p.as_i32(buf).map(|v| v.to_string()).unwrap_or_default(),
            "FloatProperty" => p.as_f32(buf).map(|v| v.to_string()).unwrap_or_default(),
            "ObjectProperty" => p
                .as_i32(buf)
                .map(|v| format!("{v} {}", path_of(pkg, v)))
                .unwrap_or_default(),
            "NameProperty" | "ByteProperty" => p.as_full_name(buf, &pkg.names).unwrap_or_default(),
            "BoolProperty" => format!("{:?}", p.as_bool(buf)),
            "ArrayProperty" => format!("count {}", read_i32(buf, p.value_pos).unwrap_or(-1)),
            _ => format!("({} bytes)", p.size),
        };
        println!(
            "{:depth$}{}[{}]: {} {:?} = {}",
            "",
            p.name,
            p.array_index,
            p.type_name,
            p.inner,
            val,
            depth = depth
        );
        if p.type_name == "StructProperty" && std::env::var("DEEP").is_ok() && p.size > 16 {
            dump_props(pkg, buf, p.value_pos, depth + 4);
        }
        if p.type_name == "ArrayProperty" && std::env::var("DEEP").is_ok() {
            let count = read_i32(buf, p.value_pos).unwrap_or(0);
            let mut el = p.value_pos + 4;
            for k in 0..count.clamp(0, 16) {
                println!("{:depth$}  #{k}", "", depth = depth);
                let next = dump_props(pkg, buf, el, depth + 4);
                if next == el {
                    let raw: Vec<String> = buf[el..(p.value_pos + p.size).min(buf.len())]
                        .chunks(4)
                        .take(24)
                        .map(|c| format!("{:02x?}", c))
                        .collect();
                    println!("{:depth$}raw {}", "", raw.join(" "), depth = depth + 4);
                    break;
                }
                el = next;
            }
        }
    }
    end
}

/// Header-only open (first 64 KB + rest of the header).
fn open_header(path: &std::path::Path, ring: &KeyRing) -> Option<Package> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; 64 * 1024];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);
    let summary = alxs_rl_mod_lib::upk::summary::PackageSummary::parse(&buf).ok()?;
    if summary.total_header_size > buf.len() {
        let mut rest = vec![0u8; summary.total_header_size - buf.len()];
        f.read_exact(&mut rest).ok()?;
        buf.extend(rest);
    }
    Package::open(buf, ring).ok()
}

/// `scan <CookedPCConsole> <body ids>`: every decal on `Body_Paintable_Diffuse_Mat`
/// declaring one of the body ids, with its MICs' texture bindings.
fn scan(dir: &str, ids: &[i32], ring: &KeyRing) {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("dir")
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e.eq_ignore_ascii_case("upk"))
                && !p.to_string_lossy().ends_with("_T_SF.upk")
        })
        .collect();
    files.sort();
    let mut seen = 0;
    for path in files {
        let Some(head) = open_header(&path, ring) else {
            continue;
        };
        let has = |n: &str| head.names.find(n).is_some();
        if !has("ProductAssetReferenceBody_TA") {
            continue;
        }
        let paintable_diffuse = has("Body_Paintable_Diffuse_Mat");
        seen += 1;
        let Some(pkg) = std::fs::read(&path)
            .ok()
            .and_then(|b| Package::open(b, ring).ok())
        else {
            continue;
        };
        let Ok(body) = pkg.body() else { continue };
        let mut bodies = Vec::new();
        for e in pkg
            .exports
            .iter()
            .filter(|e| pkg.class_of(e) == "ProductAssetReferenceBody_TA")
        {
            let Some(pos) = body.export_pos(e) else {
                continue;
            };
            if let Ok((list, _)) = props::walk(&body.data, pos + 4, &pkg.names) {
                if let Some(id) = props::find(&list, "ProductID").and_then(|p| p.as_i32(&body.data))
                {
                    bodies.push(id);
                }
            }
        }
        if !bodies.iter().any(|b| ids.contains(b)) {
            continue;
        }
        let params = material::texture_params(&pkg, &body);
        let local = |param: &str| {
            params
                .iter()
                .any(|t| t.parameter.eq_ignore_ascii_case(param) && t.object > 0)
        };
        let forced = pkg.names.find("ForcedCustomColor").is_some()
            || pkg.names.find_ci("ForcedPaint").is_some();
        println!(
            "{} bodies={:?} paintable_diffuse={} art={} zones={} skin_param={} forced_names={}",
            path.file_name().unwrap_or_default().to_string_lossy(),
            bodies,
            paintable_diffuse,
            local("1_Diffuse_Skin"),
            local("2_Diffuse_Skin_Mask"),
            local("Skin"),
            forced
        );
    }
    eprintln!("{seen} skin packages looked at");
}

fn main() {
    let mut args = std::env::args().skip(1);
    let keys = std::fs::read_to_string(args.next().expect("keys")).unwrap_or_default();
    let ring = KeyRing::from_text(&keys, None);
    let args: Vec<String> = args.collect();
    if args.first().map(String::as_str) == Some("foreign") {
        // foreign <dir>: texture / material imports of decal packages that
        // Startup.upk (always loaded) does not export — i.e. stock decals
        // relying on another package being loaded first.
        let dir = std::path::PathBuf::from(&args[1]);
        let startup = Package::open(
            std::fs::read(dir.join("Startup.upk")).expect("startup"),
            &ring,
        )
        .expect("open startup");
        let known: std::collections::HashSet<String> = (0..startup.exports.len())
            .map(|i| path_of(&startup, i as i32 + 1).to_lowercase())
            .collect();
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .expect("dir")
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let n = p
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                n.starts_with("skin_") && n.ends_with("_sf.upk") && !n.ends_with("_t_sf.upk")
            })
            .collect();
        files.sort();
        let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
        for path in files {
            let Some(pkg) = open_header(&path, &ring) else {
                continue;
            };
            for (i, imp) in pkg.imports.iter().enumerate() {
                if !matches!(
                    imp.class_name.as_str(),
                    "Texture2D" | "MaterialInstanceConstant" | "Material"
                ) {
                    continue;
                }
                let p = path_of(&pkg, -(i as i32) - 1).replace("<imp>", "");
                if !known.contains(&p.to_lowercase()) {
                    let file = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string();
                    *counts.entry(p.clone()).or_default() += 1;
                    if counts[&p] <= 2 {
                        println!("{file}: {p} [{}]", imp.class_name);
                    }
                }
            }
        }
        for (p, n) in counts {
            println!("TOTAL {n:5} {p}");
        }
        return;
    }
    if args.first().map(String::as_str) == Some("build") {
        // build <cooked> <target key> <out dir> [art.png zones.png]: runs the
        // decal pipeline like the app (nothing is written to the game).
        use alxs_rl_mod_lib::decals::{cross_body, pipeline, targets};
        let cooked = std::path::PathBuf::from(&args[1]);
        let (spec, target) = targets::DONORS
            .iter()
            .find_map(|d| d.targets.iter().find(|t| t.key == args[2]).map(|t| (d, t)))
            .expect("target key");
        let out = std::path::PathBuf::from(&args[3]);
        let img = |i: usize, px: [u8; 4]| {
            args.get(i)
                .map(|p| image::open(p).expect("png").to_rgba8())
                .unwrap_or_else(|| image::RgbaImage::from_pixel(64, 64, image::Rgba(px)))
        };
        let (art, zones) = (img(4, [255, 0, 0, 0]), img(5, [0, 255, 0, 255]));
        let donor = spec.hybrid.as_ref().expect("hybrid donor");
        let mut bytes = std::fs::read(cooked.join(donor.file)).expect("donor");
        if let Some(rt) = donor.retarget {
            let r = cross_body::retarget(bytes, &ring, rt, spec.body_id).expect("retarget");
            println!(
                "moved {:?}\nrenamed {:?}",
                r.report.moved, r.report.renamed_exports
            );
            bytes = r.package;
        }
        let stock = std::fs::read(cooked.join(target.file_name())).expect("stock target");
        let key = alxs_rl_mod_lib::upk::rename::package_key(&stock, &ring);
        let swap = pipeline::build_hybrid(
            bytes,
            &ring,
            key,
            &targets::hybrid_renames(donor, target),
            &art,
            &zones,
            &|name: &str, offset: u64, len: usize| {
                alxs_rl_mod_lib::game::tfc::read_range(&cooked, name, offset, len)
            },
        )
        .expect("build");
        std::fs::create_dir_all(&out).expect("out dir");
        std::fs::write(out.join(target.file_name()), &swap.package).expect("write");
        std::fs::write(out.join(format!("{}.tfc", swap.tfc_name)), &swap.tfc).expect("write");
        println!(
            "{} ({} bytes, same as stock: {}), cache {} {} bytes, textures {:?}, relocated {:?}, inline {}",
            target.file_name(),
            swap.package.len(),
            swap.package.len() == stock.len(),
            swap.tfc_name,
            swap.tfc.len(),
            swap.textures,
            swap.relocated,
            swap.inline_replaced
        );
        return;
    }
    if args.first().map(String::as_str) == Some("names") {
        // names <pkg>: every name entry, whether the header tables or the
        // body (as an FName with any small number) reference it.
        let bytes = std::fs::read(&args[1]).expect("read");
        let pkg = Package::open(bytes, &ring).expect("open");
        let body = pkg.body().expect("body");
        let refs = alxs_rl_mod_lib::upk::tables::name_ref_offsets(&pkg.header, &pkg.summary)
            .expect("refs");
        let header: std::collections::HashSet<i32> = refs
            .iter()
            .filter_map(|&o| read_i32(&pkg.header.plain, o))
            .collect();
        let n = pkg.names.entries.len() as u32;
        let mut in_body = std::collections::HashSet::new();
        for w in body.data.windows(8) {
            let v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
            let num = u32::from_le_bytes([w[4], w[5], w[6], w[7]]);
            if v < n && num < 0x1_0000 {
                in_body.insert(v as i32);
            }
        }
        for e in &pkg.names.entries {
            let i = e.index as i32;
            println!(
                "{:4} {:3} {}{} {}",
                i,
                e.slot_len,
                if header.contains(&i) { "H" } else { "-" },
                if in_body.contains(&i) { "B" } else { "-" },
                e.name
            );
        }
        return;
    }
    if args.first().map(String::as_str) == Some("labels") {
        // labels <dir> <asset prefix>...: in-game names (EN / FR).
        let products =
            alxs_rl_mod_lib::catalog::game_db::read(std::path::Path::new(&args[1]), &ring)
                .expect("coalesced");
        for p in products {
            let a = p.asset.to_lowercase();
            if args[2..].iter().any(|x| a.starts_with(&x.to_lowercase())) {
                println!("{} = {} / {:?}", p.asset, p.label_en, p.label_fr);
            }
        }
        return;
    }
    if args.first().map(String::as_str) == Some("where") {
        // where <dir> <object name>...: packages importing / exporting them.
        let dir = &args[1];
        let wanted: Vec<String> = args[2..].iter().map(|s| s.to_lowercase()).collect();
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .expect("dir")
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("upk")))
            .collect();
        files.sort();
        for path in files {
            let Some(pkg) = open_header(&path, &ring) else {
                continue;
            };
            if !wanted.iter().any(|w| pkg.names.find_ci(w).is_some()) {
                continue;
            }
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            for (i, imp) in pkg.imports.iter().enumerate() {
                if wanted.contains(&imp.object_name.to_lowercase()) {
                    println!("{file} IMPORT {}", path_of(&pkg, -(i as i32) - 1));
                }
            }
            for e in &pkg.exports {
                if wanted.contains(&e.object_name.to_lowercase()) {
                    println!(
                        "{file} EXPORT {} [{}]",
                        path_of(&pkg, e.index as i32 + 1),
                        pkg.class_of(e)
                    );
                }
            }
        }
        return;
    }
    if args.first().map(String::as_str) == Some("scan") {
        let ids: Vec<i32> = args[2..].iter().filter_map(|s| s.parse().ok()).collect();
        scan(&args[1], &ids, &ring);
        return;
    }
    for p in args {
        let Ok(bytes) = std::fs::read(&p) else {
            println!("{p}: unreadable");
            continue;
        };
        let pkg = match Package::open(bytes, &ring) {
            Ok(pkg) => pkg,
            Err(e) => {
                println!("{p}: open failed: {e}");
                continue;
            }
        };
        println!("== {p}");
        let body = pkg.body().expect("body");
        if std::env::var("TEX").is_ok() {
            for t in pkg.textures(&body) {
                let props = pkg.exports.get(t.export_index).and_then(|e| {
                    let pos = body.export_pos(e)?;
                    let (list, _) = props::walk(&body.data, pos + 4, &pkg.names).ok()?;
                    Some(
                        list.iter()
                            .filter(|p| {
                                p.type_name == "ByteProperty" || p.type_name == "BoolProperty"
                            })
                            .map(|p| {
                                format!(
                                    "{}={}",
                                    p.name,
                                    p.as_full_name(&body.data, &pkg.names)
                                        .unwrap_or_else(|| format!("{:?}", p.as_bool(&body.data)))
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(","),
                    )
                });
                println!(
                    "  texture {} {}x{} {} tfc={:?} mips={} [{}]",
                    path_of(&pkg, t.export_index as i32 + 1),
                    t.width,
                    t.height,
                    t.format_name,
                    t.tfc_name,
                    t.mips.len(),
                    props.unwrap_or_default()
                );
            }
        }
        for t in material::texture_params(&pkg, &body) {
            println!(
                "  tex {} . {} -> {}",
                t.material,
                t.parameter,
                path_of(&pkg, t.object)
            );
        }
        for e in pkg.exports.iter().filter(|e| {
            matches!(
                pkg.class_of(e),
                "ProductAsset_Skin_TA"
                    | "ProductAssetReferenceBody_TA"
                    | "MaterialInstanceConstant"
            ) || std::env::var("EXPORT").is_ok_and(|x| x.eq_ignore_ascii_case(&e.object_name))
        }) {
            let Some(pos) = body.export_pos(e) else {
                continue;
            };
            println!(
                "  -- {} ({})",
                path_of(&pkg, e.index as i32 + 1),
                pkg.class_of(e)
            );
            if pkg.class_of(e) == "MaterialInstanceConstant" && std::env::var("MIC").is_err() {
                continue;
            }
            dump_props(&pkg, &body.data, pos + 4, 6);
        }
    }
}
