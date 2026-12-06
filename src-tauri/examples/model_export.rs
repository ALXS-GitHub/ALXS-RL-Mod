//! Writes the 3D preview models (GLB + template PNG) of the given targets,
//! exactly as `models_get` does, into a folder of your choice.
//!
//! `cargo run --release --example model_export -- <CookedPCConsole dir> <out dir> [target…]`
//! (all targets by default). Keys: `resources/keys/keys.txt`, else
//! `%LOCALAPPDATA%\ALXS-RL-Mod\keys.txt`.
use alxs_rl_mod_lib::models::{self, targets};
use alxs_rl_mod_lib::upk::keys::KeyRing;

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(cooked), Some(out)) = (args.next(), args.next()) else {
        eprintln!("usage: model_export <CookedPCConsole dir> <out dir> [target…]");
        std::process::exit(2);
    };
    let wanted: Vec<String> = args.collect();
    let local = std::env::var_os("LOCALAPPDATA").map(|d| {
        std::path::PathBuf::from(d)
            .join("ALXS-RL-Mod")
            .join("keys.txt")
    });
    let keys = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/resources/keys/keys.txt"
    ))
    .ok()
    .or_else(|| local.and_then(|p| std::fs::read_to_string(p).ok()))
    .unwrap_or_default();
    let ring = KeyRing::from_text(&keys, None);
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).expect("out dir");
    for t in targets::TARGETS
        .iter()
        .filter(|t| wanted.is_empty() || wanted.iter().any(|w| w == t.key))
    {
        let started = std::time::Instant::now();
        // A fresh build id each run so the cache never short-circuits.
        let build = format!("export-{}", std::process::id());
        match models::get_in(&out, std::path::Path::new(&cooked), &ring, t, &build) {
            Ok(info) => {
                let size = std::fs::metadata(&info.glb_path)
                    .map(|m| m.len())
                    .unwrap_or(0);
                println!(
                    "{:<8} {:>6} ms  {:>8} KB  skin {}x{}  template {}",
                    t.key,
                    started.elapsed().as_millis(),
                    size / 1024,
                    info.skin_size.width,
                    info.skin_size.height,
                    info.template_path.as_deref().unwrap_or("-")
                );
            }
            Err(e) => println!("{:<8} FAILED: {e}", t.key),
        }
    }
}
