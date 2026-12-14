"""Unit tests for golem-loop's budget ledger, clustering/triage and gate decision (no network, no builds).

  python3 -m unittest discover -s tools/loop/tests -v
"""
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from golemloop import config, coverage, gate, generate, triage  # noqa: E402
from golemloop.ledger import DAY, HOUR, Budget, Ledger, account_allows  # noqa: E402


class Clock:
    def __init__(self, t=1_000_000.0):
        self.t = t

    def __call__(self):
        return self.t


def cfg(**over):
    c = config.load("/nonexistent")
    for sect, vals in over.items():
        c[sect].update(vals)
    return c


ACCOUNT_OK = {"canStart": True, "nextStartDollars": 0, "starts": {"day": {"remaining": 150}, "hour": {"remaining": 50}}}


class LedgerTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.clock = Clock()
        self.led = Ledger(Path(self.tmp.name) / "ledger.jsonl", clock=self.clock)

    def tearDown(self):
        self.tmp.cleanup()

    def test_boat_rolling_day_cap(self):
        b = Budget(self.led, cfg(boat={"starts_per_24h": 10, "starts_per_hour": 40}))
        self.assertTrue(b.may_start_boats(10)[0])
        b.reserve_boats(6)
        ok, why = b.may_start_boats(5)
        self.assertFalse(ok)
        self.assertIn("24h", why)
        self.assertTrue(b.may_start_boats(4)[0])
        # the window rolls: 24h + 1s later the old starts no longer count
        self.clock.t += DAY + 1
        self.assertTrue(b.may_start_boats(10)[0])

    def test_boat_hour_cap(self):
        b = Budget(self.led, cfg(boat={"starts_per_24h": 120, "starts_per_hour": 40}))
        for _ in range(4):
            b.reserve_boats(10)
        ok, why = b.may_start_boats(1)
        self.assertFalse(ok)
        self.assertIn("hour", why)
        self.clock.t += HOUR + 1
        self.assertTrue(b.may_start_boats(40)[0])
        self.assertFalse(b.may_start_boats(81)[0])  # but the day still counts all 40

    def test_repeated_runs_share_the_cap(self):
        """A second Ledger object on the same file (another run that day) sees the first run's starts."""
        Budget(self.led, cfg()).reserve_boats(100)
        other = Budget(Ledger(self.led.path, clock=self.clock), cfg(boat={"starts_per_24h": 120, "starts_per_hour": 400}))
        self.assertFalse(other.may_start_boats(21)[0])
        self.assertTrue(other.may_start_boats(20)[0])

    def test_account_check_never_pays(self):
        self.assertTrue(account_allows(ACCOUNT_OK, 5, 30)[0])
        self.assertFalse(account_allows(dict(ACCOUNT_OK, nextStartDollars=0.03), 1, 0)[0])
        self.assertFalse(account_allows(dict(ACCOUNT_OK, canStart=False), 1, 0)[0])
        low = {"canStart": True, "nextStartDollars": 0, "starts": {"day": {"remaining": 33}, "hour": {"remaining": 50}}}
        self.assertTrue(account_allows(low, 3, 30)[0])
        self.assertFalse(account_allows(low, 4, 30)[0])
        self.assertFalse(account_allows({"starts": {}}, 1, 0)[0])
        b = Budget(self.led, cfg())
        self.assertFalse(b.may_start_boats(4, low)[0])

    def test_agent_count_and_dollars(self):
        b = Budget(self.led, cfg(agents={"per_24h": 3, "dollars_per_24h": 25.0, "dollars_per_agent": 10.0}))
        self.assertEqual(b.agent_cap(), (10.0, ""))
        self.led.append("agent_start", id="a", cap=10.0)
        # running agent counts at its cap
        self.assertEqual(self.led.dollars(), 10.0)
        self.led.append("agent_end", id="a", cost=7.5)
        self.assertEqual(self.led.dollars(), 7.5)
        self.led.append("agent_start", id="b", cap=10.0)
        self.led.append("agent_end", id="b", cost=12.0)
        cap, _ = b.agent_cap()
        self.assertAlmostEqual(cap, 5.5)  # 25 - 19.5: the last agent gets only what is left
        self.led.append("agent_start", id="c", cap=5.5)
        cap, why = b.agent_cap()
        self.assertEqual(cap, 0.0)
        self.assertIn("agent cap", why)
        self.clock.t += DAY + 1
        self.assertEqual(b.agent_cap()[0], 10.0)

    def test_dollar_cap_stops(self):
        b = Budget(self.led, cfg(agents={"per_24h": 10, "dollars_per_24h": 10.0, "dollars_per_agent": 10.0}))
        self.led.append("agent_start", id="a", cap=10.0)
        self.led.append("agent_end", id="a", cost=9.5)
        cap, why = b.agent_cap()
        self.assertEqual(cap, 0.0)
        self.assertIn("dollar cap", why)

    def test_crashed_agent_counts_at_cap_and_torn_line(self):
        self.led.append("agent_start", id="a", cap=8.0)
        with open(self.led.path, "a") as f:
            f.write('{"t": 1, "kind": "ag')  # torn write from a crash
        self.assertEqual(self.led.dollars(), 8.0)


