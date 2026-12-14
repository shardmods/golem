//! Replays `golden/data/<version>.json`, produced by `golden/Golden.java` from the real game
//! classes, and requires bit-for-bit agreement.

use golem::wire::Wr;
use golem_auth::chat::chain::{sha256_with_rsa_verify, signature_payload, SignedMessageEncoder, SignedMessageLink};
use golem_auth::chat::*;
use golem_auth::command::{BuiltinArgument, CommandTree, Env, NodeKind, PacketNode, ParseSource, SignableArgument, StringKind};
use golem_auth::keys::{parse_private_key_pem, parse_public_key_der, parse_public_key_pem, ProfileKeyPair, ProfilePublicKeyData, ServicesKeySet};
use golem_auth::util::{hex, parse_uuid, unhex, Instant};
use golem_auth::{wire, Version};
use serde_json::Value;
use sha2::{Digest, Sha256};

const VERSIONS: [(&str, Version); 3] = [("26.1.2", Version::V26_1), ("26.2", Version::V26_2), ("26.3", Version::V26_3)];

fn load(name: &str) -> Value {
    let path = format!("{}/golden/data/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))).unwrap()
}

/// Signatures are either 512 hex digits or `#<id>` (synthetic: 8 × SHA-256(be32(id) ‖ be32(block))).
fn sig(v: &Value) -> MessageSignature {
    let s = v.as_str().expect("signature string");
    if let Some(id) = s.strip_prefix('#') {
        let id: u32 = id.parse().unwrap();
        let mut b = [0u8; 256];
        for block in 0..8u32 {
            let mut h = Sha256::new();
            h.update(id.to_be_bytes());
            h.update(block.to_be_bytes());
            b[block as usize * 32..][..32].copy_from_slice(&h.finalize());
        }
        MessageSignature(b)
    } else {
        MessageSignature::from_slice(&unhex(s).unwrap()).unwrap()
    }
}
fn opt_sig(v: &Value) -> Option<MessageSignature> {
    (!v.is_null()).then(|| sig(v))
}
fn sigs(v: &Value) -> Vec<MessageSignature> {
    v.as_array().unwrap().iter().map(sig).collect()
}
fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_else(|| panic!("missing string {k} in {v}"))
}
fn uuid(v: &Value, k: &str) -> u128 {
    parse_uuid(s(v, k)).unwrap()
}
fn digest(entries: &[Option<MessageSignature>]) -> String {
    let mut h = Sha256::new();
    for e in entries {
        match e {
            Some(s) => h.update(s.0),
            None => h.update([0u8]),
        }
    }
    hex(&h.finalize())
}
fn update_of(v: &Value) -> LastSeenUpdate {
    let a = unhex(s(v, "acknowledged")).unwrap();
    LastSeenUpdate { offset: v["offset"].as_i64().unwrap() as i32, acknowledged: [a[0], a[1], a[2]], checksum: v["checksum"].as_i64().unwrap() as i8 }
}
fn self_key_pair(keys: &Value) -> ProfileKeyPair {
    ProfileKeyPair::from_certificates_response(s(keys, "certificates_response")).unwrap().unwrap()
}
fn key_data(v: &Value) -> ProfilePublicKeyData {
    ProfilePublicKeyData {
        expires_at: Instant::from_millis(v["expires_at_millis"].as_i64().unwrap()),
        key_der: unhex(s(v, "public_der")).unwrap(),
        key_signature: unhex(s(v, "key_signature")).unwrap(),
    }
}

