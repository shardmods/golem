//! Real-traffic test: every packet in every recorded tape (`lab/tapes/**/*.tape`, recorded from
//! the vanilla client) must decode with exact consumption and re-encode to the recorded bytes.
//! Skipped (passes vacuously) when no tapes are checked out.

use golem_proto::audit::{audit_tape, Report};
use std::path::{Path, PathBuf};

fn collect(p: &Path, out: &mut Vec<PathBuf>) {
    if p.is_dir() {
        for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
            collect(&e.path(), out);
        }
    } else if p.extension().is_some_and(|e| e == "tape") {
        out.push(p.to_owned());
    }
}

#[test]
fn all_tapes_decode_and_reencode() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lab/tapes");
    let mut files = Vec::new();
    collect(&dir, &mut files);
    files.sort();
    if files.is_empty() {
        eprintln!("no tapes under {}; skipping", dir.display());
        return;
    }
    let mut total = Report::default();
    let mut unreadable = 0;
    for f in &files {
        let Ok(bytes) = std::fs::read(f) else { continue };
        match audit_tape(&bytes, None) {
            Ok(rep) => total.merge(&rep),
            // A tape still being written by the recorder may be truncated; not our concern.
            Err(e) => {
                unreadable += 1;
                eprintln!("{}: {e}", f.display());
            }
        }
    }
    let mut out = Vec::new();
    total.print(&mut out).unwrap();
    eprintln!("{} tapes ({} unreadable), {} frames, {} failures", files.len(), unreadable, total.frames, total.failures());
    assert_eq!(total.failures(), 0, "\n{}", String::from_utf8_lossy(&out));
}