VERIFY_OUT = """lab/tapes/_loop/c1/26.2/loop-rich-1.tape
  FAIL  ticks=900 in=100 out: 40/50 identical (0 via masks)  state: 30 ticks compared
  masked 2× chunk_batch_received.desired_chunks_per_tick (wall clock)
  first packet divergence: tick 412 (+20.600s): packet #88 differs
      vanilla: Play(UseItemOn(UseItemOn { hand: MainHand, hit: BlockHit { pos: (1, -60, 2), face: Up }, sequence: 7, world_border: false }))
      golem:   Play(UseItemOn(UseItemOn { hand: MainHand, hit: BlockHit { pos: (1, -60, 2), face: Up }, sequence: 6, world_border: false }))
      vanilla bytes: 3c00
      golem bytes:   3c00
  first state divergence: tick 415 (+20.750s): player state diverges after tick 400: pos vanilla=(1.0, 2.0, 3.0) golem=(1.0, 2.0, 3.1); delta vanilla=(0.0, 0.0, 0.0) golem=(0.0, 0.1, 0.0)
lab/tapes/_loop/c1/26.3/loop-rich-1.tape
  FAIL  ticks=900 in=100 out: 40/50 identical (0 via masks)  state: 30 ticks compared
  first packet divergence: tick 380 (+19.000s): packet #80 differs
      vanilla: Play(UseItemOn(UseItemOn { hand: MainHand, hit: BlockHit { pos: (9, -60, 2), face: Up }, sequence: 9, world_border: false }))
      golem:   Play(UseItemOn(UseItemOn { hand: MainHand, hit: BlockHit { pos: (9, -60, 2), face: Up }, sequence: 8, world_border: false }))
      vanilla bytes: 3c00
      golem bytes:   3c00
lab/tapes/_loop/c1/26.2/loop-mounts-2.tape
  FAIL  ticks=900 in=100 out: 40/50 identical (0 via masks)  state: 30 ticks compared
  first state divergence: tick 100 (+5.000s): player state diverges after tick 99: pos vanilla=(1.0, 2.0, 3.0) golem=(1.0, 2.0, 3.1); onGround vanilla=true golem=false
  first packet divergence: tick 120 (+6.000s): golem sent a packet vanilla did not: Play(Swing(Swing { hand: MainHand }))
lab/tapes/_loop/c1/26.2/loop-plain-3.tape
  PASS  ticks=1761 in=3802 out: 3357/3357 identical (27 via masks)  state: 1673 ticks compared
lab/tapes/_loop/c1/26.1.2/loop-plain-3.tape
  ERROR tape does not start with a handshake
lab/tapes/_loop/c1/26.1.2/loop-gui-4.tape
  FAIL  ticks=10 in=1 out: 1/2 identical (0 via masks)  state: 3 ticks compared
  first gui divergence: tick 50 (+2.500s): vanilla called containerInput [3, 12, 0, 0] [], golem did not
"""