#[test]
fn keys_and_session_update() {
    for (name, _) in VERSIONS {
        let g = load(name);
        let keys = &g["keys"];
        let me = &keys["self"];
        let kp = self_key_pair(keys);

        // PEM parsing and DER re-encoding match Crypt + PublicKey.getEncoded().
        assert_eq!(hex(&kp.public_key.key_der), s(me, "public_der"));
        assert_eq!(hex(&parse_public_key_pem(s(me, "public_pem")).unwrap().1), s(me, "public_der"));
        assert_eq!(parse_private_key_pem(s(me, "private_pem")).unwrap(), *kp.private_key());
        assert_eq!(hex(&kp.public_key.key_signature), s(me, "key_signature"));
        assert_eq!(kp.public_key.expires_at, Instant::parse(s(me, "expires_at")).unwrap());
        assert_eq!(kp.public_key.expires_at.to_millis(), me["expires_at_millis"].as_i64().unwrap());
        assert_eq!(kp.refreshed_after, Instant::parse(s(me, "refreshed_after")).unwrap());

        // The services key set validates exactly what ProfilePublicKey.createValidated accepts.
        let services = ServicesKeySet::from_public_keys_response(s(keys, "publickeys_response")).unwrap();
        assert!(services.can_validate_profile_keys());
        assert_eq!(hex(&parse_public_key_der(&unhex(s(keys, "services_public_der")).unwrap()).unwrap().1), s(keys, "services_public_der"));
        assert!(kp.public_key.validate_signature(&services, uuid(me, "profile_id")));
        for other in keys["others"].as_array().unwrap() {
            let data = ProfilePublicKeyData {
                expires_at: Instant::parse(s(other, "expires_at")).unwrap(),
                key_der: unhex(s(other, "public_der")).unwrap(),
                key_signature: unhex(s(other, "key_signature")).unwrap(),
            };
            assert_eq!(data.expires_at.to_millis(), other["expires_at_millis"].as_i64().unwrap(), "{name} millis floor");
            assert!(data.validate_signature(&services, uuid(other, "profile_id")));
            assert!(!data.validate_signature(&ServicesKeySet::empty(), uuid(other, "profile_id")));
        }
        for case in keys["validation_cases"].as_array().unwrap() {
            assert_eq!(key_data(case).validate_signature(&services, uuid(case, "profile_id")), case["valid"].as_bool().unwrap());
        }

        // ServerboundChatSessionUpdatePacket bytes.
        let mut chat = ChatClient::new(Version::V26_3, uuid(me, "profile_id"), services);
        chat.on_login(true, true);
        let update = chat.set_key_pair_with_session(&kp, uuid(keys, "session_id")).unwrap();
        let mut w = Wr::new();
        wire::write_chat_session_update(&mut w, &update);
        assert_eq!(hex(&w.buf), s(keys, "session_update_packet"), "{name} session update");
        // Same key pair again: nothing to send.
        assert!(chat.set_key_pair_with_session(&kp, 7).is_none());
        // And the reader round-trips it.
        let back = wire::read_remote_chat_session(&mut golem::wire::Rd::new(&w.buf)).unwrap();
        assert_eq!(back.session_id, update.session_id);
        assert_eq!(back.public_key, kp.public_key.clone_millis());
    }
}

trait CloneMillis {
    fn clone_millis(&self) -> Self;
}
impl CloneMillis for ProfilePublicKeyData {
    /// The wire only carries milliseconds.
    fn clone_millis(&self) -> Self {
        ProfilePublicKeyData { expires_at: Instant::from_millis(self.expires_at.to_millis()), ..self.clone() }
    }
}

#[test]
fn signed_message_chain() {
    for (name, _) in VERSIONS {
        let g = load(name);
        let chain = &g["chain"];
        let kp = self_key_pair(&g["keys"]);
        let (profile, session) = (uuid(chain, "profile_id"), uuid(chain, "session_id"));
        let mut encoder = SignedMessageEncoder::new(profile, session, kp.private_key().clone());
        let public = kp.public_key.rsa_key().unwrap();
        for step in chain["steps"].as_array().unwrap() {
            let content = s(step, "content");
            assert_eq!(hex(&content.encode_utf16().flat_map(|u| u.to_be_bytes()).collect::<Vec<u8>>()), s(step, "content_utf16"));
            let ts = Instant::from_millis(step["timestamp_millis"].as_i64().unwrap());
            let salt = step["salt"].as_i64().unwrap();
            let seen = sigs(&step["last_seen"]);
            let link = SignedMessageLink { index: step["index"].as_i64().unwrap() as i32, sender: profile, session_id: session };
            assert_eq!(encoder.next_link(), Some(link));
            let payload = signature_payload(&link, content, ts, salt, &seen);
            assert_eq!(hex(&payload), s(step, "payload"), "{name} payload #{}", link.index);
            let signature = encoder.pack(content, ts, salt, &seen).unwrap();
            assert_eq!(hex(&signature.0), s(step, "signature"), "{name} signature #{}", link.index);
            assert!(sha256_with_rsa_verify(&public, &payload, &signature.0));
            assert_eq!(compute_checksum(&seen) as i64, step["last_seen_checksum"].as_i64().unwrap());
        }
    }
}

