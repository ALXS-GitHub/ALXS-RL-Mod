//! Dev probe for meshes (see `docs_rl/skeletal_mesh.md`):
//! - `mesh_probe <cooked dir> <package>`: every export (class, size, outer);
//! - `mesh_probe <cooked dir> <package> --meshes`: parses every SkeletalMesh /
//!   StaticMesh (sections, UV ranges, wheel bones);
//! - `mesh_probe <cooked dir> <package> <name | class | #index> <dump.bin>`:
//!   writes that export's serial bytes plus `.names.txt` / `.objects.txt`.
use alxs_rl_mod_lib::upk::{keys::KeyRing, Package};

fn main() {
    let mut args = std::env::args().skip(1);
    let cooked = std::path::PathBuf::from(args.next().expect("cooked dir"));
    let name = args.next().expect("package");
    let want = args.next();
    let dump = args.next();
    let keys = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/resources/keys/keys.txt"
    ))
    .unwrap_or_default();
    let ring = KeyRing::from_text(&keys, None);
    let pkg = Package::open(std::fs::read(cooked.join(&name)).unwrap(), &ring).unwrap();
    println!(
        "{name}: ver {} lic {} flags {:#x} names {} exports {} imports {}",
        pkg.summary.file_version,
        pkg.summary.licensee_version,
        pkg.summary.package_flags,
        pkg.names.entries.len(),
        pkg.exports.len(),
        pkg.imports.len()
    );
    let body = pkg.body().unwrap();
    if want.as_deref() == Some("--meshes") {
        use alxs_rl_mod_lib::upk::{skeletal_mesh, static_mesh};
        for e in &pkg.exports {
            let t = std::time::Instant::now();
            let (mats, lod, bones) = match pkg.class_of(e) {
                "SkeletalMesh" => match skeletal_mesh::read(&pkg, &body, e) {
                    Ok(m) => {
                        let pos = m.bone_positions();
                        let bones: Vec<String> = m
                            .bones
                            .iter()
                            .zip(pos)
                            .filter(|(b, _)| {
                                let n = b.name.to_ascii_lowercase();
                                n.contains("wheel") || n.contains("disc")
                            })
                            .map(|(b, p)| format!("{} {:.1},{:.1},{:.1}", b.name, p[0], p[1], p[2]))
                            .collect();
                        (m.materials, m.lod, bones)
                    }
                    Err(err) => {
                        println!("{} ERROR {err}", e.object_name);
                        continue;
                    }
                },
                "StaticMesh" => match static_mesh::read(&pkg, &body, e) {
                    Ok(m) => (m.materials, m.lod, Vec::new()),
                    Err(err) => {
                        println!("{} ERROR {err}", e.object_name);
                        continue;
                    }
                },
                _ => continue,
            };
            println!(
                "{} [{:?}]: {} verts, {} tris, {} uv sets, bounds {:?}",
                e.object_name,
                t.elapsed(),
                lod.positions.len(),
                lod.indices.len() / 3,
                lod.uvs.len(),
                lod.bounds()
            );
            for s in &lod.sections {
                println!("   section {:?} -> {}", s, mats[s.material].name);
            }
            for (k, ch) in lod.uvs.iter().enumerate() {
                let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
                for uv in ch {
                    for i in 0..2 {
                        lo[i] = lo[i].min(uv[i]);
                        hi[i] = hi[i].max(uv[i]);
                    }
                }
                println!("   uv{k}: {lo:?} .. {hi:?}");
            }
            for b in bones {
                println!("   bone {b}");
            }
        }
        return;
    }
    for e in &pkg.exports {
        let cls = pkg.class_of(e);
        if want.is_none() {
            println!(
                "  #{:<4} {:<32} {:<50} size {:>9} outer {}",
                e.index + 1,
                cls,
                e.object_name,
                e.serial_size,
                e.outer
            );
        } else if Some(&e.object_name) == want.as_ref()
            || want.as_deref() == Some(cls)
            || want.as_deref() == Some(format!("#{}", e.index + 1).as_str())
        {
            let pos = body.export_pos(e).unwrap();
            println!("{} {} at {pos} size {}", cls, e.object_name, e.serial_size);
            if let Some(d) = &dump {
                std::fs::write(d, &body.data[pos..pos + e.serial_size]).unwrap();
                // names table for reference
                let mut s = String::new();
                for (i, n) in pkg.names.entries.iter().enumerate() {
                    s.push_str(&format!("{i}\t{}\n", n.name));
                }
                std::fs::write(format!("{d}.names.txt"), s).unwrap();
                let mut s = String::new();
                for i in &pkg.imports {
                    s.push_str(&format!(
                        "-{}\t{}\t{}\t{}\n",
                        i.index + 1,
                        i.class_name,
                        i.object_name,
                        i.outer
                    ));
                }
                for e in &pkg.exports {
                    s.push_str(&format!(
                        "{}\t{}\t{}\n",
                        e.index + 1,
                        pkg.class_of(e),
                        e.object_name
                    ));
                }
                std::fs::write(format!("{d}.objects.txt"), s).unwrap();
                return;
            }
        }
    }
}