class TriageTest(unittest.TestCase):
    def setUp(self):
        self.res = triage.parse_verify(VERIFY_OUT)

    def first(self, tape):
        k, tick, msg = triage.first_diff(self.res[tape])
        return k, tick, triage.signature(k, msg)

    def test_parse(self):
        self.assertEqual(len(self.res), 6)
        self.assertTrue(self.res["lab/tapes/_loop/c1/26.2/loop-plain-3.tape"]["passed"])
        self.assertFalse(self.res["lab/tapes/_loop/c1/26.2/loop-rich-1.tape"]["passed"])
        self.assertEqual(self.res["lab/tapes/_loop/c1/26.1.2/loop-plain-3.tape"]["error"], "tape does not start with a handshake")
        # the multi-line packet divergence keeps its vanilla/golem lines
        k, msg = self.res["lab/tapes/_loop/c1/26.2/loop-rich-1.tape"]["divergences"][0]
        self.assertIn("golem:   Play(UseItemOn", msg)

    def test_signatures(self):
        self.assertEqual(self.first("lab/tapes/_loop/c1/26.2/loop-rich-1.tape"), ("packet", 412, "packet:UseItemOn:sequence"))
        # the earliest divergence wins, whatever its kind
        self.assertEqual(self.first("lab/tapes/_loop/c1/26.2/loop-mounts-2.tape"), ("state", 100, "state:onGround,pos"))
        self.assertEqual(self.first("lab/tapes/_loop/c1/26.1.2/loop-gui-4.tape")[2], "gui-missing:containerInput")
        self.assertEqual(self.first("lab/tapes/_loop/c1/26.1.2/loop-plain-3.tape")[2], "error:tape does not start with a handshake")
        self.assertEqual(triage.signature("packet", "tick 5 (+1s): golem sent a packet vanilla did not: Play(Swing(Swing { hand: MainHand }))"), "extra:Swing")
        self.assertEqual(triage.signature("packet", "end of tape: golem sent a packet vanilla did not (main thread): Play(ClientTickEnd)"), "extra:ClientTickEnd")
        self.assertEqual(triage.signature("packet", "tick 5 (+1s): vanilla sent a packet golem did not: Play(PlayerAction(PlayerAction { action: StartDestroyBlock }))"),
                         "missing:PlayerAction")
        self.assertEqual(triage.signature("gui", "tick 5 (+1s): golem called anvilName [1] [], vanilla did not"), "gui-extra:anvilName")
        # numbers never make two signatures differ
        a = triage.signature("state", "tick 5 (+1s): player state diverges after tick 4: pos vanilla=(1.0, 2.0, 3.0) golem=(1.0, 2.0, 3.1)")
        b = triage.signature("state", "tick 99 (+9s): player state diverges after tick 98: pos vanilla=(7.0, 2.0, 3.0) golem=(1.5, 2.0, 3.1)")
        self.assertEqual(a, b)

    def test_type_and_fields(self):
        t, f = triage._type_and_fields("Play(MovePlayerPosRot(MovePlayerPosRot { x: 1.0, y: 2.0, rot: (1.0, 2.0), flags: Flags { on_ground: true } }))")
        self.assertEqual(t, "MovePlayerPosRot")
        self.assertEqual(sorted(f), ["flags", "rot", "x", "y"])
        self.assertEqual(triage._type_and_fields("<undecodable: eof> 00ff")[0], "undecodable")
        self.assertEqual(triage.signature("packet", "tick 1 (+0s): packet #1 differs\n      vanilla: Play(Swing(Swing { hand: MainHand }))\n      golem:   Play(UseItem(UseItem { hand: MainHand }))"),
                         "packet:Swing->UseItem")

    def test_cluster_merges_versions_and_scripts(self):
        fails = []
        for tape, r in self.res.items():
            if r["passed"]:
                continue
            k, tick, msg = triage.first_diff(r)
            p = Path(tape)
            fails.append({"script": p.stem, "version": p.parent.name, "sig": triage.signature(k, msg), "kind": k, "tick": tick, "msg": msg, "tape": tape})
        cs = triage.cluster(fails)
        self.assertEqual(len(cs), 4)
        c = cs["packet:UseItemOn:sequence"]
        self.assertEqual(c["versions"], ["26.2", "26.3"])  # one cause on two versions = one work item
        self.assertEqual(c["scripts"], ["loop-rich-1"])
        self.assertEqual(c["members"][0]["tick"], 380)  # earliest member first
        self.assertEqual(c["id"], triage.cluster_id("packet:UseItemOn:sequence"))
        self.assertIn("[26.2/26.3]", c["label"])

    def test_rerecord_classification(self):
        self.assertEqual(triage.classify_rerecord("packet:A:x", "packet:A:x"), "real")
        self.assertEqual(triage.classify_rerecord("packet:A:x", "packet:A:y"), "flaky")
        self.assertEqual(triage.classify_rerecord("packet:A:x", "PASS"), "flaky")
        self.assertEqual(triage.classify_rerecord("packet:A:x", None), "unconfirmed")

    def test_truncate(self):
        lines = ['{"meta": {"world": "flat"}}', "# c", '{"wait": 40}', '{"note": "fuzz-start"}',
                 '{"fuzz": {"seed": 5, "ticks": 1200, "gui": true}}', '{"wait": 20}']
        cut = triage.truncate_script(lines, 300)
        self.assertEqual(json.loads(cut[4])["fuzz"]["ticks"], 340)
        self.assertEqual(json.loads(cut[4])["fuzz"]["seed"], 5)
        self.assertEqual(cut[:4], lines[:4])
        self.assertIsNone(triage.truncate_script(lines, 1190))  # nothing to gain
        self.assertIsNone(triage.truncate_script(lines[:3], 10))  # no fuzz step