#[test]
fn chain_index_exhaustion() {
    let link = SignedMessageLink { index: i32::MAX - 1, sender: 1, session_id: 2 };
    let last = link.advance().unwrap();
    assert_eq!(last.index, i32::MAX);
    assert!(last.advance().is_none());
    assert!(last.is_descendant_of(&link) && !link.is_descendant_of(&last) && !link.is_descendant_of(&link));
    assert!(!SignedMessageLink { session_id: 3, ..last }.is_descendant_of(&link));
}

#[test]
fn last_seen_tracker() {
    for (name, _) in VERSIONS {
        let g = load(name);
        for (si, script) in g["tracker"]["scripts"].as_array().unwrap().iter().enumerate() {
            let mut t = LastSeenMessagesTracker::default();
            for (i, op) in script.as_array().unwrap().iter().enumerate() {
                let at = format!("{name} tracker script {si} op {i}");
                match s(op, "op") {
                    "add" => assert_eq!(t.add_pending(&sig(&op["sig"]), op["shown"].as_bool().unwrap()), op["result"].as_bool().unwrap(), "{at}"),
                    "ignore" => t.ignore_pending(&sig(&op["sig"])),
                    "update" => {
                        let (seen, update) = t.generate_and_apply_update();
                        assert_eq!(update, update_of(&op["update"]), "{at}");
                        assert_eq!(seen.len() as i64, op["last_seen_count"].as_i64().unwrap(), "{at}");
                        let wrapped: Vec<Option<MessageSignature>> = seen.iter().copied().map(Some).collect();
                        assert_eq!(digest(&wrapped), s(op, "last_seen_digest"), "{at}");
                        assert_eq!(update.acknowledged.iter().map(|b| b.count_ones()).sum::<u32>() as usize, seen.len());
                    }
                    "clear_offset" => assert_eq!(t.get_and_clear_offset() as i64, op["result"].as_i64().unwrap(), "{at}"),
                    other => panic!("{other}"),
                }
                assert_eq!(t.offset() as i64, op["offset_after"].as_i64().unwrap(), "{at}");
            }
        }
        let mut zero_cases = 0;
        for c in g["tracker"]["checksums"].as_array().unwrap() {
            assert_eq!(compute_checksum(&sigs(&c["entries"])) as i64, c["checksum"].as_i64().unwrap());
            zero_cases += c["raw_zero"].as_bool().unwrap() as usize;
        }
        assert!(zero_cases > 0, "golden must cover the checksum 0 → 1 rule");
    }
}

#[test]
fn message_signature_cache() {
    for (name, _) in VERSIONS {
        let g = load(name);
        for (si, script) in g["cache"]["scripts"].as_array().unwrap().iter().enumerate() {
            let mut cache = MessageSignatureCache::new(script["capacity"].as_u64().unwrap() as usize);
            for (i, op) in script["ops"].as_array().unwrap().iter().enumerate() {
                let at = format!("{name} cache script {si} op {i}");
                match s(op, "op") {
                    "push" => cache.push(&sigs(&op["last_seen"]), opt_sig(&op["sig"]).as_ref()),
                    "pack" => {
                        let signature = sig(&op["sig"]);
                        let id = cache.pack(&signature);
                        assert_eq!(id as i64, op["result"].as_i64().unwrap(), "{at}");
                        if id >= 0 {
                            assert_eq!(cache.unpack(id), Some(signature));
                        }
                    }
                    other => panic!("{other}"),
                }
                assert_eq!(digest(cache.entries()), s(op, "entries_digest"), "{at}");
            }
        }
    }
}

fn tree_of(v: &Value) -> CommandTree {
    let nodes = v["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| {
            let kind = match s(n, "type") {
                "root" => NodeKind::Root,
                "literal" => NodeKind::Literal(s(n, "name").to_owned()),
                "argument" => {
                    let a = &n["arg"];
                    let parser = match s(a, "parser") {
                        "minecraft:message" => BuiltinArgument::Message,
                        "brigadier:bool" => BuiltinArgument::Bool,
                        "brigadier:string" => BuiltinArgument::String(match s(a, "kind") {
                            "SINGLE_WORD" => StringKind::SingleWord,
                            "QUOTABLE_PHRASE" => StringKind::QuotablePhrase,
                            "GREEDY_PHRASE" => StringKind::GreedyPhrase,
                            k => panic!("{k}"),
                        }),
                        "brigadier:integer" => BuiltinArgument::Integer { min: a["min"].as_i64().unwrap() as i32, max: a["max"].as_i64().unwrap() as i32 },
                        "brigadier:long" => BuiltinArgument::Long { min: a["min"].as_i64().unwrap(), max: a["max"].as_i64().unwrap() },
                        "brigadier:float" => BuiltinArgument::Float { min: a["min"].as_f64().unwrap() as f32, max: a["max"].as_f64().unwrap() as f32 },
                        "brigadier:double" => BuiltinArgument::Double { min: a["min"].as_f64().unwrap(), max: a["max"].as_f64().unwrap() },
                        p => panic!("{p}"),
                    };
                    NodeKind::Argument { name: s(n, "name").to_owned(), parser: Box::new(parser), suggestions: None }
                }
                t => panic!("{t}"),
            };
            PacketNode {
                kind,
                executable: n["executable"].as_bool().unwrap(),
                restricted: n["restricted"].as_bool().unwrap(),
                children: n["children"].as_array().unwrap().iter().map(|c| c.as_u64().unwrap() as usize).collect(),
                redirect: n.get("redirect").and_then(Value::as_u64).map(|r| r as usize),
            }
        })
        .collect();
    CommandTree::from_packet(nodes, v["root"].as_u64().unwrap() as usize).unwrap()
}

