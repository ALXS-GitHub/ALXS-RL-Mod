//! Dev probe: repairs a map package with a bundled mapping and writes the
//! result, to check import rules and Kismet patches outside the app.
//! `cargo run --release --example map_repair_check -- <map.upk> <version> <out.upk>`

use alxs_rl_mod_lib::maps::repair;

fn main() {
    let mut args = std::env::args().skip(1);
    let (input, version, output) = (
        args.next().expect("map package"),
        args.next().expect("mapping version"),
        args.next().expect("output path"),
    );
    let version: u32 = version.parse().expect("numeric version");
    let original = std::fs::read(&input).expect("readable map");
    let mapping = repair::mapping(version).expect("bundled mapping");
    let repaired = repair::repair(&original, mapping).expect("repair");
    for fix in &repaired.fixes {
        println!("{} -> {}", fix.from, fix.to);
    }
    println!(
        "{} fixes, {} -> {} bytes",
        repaired.fixes.len(),
        original.len(),
        repaired.bytes.len()
    );
    std::fs::write(&output, &repaired.bytes).expect("written output");
}