class GateDecisionTest(unittest.TestCase):
    GOOD = {"changed": ["crates/client/src/interact/use.rs"], "protected": [], "held": [], "tapes_modified": [], "build_ok": True,
            "new_failing": {"a.tape": True, "b.tape": True}, "corpus_failed": [], "corpus_count": 271, "tests_ok": True}

    def d(self, **over):
        return gate.decide({**self.GOOD, **over})

    def test_accept(self):
        self.assertEqual(self.d()[0], "accept")

    def test_rejects(self):
        self.assertEqual(self.d(changed=[])[0], "reject")
        self.assertEqual(self.d(build_ok=False)[0], "reject")
        v, why = self.d(new_failing={"a.tape": True, "b.tape": False})
        self.assertEqual(v, "reject")
        self.assertIn("still fail", why)
        v, why = self.d(corpus_failed=["lab/tapes/26.2/combat.tape"])
        self.assertEqual(v, "reject")
        self.assertIn("regression", why)
        self.assertEqual(self.d(tests_ok=False)[0], "reject")
        self.assertEqual(self.d(new_failing={})[0], "reject")
        self.assertEqual(self.d(corpus_count=0)[0], "reject")

    def test_flags_beat_everything(self):
        self.assertEqual(self.d(protected=["crates/verify/src/main.rs"])[0], "flag")
        self.assertEqual(self.d(tapes_modified=["lab/tapes/26.2/x.tape"])[0], "flag")
        self.assertEqual(self.d(held=["crates/sim/src/a.rs"])[0], "flag")
        # even a passing gate does not land a verifier change
        self.assertEqual(self.d(protected=["crates/verify/src/main.rs"], corpus_failed=[])[0], "flag")

    def test_protected_patterns(self):
        c = config.load(Path(__file__).resolve().parent.parent / "budget.toml")
        paths = ["crates/verify/src/main.rs", "recorder/src/golem/rec/Hooks.java", "lab/tapes/26.2/combat.jsonl", "crates/menu/golden/x.json",
                 "crates/client/data/entity_facts_26.2.txt", "crates/client/src/interact/mod.rs", "crates/sim/src/player/player.rs",
                 "lab/record", "tools/loop/golemloop/gate.py", "golem/src/tape/mod.rs", "x/y.tape"]
        prot, held = gate.classify_paths(paths, c["land"]["protected"], ["crates/sim/**"])
        self.assertEqual(prot, sorted(["crates/verify/src/main.rs", "recorder/src/golem/rec/Hooks.java", "lab/tapes/26.2/combat.jsonl",
                                       "crates/menu/golden/x.json", "crates/client/data/entity_facts_26.2.txt", "lab/record",
                                       "tools/loop/golemloop/gate.py", "x/y.tape"]))
        self.assertEqual(held, ["crates/sim/src/player/player.rs"])

    def test_manifest(self):
        self.assertEqual(gate.manifest_changes({"a": (1, 2), "b": (3, 4)}, {"a": (1, 2), "b": (3, 5)}), ["b"])
        self.assertEqual(gate.manifest_changes({"a": (1, 2)}, {}), ["a"])
        self.assertEqual(gate.manifest_changes({"a": (1, 2)}, {"a": (1, 2), "new": (0, 0)}), [])


class GenerateTest(unittest.TestCase):
    def test_deterministic_and_steered(self):
        cov = coverage.Coverage()
        a = generate.generate(123456, cov)
        self.assertEqual(a, generate.generate(123456, cov))
        self.assertNotEqual(a[2], generate.generate(123457, cov)[2])
        meta = json.loads(a[2][0])["meta"]
        self.assertEqual(meta["gen"]["seed"], 123456)
        self.assertEqual(meta["gen"]["version"], generate.GEN_VERSION)
        self.assertIn('{"note": "fuzz-start"}', a[2])
        # a family whose features are well covered is picked less often
        heavy = coverage.Coverage(families={"rich": 1000, "stations": 1000, "redstone": 1000, "plain": 1000})
        fams = [generate.generate(s, heavy)[1] for s in range(200)]
        self.assertGreater(fams.count("mounts"), 150)
        # and uncovered items are preferred
        cov2 = coverage.Coverage({f"item:{generate._id(i)}": 50 for i in generate.ITEMS if generate._id(i) != "spyglass"})
        hits = sum(any("spyglass" in l for l in generate.generate(s, cov2, "rich")[2]) for s in range(30))
        self.assertGreater(hits, 25)

    def test_script_features(self):
        lines = generate.generate(42, coverage.Coverage(), "stations")[2]
        f = coverage.script_features(lines)
        self.assertIn("family:stations", f)
        self.assertIn("world:flat", f)
        self.assertIn("fuzz:rich", f)
        self.assertTrue(any(x.startswith("block:") for x in f))
        self.assertTrue(any(x.startswith("item:") for x in f))


if __name__ == "__main__":
    unittest.main()