/// The built-in registries, as the real game has them when the golden data is generated.
struct DataEnv(&'static golem::data::GameData);
impl Env for DataEnv {
    fn registry_contains(&self, key: &str, id: &str) -> bool {
        self.0.registry_id(key.strip_prefix("minecraft:").unwrap_or(key), id).is_some()
    }
}

fn signable_of(v: &Value) -> Vec<SignableArgument> {
    v["signable"].as_array().unwrap().iter().map(|a| SignableArgument { name: s(a, "name").to_owned(), value: s(a, "value").to_owned() }).collect()
}

#[test]
fn signable_commands() {
    for (name, version) in VERSIONS {
        let g = load(name);
        let tree = tree_of(&g["commands"]["tree"]);
        let (mut signed, mut unsupported) = (0, 0);
        for case in g["commands"]["cases"].as_array().unwrap() {
            let command = s(case, "command");
            for (source, allows_restricted, allow_selectors) in [("normal", true, false), ("restricted_denied", false, false), ("selectors", true, true)] {
                let expect = &case[source];
                let env = DataEnv(golem::data::get(version));
                let got = tree.parse(command, &ParseSource { allows_restricted, allow_selectors, env: &env });
                let at = format!("{name} {source} {command:?}");
                if allow_selectors && command.contains('[') {
                    unsupported += 1;
                }
                assert_eq!(got.signable_arguments, signable_of(expect), "{at}");
                assert_eq!(got.valid, expect["valid"].as_bool().unwrap(), "{at} valid");
                assert_eq!(got.cursor as u64, expect["cursor"].as_u64().unwrap(), "{at} cursor");
                assert_eq!(got.errors as u64, expect["errors"].as_u64().unwrap(), "{at} errors");
                signed += !got.signable_arguments.is_empty() as usize;
            }
        }
        assert!(signed > 80, "{signed}");
        assert!(unsupported >= 1, "selector-option cases present: {unsupported}");
    }
}

fn packed_list(v: &Value) -> Vec<PackedSignature> {
    v.as_array().unwrap().iter().map(|e| if e.is_number() { PackedSignature::Id(e.as_i64().unwrap() as i32) } else { PackedSignature::Full(sig(e)) }).collect()
}

#[test]
fn full_session_simulations() {
    for (name, version) in VERSIONS {
        let g = load(name);
        let keys = &g["keys"];
        let kp = self_key_pair(keys);
        let services = ServicesKeySet::from_public_keys_response(s(keys, "publickeys_response")).unwrap();
        let tree = tree_of(&g["commands"]["tree"]);
        for sim in g["sims"].as_array().unwrap() {
            let sim_name = s(sim, "name");
            let mut chat = ChatClient::new(version, uuid(sim, "profile_id"), services.clone());
            let mut counts = std::collections::BTreeMap::<String, usize>::new();
            for (i, e) in sim["events"].as_array().unwrap().iter().enumerate() {
                let at = format!("{name} sim {sim_name} event {i} ({})", s(e, "op"));
                let x = &e["expect"];
                let mut w = Wr::new();
                let mut tally = s(e, "op").to_owned();
                match s(e, "op") {
                    "login" => {
                        let online = e["online_mode"].as_bool().unwrap();
                        assert_eq!(chat.on_login(online, e["enforces_secure_chat"].as_bool().unwrap()), online);
                        assert_eq!(chat.enforces_secure_chat(), sim["enforces_secure_chat"].as_bool().unwrap());
                    }
                    "player_info" => {
                        let id = uuid(e, "uuid");
                        chat.player_added(id);
                        let session = (!e["session"].is_null()).then(|| RemoteChatSessionData { session_id: uuid(&e["session"], "session_id"), public_key: key_data(&e["session"]) });
                        let ok = chat.player_chat_session(id, session.as_ref());
                        assert_eq!(ok, e.get("valid").and_then(Value::as_bool).unwrap_or(false), "{at}");
                        assert_eq!(chat.player_has_verifiable_chat(id), ok);
                    }
                    "set_key_pair" => {
                        let data = ProfilePublicKeyData {
                            expires_at: Instant::parse(s(e, "expires_at")).unwrap(),
                            key_der: kp.public_key.key_der.clone(),
                            key_signature: unhex(s(e, "key_signature")).unwrap(),
                        };
                        let refreshed = ProfileKeyPair::new(kp.private_key().clone(), data, Instant::parse(s(e, "refreshed_after")).unwrap()).unwrap();
                        let update = chat.set_key_pair_with_session(&refreshed, uuid(e, "session_id")).expect("a different key pair starts a new session");
                        // Offering the very same pair again changes nothing.
                        assert!(chat.set_key_pair_with_session(&refreshed, 99).is_none());
                        assert_eq!(chat.session_id(), Some(uuid(e, "session_id")));
                        wire::write_chat_session_update(&mut w, &update);
                        assert_eq!(hex(&w.buf), s(x, "packet"), "{at}");
                    }
                    "chat" => {
                        let p = chat.sign_chat(s(e, "content"), Instant::from_millis(e["now_millis"].as_i64().unwrap()), e["salt"].as_i64().unwrap());
                        assert_eq!(p.signature, opt_sig(&x["signature"]), "{at} signature");
                        assert_eq!(p.last_seen, update_of(&x["update"]), "{at} update");
                        wire::write_chat(&mut w, &p);
                        assert_eq!(hex(&w.buf), s(x, "packet"), "{at} packet");
                        tally += if p.signature.is_some() { ":signed" } else { ":unsigned" };
                    }
                    "command" => {
                        let p = chat.sign_command(&tree, s(e, "command"), &ParseSource::bare(true, false), Instant::from_millis(e["now_millis"].as_i64().unwrap()), e["salt"].as_i64().unwrap()).unwrap();
                        let signed = wire::write_command(&mut w, &p);
                        assert_eq!(if signed { "signed" } else { "unsigned" }, s(x, "kind"), "{at}");
                        if let CommandPacket::Signed(sc) = &p {
                            let want: Vec<(String, MessageSignature)> = x["argument_signatures"].as_array().unwrap().iter().map(|a| (s(a, "name").to_owned(), sig(&a["signature"]))).collect();
                            assert_eq!(sc.argument_signatures, want, "{at}");
                            assert_eq!(sc.last_seen, update_of(&x["update"]), "{at}");
                            tally += if want.is_empty() { ":signed_packet_no_signatures" } else { ":signed" };
                        }
                        assert_eq!(hex(&w.buf), s(x, "packet"), "{at} packet");
                    }
                    "player_chat" => {
                        let packet = InboundPlayerChat {
                            global_index: e["global_index"].as_i64().unwrap() as i32,
                            sender: uuid(e, "sender"),
                            index: e["index"].as_i64().unwrap() as i32,
                            signature: opt_sig(&e["signature"]),
                            content: s(e, "content").to_owned(),
                            timestamp_millis: e["timestamp_millis"].as_i64().unwrap(),
                            salt: e["salt"].as_i64().unwrap(),
                            last_seen: packed_list(&e["last_seen"]),
                            unsigned_content: e["unsigned_content"].as_str().map(|t| t.as_bytes().to_vec()),
                            filter_mask: match s(e, "filter") {
                                "pass" => FilterMask::PassThrough,
                                "full" => FilterMask::FullyFiltered,
                                _ => FilterMask::PartiallyFiltered(vec![2]),
                            },
                        };
                        let ctx = ReceiveContext {
                            received: Instant::from_millis(e["received_millis"].as_i64().unwrap()),
                            only_show_secure_chat: e["only_show_secure"].as_bool().unwrap(),
                            sender_blocked: e["blocked"].as_bool().unwrap(),
                            sender_friend_only_restricted: e["friend_only_restricted"].as_bool().unwrap(),
                            can_receive_player_messages: e["can_receive_player_messages"].as_bool().unwrap(),
                        };
                        let (outcome, ack) = match chat.on_player_chat(&packet, &ctx) {
                            Ok(r) => (
                                match r.disposition {
                                    ChatDisposition::Shown => "shown".to_owned(),
                                    ChatDisposition::Hidden => "hidden".to_owned(),
                                    ChatDisposition::ValidationError => "error".to_owned(),
                                },
                                r.ack,
                            ),
                            Err(d) => (format!("disconnect:{}", d.translation_key()), None),
                        };
                        assert_eq!(outcome, s(x, "outcome"), "{at}");
                        assert_eq!(ack.map(i64::from), x["ack"].as_i64(), "{at} ack");
                        if let Some(offset) = ack {
                            wire::write_chat_ack(&mut w, offset);
                            assert_eq!(hex(&w.buf), s(x, "ack_packet"), "{at}");
                            tally += ":ack";
                        }
                        assert_eq!(chat.pending_offset() as i64, x["offset_after"].as_i64().unwrap(), "{at} offset");
                        tally += &format!(":{}", outcome.split('.').next_back().unwrap());
                    }
                    "delete_chat" => {
                        let packed = match e.get("id").and_then(Value::as_i64) {
                            Some(id) => PackedSignature::Id(id as i32),
                            None => PackedSignature::Full(sig(&e["signature"])),
                        };
                        match chat.on_delete_chat(&packed) {
                            Ok(signature) => {
                                assert_eq!(s(x, "outcome"), "ok", "{at}");
                                assert_eq!(signature, sig(&x["signature"]), "{at}");
                            }
                            Err(d) => assert_eq!(format!("disconnect:{}", d.translation_key()), s(x, "outcome"), "{at}"),
                        }
                    }
                    "flush_ack" => assert_eq!(chat.on_configuration_start().map(i64::from), x["ack"].as_i64(), "{at}"),
                    other => panic!("{other}"),
                }
                *counts.entry(tally).or_default() += 1;
            }
            // The scripts must actually exercise the interesting paths.
            let has = |k: &str| counts.get(k).copied().unwrap_or(0) > 0;
            assert!(has("player_chat:shown") && has("player_chat:hidden") && has("player_chat:error") && has("player_chat:bad_chat_index"), "{sim_name}: {counts:?}");
            if sim["signed"].as_bool().unwrap() {
                assert!(has("chat:signed") && has("command:signed") && has("command") && !has("chat:unsigned"), "{sim_name}: {counts:?}");
            } else {
                assert!(has("chat:unsigned") && has("command:signed_packet_no_signatures") && !has("chat:signed"), "{sim_name}: {counts:?}");
            }
        }
    }
}

#[test]
fn authlib_join_body_and_error_mapping() {
    use golem_auth::services::{join_request_body, read_service_response, AuthenticationError};
    use golem_auth::http::HttpResponse;
    use golem_auth::Secret;
    for (name, _) in VERSIONS {
        let g = load(name);
        let a = &g["authlib"];
        for j in a["join_bodies"].as_array().unwrap() {
            let body = join_request_body(&Secret::new(s(j, "access_token")), uuid(j, "profile_id"), s(j, "server_id"));
            assert_eq!(hex(&body), s(j, "body_hex"), "{name} join body");
        }
        for e in a["http_errors"].as_array().unwrap() {
            let status = e["status"].as_u64().unwrap() as u16;
            let response = HttpResponse::json(status, e["body"].as_str().unwrap_or(""));
            let err = read_service_response("https://example.invalid/x", Ok(response)).unwrap_err();
            assert_eq!(err.message(), s(e, "client_message"), "{name} {e}");
            let (class, message) = match err.to_authentication_error() {
                AuthenticationError::Unavailable => ("AuthenticationUnavailableException", None),
                AuthenticationError::InvalidCredentials(m) => ("InvalidCredentialsException", Some(m)),
                AuthenticationError::InsufficientPrivileges(m) => ("InsufficientPrivilegesException", Some(m)),
                AuthenticationError::UserBanned => ("UserBannedException", None),
                AuthenticationError::ForcedUsernameChange => ("ForcedUsernameChangeException", None),
                AuthenticationError::Other(m) => ("AuthenticationException", Some(m)),
            };
            assert_eq!(class, s(e, "exception"), "{name} {e}");
            if let Some(m) = message {
                assert_eq!(Some(m.as_str()), e["message"].as_str(), "{name} {e}");
            }
        }
    }
}
