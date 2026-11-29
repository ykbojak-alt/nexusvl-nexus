//! Rust (engine/remux.rs): (opt-level "s" "z"). 
//! : `remux_bench <.ts> <>`, MB
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (src, dir) = (std::path::PathBuf::from(&a[0]), std::path::PathBuf::from(&a[1]));
    let size = std::fs::metadata(&src).unwrap().len() as f64 / 1e6;
    let mut best = f64::MAX;
    for _ in 0..3 {
        let t = std::time::Instant::now();
        nexusvl_core::engine::remux::remux(&src, None, &dir.join("out.mp4"), &dir.join("work"), |_| {}).unwrap();
        best = best.min(t.elapsed().as_secs_f64());
    }
 println!("{size:.0} MB, {best:.2} , {:.0} MB/s", size / best);
}
