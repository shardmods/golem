//! Prints the golden candidates for one version: `<state> <c2s|s2c> <label> <hex>` per line.
//! Feed the output to `golden/run.sh` (see `golden/README.md`).
use golem_proto::samples::{samples, state_name};
use golem_proto::Version;

fn main() {
    let ver = std::env::args().nth(1).expect("usage: golden_candidates <26.1.2|26.2|26.3>");
    let v = Version::parse(&ver).expect("unknown version");
    for s in samples(v) {
        let hex: String = s.frame.iter().map(|b| format!("{b:02x}")).collect();
        println!("{} {} {} {}", state_name(s.state), if s.serverbound { "c2s" } else { "s2c" }, s.label, hex);
    }
}
