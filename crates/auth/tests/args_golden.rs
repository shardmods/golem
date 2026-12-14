//! Compares the block/item/particle argument parsers and their completion lists with the real
//! game's (golden/ArgsGolden.java -> golden/data/<ver>.args.json).

use golem::version::Version;
use golem_auth::args::{argument_for, Props};
use golem_auth::command::{Env, ParseSource, StringReader, Suggest, SuggestionsBuilder};
use serde_json::Value;

const VERSIONS: [(&str, Version); 3] = [("26.1.2", Version::V26_1), ("26.2", Version::V26_2), ("26.3", Version::V26_3)];

/// The built-in registries and block facts from golem's game data; no tags (the golden lookup has
/// none bound).
struct DataEnv(&'static golem::data::GameData);

fn short(key: &str) -> &str {
    key.strip_prefix("minecraft:").unwrap_or(key)
}

impl Env for DataEnv {
    fn has_registry(&self, key: &str) -> bool {
        self.0.registry(short(key)).is_some()
    }
    fn registry_contains(&self, key: &str, id: &str) -> bool {
        self.0.registry_id(short(key), id).is_some()
    }
    fn registry_elements(&self, key: &str) -> Vec<String> {
        self.0.registry(short(key)).map(|r| r.names().iter().map(|s| s.to_string()).collect()).unwrap_or_default()
    }
    fn block_properties(&self, block: &str) -> Vec<(String, Vec<String>)> {
        match self.0.block_by_name(block) {
            Some(b) => self.0.block_props(b).iter().map(|p| (p.name.to_string(), self.0.prop_values(p).iter().map(|v| v.to_string()).collect())).collect(),
            None => Vec::new(),
        }
    }
    fn block_has_entity(&self, block: &str) -> bool {
        self.0.default_state(block).is_some_and(|s| self.0.state(s).flags.has_block_entity())
    }
}

#[test]
fn argument_parsers_and_completions() {
    let mut failures = Vec::new();
    let mut compared = 0;
    for (name, version) in VERSIONS {
        let path = format!("{}/golden/data/{name}.args.json", env!("CARGO_MANIFEST_DIR"));
        let g: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let env = DataEnv(golem::data::get(version));
        let source = ParseSource { allows_restricted: true, allow_selectors: true, env: &env };
        for case in g["cases"].as_array().unwrap() {
            let ty = case["type"].as_str().unwrap();
            let input = case["input"].as_str().unwrap();
            let arg = argument_for(ty, &Props::None).unwrap_or_else(|| panic!("{ty}"));
            let units: Vec<u16> = input.encode_utf16().collect();
            let at = format!("{name} {ty} {input:?}");
            // The datagen lookup invents any block tag on demand (and has no tag contents); the
            // client only knows the tags the server sent. Tag inputs are not comparable here.
            let tag_input = ty == "minecraft:block_predicate" && input.starts_with('#');
            if case.get("exception").is_none() && !tag_input {
                let mut r = StringReader::new(&units);
                let ok = arg.parse(&mut r, &source).is_ok();
                if ok != case["ok"].as_bool().unwrap() || r.cursor() as u64 != case["cursor"].as_u64().unwrap() {
                    failures.push(format!("{at}: parse ok={ok} cursor={} vanilla ok={} cursor={}", r.cursor(), case["ok"], case["cursor"]));
                }
                compared += 1;
            }
            let Some(want) = case.get("suggestions") else { continue };
            let got = match arg.list_suggestions(SuggestionsBuilder::new(&units, 0), &source) {
                Suggest::Local(s) => s,
                other => {
                    failures.push(format!("{at}: suggestions {other:?}"));
                    continue;
                }
            };
            let texts: Vec<&str> = got.list.iter().map(|s| s.text.as_str()).collect();
            let want_texts: Vec<&str> = want["texts"].as_array().unwrap().iter().map(|t| t.as_str().unwrap()).collect();
            // An empty Suggestions has range 0..0 in both.
            let (ws, we) = (want["start"].as_u64().unwrap() as usize, want["end"].as_u64().unwrap() as usize);
            if texts != want_texts || (!texts.is_empty() && (got.start, got.end) != (ws, we)) {
                let show = |v: &[&str]| if v.len() > 12 { format!("{:?}… ({} total)", &v[..12], v.len()) } else { format!("{v:?}") };
                failures.push(format!("{at}: suggestions {}..{} {} vanilla {ws}..{we} {}", got.start, got.end, show(&texts), show(&want_texts)));
            }
            compared += 1;
        }
    }
    assert!(failures.is_empty(), "{} of {compared} differ:\n{}", failures.len(), failures.join("\n"));
    assert!(compared > 300, "{compared}");
}
