//! Decodes every packet of every tape strictly and reports per packet type.
//!   cargo run -p golem-proto --release --example tape_audit -- [tape files or directories...]
//! Default: lab/tapes (searched recursively for *.tape).
use golem_proto::audit::{audit_tape, Report};
use std::path::{Path, PathBuf};

fn collect(p: &Path, out: &mut Vec<PathBuf>) {
    if p.is_dir() {
        let mut entries: Vec<_> = std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect();
        entries.sort();
        for e in entries {
            collect(&e, out);
        }
    } else if p.extension().is_some_and(|e| e == "tape") {
        out.push(p.to_owned());
    }
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let verbose = args.iter().any(|a| a == "-v");
    args.retain(|a| a != "-v");
    if args.is_empty() {
        args.push(format!("{}/../../lab/tapes", env!("CARGO_MANIFEST_DIR")));
    }
    let mut files = Vec::new();
    for a in &args {
        collect(Path::new(a), &mut files);
    }
    let mut total = Report::default();
    let mut bad_tapes = 0;
    for f in &files {
        let bytes = match std::fs::read(f) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("{}: {e}", f.display());
                continue;
            }
        };
        match audit_tape(&bytes, None) {
            Ok(rep) => {
                let fails = rep.failures();
                println!("{}: {} {} frames, {} failures", f.display(), rep.version.map(|v| v.name()).unwrap_or("?"), rep.frames, fails);
                if fails > 0 {
                    bad_tapes += 1;
                    if verbose {
                        rep.print(&mut std::io::stdout()).unwrap();
                    }
                }
                total.merge(&rep);
            }
            Err(e) => println!("{}: unreadable: {e}", f.display()),
        }
    }
    println!("\n== all {} tapes ({} with failures) ==", files.len(), bad_tapes);
    total.print(&mut std::io::stdout()).unwrap();
    if total.failures() > 0 {
        std::process::exit(1);
    }
}
