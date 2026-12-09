import copy
import re
import sys
import unittest
from pathlib import Path
from types import SimpleNamespace

REPO = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(REPO / "tools/atlas"))

import check  # noqa: E402
from crosswalk import PRE_STEP_HOOKS, SKIPPED_HOOKS, STATION_ORDER  # noqa: E402
from model import build_model, connector_stations, git_stamp, norm, rollup, steps_for  # noqa: E402
from util import balanced  # noqa: E402

PROBE_DIR = REPO / "tools/atlas/.cache/probe-test"  # R8

AUTH, CAPTURE, GET = "PaymentService.Authorize", "PaymentService.Capture", "PaymentService.Get"
CHARGE, CUSTOMER = "RecurringPaymentService.Charge", "CustomerService.Create"
PRE_AUTH = "PaymentMethodAuthenticationService.PreAuthenticate"


def st(status="implemented", probe="supported", reason="", pms=None):
    return {"status": status, "reason": reason, "ev": "declared", "src": {"file": "x.rs", "line": 1},
            "probe": probe, "pms": pms}


def conn(pre_steps=(), over=None):
    """A model connector: Authorize is pm-aware (pms), the other stations carry one default probe status."""
    stations = {AUTH: st(probe=None, pms={"Card": "supported", "Klarna": "not_supported"}), CAPTURE: st(), CHARGE: st()}
    stations.update(over or {})
    return {"pre_steps": list(pre_steps), "stations": stations}


C_OK = C_NO_PREAUTH = conn()
C_STUB_CAPTURE = conn(over={CAPTURE: st("stub", probe="not_implemented", reason="manual capture is not supported")})
C_PROBE_ERROR = conn(over={AUTH: st(probe=None, pms={"Card": "error"})})
C_NEEDS_CUSTOMER = conn(pre_steps=[CUSTOMER], over={CUSTOMER: st()})


def ty(tid, steps, ids=(), base=None, guest=False, missing="same", station=AUTH):
    return {"id": tid, "steps": [s if isinstance(s, dict) else {"station": s} for s in steps], "pms": ["Card"],
            "base": base, "guest": guest, "signal": {"identifiers": list(ids), "station": station, "missing": missing}}


T_AUTO = ty("onetime-auto", [AUTH])  # R31: no type steps through PaymentService.Get (a branch)
T_MANUAL = ty("onetime-manual", [AUTH, CAPTURE])
T_REPEAT = ty("repeat-cit", [AUTH], ids=["is_stored_credential"], base="onetime-auto")
T_3DS = ty("threeds", [{"station": PRE_AUTH, "optional": True}, AUTH, CAPTURE], ids=["auth_type"], base="onetime-manual")
T_GUEST = ty("guest-auto", [AUTH], guest=True)
T_MIT = ty("mit-mandate-id", [CHARGE], ids=["ConnectorMandateId"], missing="no", station=CHARGE)
REF_TRUE = {"is_stored_credential": True, "auth_type": True, "ConnectorMandateId": True}
REF_FALSE = dict.fromkeys(REF_TRUE, False)


def fake_run(fail_on=None):
    """subprocess.run stand-in for git: answers each command from a table, failing the one containing fail_on."""
    out = {"rev-parse HEAD": "0123456789abcdef0123456789abcdef01234567", "rev-parse --short HEAD": "012345678",
           "rev-parse --abbrev-ref HEAD": "feat/prism-atlas", "diff HEAD": "",
           "rev-list --left-right --count origin/main...HEAD": "3\t5"}

    def run(args, **_):
        cmd = " ".join(args[1:])
        if fail_on and fail_on in cmd:
            return SimpleNamespace(returncode=128, stdout="", stderr=f"fatal: {cmd} failed")
        return SimpleNamespace(returncode=0, stdout=out[cmd] + "\n", stderr="")
    return run


def line_at(src):
    return (REPO / src["file"]).read_text(encoding="utf-8").splitlines()[src["line"] - 1]


def probe_entry(status, sample=None, error=None):
    return {"status": status, "sample": sample, "error": error, "proto_request": None}


def flow(status="implemented", kind="Json", line=7):
    return {"status": status, "reason": "", "http_method": "POST", "kind": kind, "request_type": "X",
            "src": {"file": "x.rs", "line": line}}


def scanned(flows=None, pre_steps=None, webhooks=None):
    """A scan_connectors() connector: flows by marker, ValidationTrait hooks, IncomingWebhook {fn: src}."""
    webhooks = webhooks or {}
    return {"id": "acme", "flows": flows or {}, "pre_steps": pre_steps or {}, "webhooks": dict.fromkeys(webhooks, True),
            "webhooks_src": webhooks, "dir_files": []}


class RollupTest(unittest.TestCase):
    def test_rollup_states(self):
        self.assertEqual(rollup(C_OK, T_REPEAT, "Card", REF_TRUE)[0], "works")
        self.assertEqual(rollup(C_OK, T_REPEAT, "Card", REF_FALSE)[0], "same")
        self.assertEqual(rollup(C_STUB_CAPTURE, T_MANUAL, "Card", REF_TRUE)[0], "no")

    def test_probe_error_is_unknown_not_no(self):
        self.assertEqual(rollup(C_PROBE_ERROR, T_AUTO, "Card", REF_TRUE)[0], "unknown")

    def test_optional_step_skipped_when_absent(self):
        self.assertEqual(rollup(C_NO_PREAUTH, T_3DS, "Card", REF_TRUE)[0], "works")
        self.assertNotIn(PRE_AUTH, steps_for(C_NO_PREAUTH, T_3DS))
        self.assertNotIn(PRE_AUTH, steps_for(conn(over={PRE_AUTH: st("stub")}), T_3DS))
        self.assertEqual(steps_for(conn(over={PRE_AUTH: st()}), T_3DS)[0], PRE_AUTH)

    def test_guest_skips_customer_prestep(self):
        self.assertNotIn("CustomerService.Create", steps_for(C_NEEDS_CUSTOMER, T_GUEST))
        self.assertEqual(steps_for(C_NEEDS_CUSTOMER, T_AUTO), [CUSTOMER, AUTH])

    def test_rollup_reason_and_station(self):  # R6 (station per state), R7 (missing == "no" wording)
        self.assertEqual(rollup(C_OK, T_REPEAT, "Card", REF_TRUE), ("works", "", None))
        self.assertEqual(rollup(C_OK, T_REPEAT, "Card", REF_FALSE),
                         ("same", "is_stored_credential not read; same request as onetime-auto", AUTH))
        self.assertEqual(rollup(C_STUB_CAPTURE, T_MANUAL, "Card", REF_TRUE),
                         ("no", f"{CAPTURE}: manual capture is not supported", CAPTURE))
        self.assertEqual(rollup(C_STUB_CAPTURE, T_MANUAL, "Card", REF_TRUE, labels={CAPTURE: "Capture"})[1],
                         "Capture: manual capture is not supported")
        self.assertEqual(rollup(C_OK, T_MANUAL, "Klarna", REF_TRUE), ("no", f"{AUTH}: Klarna refused by probe", AUTH))
        self.assertEqual(rollup(C_OK, T_MANUAL, "Klarna", REF_TRUE, errors={(AUTH, "Klarna"): "nope"})[1],
                         f"{AUTH}: Klarna refused by probe — nope")  # R34: the probe's error is appended
        self.assertEqual(rollup(C_PROBE_ERROR, T_AUTO, "Card", REF_TRUE),
                         ("unknown", "probe could not confirm every step", AUTH))
        self.assertEqual(rollup(C_PROBE_ERROR, T_AUTO, "Card", REF_TRUE, errors={(AUTH, "Card"): "x" * 300})[1],
                         "probe could not confirm every step — " + "x" * 159 + "…")  # 160 chars of the error
        self.assertEqual(rollup(C_OK, T_MIT, "Card", REF_FALSE),
                         ("no", "ConnectorMandateId not handled by connector code", CHARGE))
        self.assertEqual(rollup(C_OK, ty("w", [AUTH], base="wallet-hs-decrypt"), "Card", {}),
                         ("same", "identical to wallet-hs-decrypt at prism level", AUTH))

    def test_refused_signal_is_no(self):  # R43
        t = ty("external-3ds", [AUTH], ids=["authentication_data"], base="onetime-auto")
        where = {"file": "c/transformers.rs", "line": 373}
        self.assertEqual(rollup(C_OK, t, "Card", {"authentication_data": True}, refused={"authentication_data": [where]}),
                         ("no", "connector refuses authentication_data (c/transformers.rs:373)", AUTH))
        self.assertEqual(rollup(C_OK, t, "Card", {"authentication_data": True}, refused={"authentication_data": []}),
                         ("works", "", None))  # a real read anywhere counts as read
        two = ty("x", [AUTH], ids=["a", "b"], base="onetime-auto")
        self.assertEqual(rollup(C_OK, two, "Card", {"a": True, "b": True}, refused={"a": [where], "b": []})[0], "works")
        self.assertEqual(rollup(C_OK, two, "Card", {"a": True, "b": False}, refused={"a": [where], "b": []})[0], "no")

    def test_only_supported_confirms_a_non_pm_step(self):  # R32: any other probe status is a gap, so unknown
        for probe in ("not_implemented", "not_supported", "error", None):
            self.assertEqual(rollup(conn(over={CAPTURE: st(probe=probe)}), T_MANUAL, "Card", REF_TRUE),
                             ("unknown", "probe could not confirm every step", CAPTURE), probe)


class ConnectorStationsTest(unittest.TestCase):
    def test_runtime_stub_webhook(self):  # R14, which R32 keeps for ParseEvent / HandleEvent only
        ev, keys = "EventService.ParseEvent", {"EventService.ParseEvent": "parse_event"}
        c = scanned(webhooks={"get_event_type": {"file": "x.rs", "line": 9}})
        got = connector_stations(REPO, c, {"parse_event": {"default": probe_entry("not_implemented")}}, keys)[0][ev]
        self.assertEqual((got["status"], got["ev"], got["src"]), ("stub", "ran", {"file": "x.rs", "line": 9}))
        self.assertEqual(got["reason"], "transformer returns not-implemented at runtime")
        got = connector_stations(REPO, c, {"parse_event": {"default": probe_entry("supported")}}, keys)[0][ev]
        self.assertEqual((got["status"], got["ev"]), ("implemented", "ran"))

    def test_probe_gap_on_an_implemented_flow(self):  # R32: no stub conversion; unknown, plus probe_disagrees
        keys = {AUTH: "authorize", CAPTURE: "capture"}
        c = scanned({"Authorize": flow(), "Capture": flow()})
        for got, kind in (("not_implemented", "probe_disagrees"), ("not_supported", "probe_disagrees"),
                          ("error", "impl_probe_error")):
            probe = {"authorize": {"Card": probe_entry("supported")}, "capture": {"default": probe_entry(got)}}
            stations, warns = connector_stations(REPO, c, probe, keys)
            self.assertEqual((stations[CAPTURE]["status"], stations[CAPTURE]["ev"]), ("implemented", "declared"), got)
            self.assertEqual([(w["kind"], w["station"]) for w in warns], [(kind, CAPTURE)], got)
            self.assertEqual(rollup({"pre_steps": [], "stations": stations}, T_MANUAL, "Card", REF_TRUE),
                             ("unknown", "probe could not confirm every step", CAPTURE), got)

    def test_pm_refusals_the_probe_cannot_judge(self):  # R34: (a) local flow, (b) tokenize pre-step, (c) capture
        other = probe_entry("not_supported", error="Klarna is not supported by acme")
        cases = {"local": (scanned({"Authorize": flow(kind="local")}), probe_entry("not_implemented"), ["Card", "Klarna"]),
                 "tokenize": (scanned({"Authorize": flow()}, {"should_do_payment_method_token": "conditional"}),
                              probe_entry("not_supported", error="acme only accepts a tokenized source"), ["Card", "Klarna"]),
                 "capture": (scanned({"Authorize": flow()}),
                             probe_entry("not_supported", error="Capture method not supported: automatic"), ["Card"])}
        for why, (c, card, gaps) in cases.items():
            stations, warns = connector_stations(REPO, c, {"authorize": {"Card": card, "Klarna": other}}, {AUTH: "authorize"})
            self.assertEqual(stations[AUTH]["probe_gaps"], gaps, why)
            self.assertEqual([(w["kind"], w["station"]) for w in warns], [("probe_disagrees", AUTH)], why)
            model = {"pre_steps": [], "stations": stations}
            self.assertEqual(rollup(model, T_AUTO, "Card", REF_TRUE)[0], "unknown", why)
            self.assertEqual(rollup(model, T_AUTO, "Klarna", REF_TRUE)[0], "unknown" if "Klarna" in gaps else "no", why)

    def test_plain_pm_refusal_stays_no(self):  # R34: no local flow, no tokenize pre-step, no capture in the error
        refused = probe_entry("not_supported", error="Selected payment method through acme is not supported")
        stations, warns = connector_stations(REPO, scanned({"Authorize": flow()}), {"authorize": {"Card": refused}},
                                             {AUTH: "authorize"})
        self.assertEqual((stations[AUTH]["probe_gaps"], warns), ([], []))
        self.assertEqual(rollup({"pre_steps": [], "stations": stations}, T_AUTO, "Card", REF_TRUE,
                                errors={(AUTH, "Card"): refused["error"]}),
                         ("no", f"{AUTH}: Card refused by probe — {refused['error']}", AUTH))
        tok = "PaymentMethodService.Tokenize"  # tokenizing first excuses later steps, never Tokenize's own refusals
        stations, _ = connector_stations(REPO, scanned({"PaymentMethodToken": flow()}, {"should_do_payment_method_token": "always"}),
                                         {"tokenize": {"ApplePay": refused}}, {tok: "tokenize"})
        self.assertEqual(stations[tok]["probe_gaps"], [])

    def test_disagreement_warnings(self):
        form = {"url": "https://x.test/pay", "method": "Post", "headers": {"content-type": "application/x-www-form-urlencoded"},
                "body": "a=1"}
        c = scanned({"Capture": flow(), "PSync": flow(), "Void": flow("stub", kind=None)})
        probe = {"capture": {"default": probe_entry("supported", form)},
                 "get": {"default": probe_entry("error", error="Missing required field: x")},
                 "void": {"default": probe_entry("supported", form)}}
        stations, warns = connector_stations(REPO, c, probe, {CAPTURE: "capture", GET: "get", "PaymentService.Void": "void"})
        self.assertEqual(sorted((w["kind"], w["station"]) for w in warns), [
            ("format_mismatch", CAPTURE), ("impl_probe_error", GET), ("probe_without_impl", "PaymentService.Void")])
        self.assertEqual((stations[CAPTURE]["format"], stations[GET]["status"]), ("json", "implemented"))


class GitStampTest(unittest.TestCase):
    def test_git_stamp_without_origin_main(self):
        s = git_stamp(REPO, run=fake_run(fail_on="rev-list"))
        self.assertIsNone(s["behind"]); self.assertIsNone(s["ahead"])
        self.assertEqual((s["short"], s["branch"], s["dirty"]), ("012345678", "feat/prism-atlas", False))
        self.assertEqual((git_stamp(REPO, run=fake_run())["behind"], git_stamp(REPO, run=fake_run())["ahead"]), (3, 5))
        with self.assertRaisesRegex(RuntimeError, "HEAD"):
            git_stamp(REPO, run=fake_run(fail_on="rev-parse HEAD"))


class CrosswalkTest(unittest.TestCase):
    def test_pre_step_hooks_exist_in_validation_trait(self):  # R9
        text = (REPO / "crates/types-traits/interfaces/src/connector_types.rs").read_text(encoding="utf-8")
        start = text.index("{", text.index("pub trait ValidationTrait"))
        fns = set(re.findall(r"\bfn\s+(\w+)", text[start:balanced(text, start)]))
        self.assertLessEqual(set(PRE_STEP_HOOKS) | set(SKIPPED_HOOKS), fns)


@unittest.skipUnless(PROBE_DIR.exists(), "run the probe into tools/atlas/.cache/probe-test first")
class RealModelTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.atlas, cls.details = build_model(REPO, PROBE_DIR)
        cls.conn = {c["id"]: c for c in cls.atlas["connectors"]}

    def test_every_probe_connector_joins_a_source_connector(self):
        ids = {c["id"] for c in self.atlas["connectors"]}
        warned = {w["connector"] for w in self.atlas["warnings"] if w["kind"] == "unjoined_name"}
        probe_names = {p.stem for p in PROBE_DIR.glob("*.json")}
        for name in probe_names:   # joined (normalised) or reported, never silently dropped
            self.assertTrue(norm(name) in {norm(i) for i in ids} or name in warned, name)

    def test_authenticators_are_kept_out_of_the_rollup(self):  # R22
        n = self.conn["netcetera"]
        self.assertEqual((n["kind"], n["authenticator"], n["support"], n["reasons"], n["type_steps"]),
                         ("authenticator", True, {}, {}, {}))
        self.assertEqual(n["summary"], {"works": 0, "same": 0, "no": 0, "unknown": 0})
        self.assertIn(("unprobed_authenticator", "netcetera"),
                      {(w["kind"], w["connector"]) for w in self.atlas["warnings"]})

    def test_dropped_signal_reason(self):  # R6
        s = self.conn["stripe"]
        self.assertEqual(s["support"]["repeat-cit"]["Card"], "same")
        r = s["reasons"]["repeat-cit"]["Card"]
        self.assertEqual((set(r), r["station"]), ({"text", "station"}, "PaymentService.Authorize"))
        self.assertIn("is_stored_credential", r["text"])

    def test_factcheck_r42_r43(self):
        nov = self.conn["novalnet"]
        self.assertEqual(nov["support"]["external-3ds"]["Card"], "no")
        self.assertTrue(nov["reasons"]["external-3ds"]["Card"]["text"].startswith("connector refuses authentication_data ("))
        self.assertEqual(nov["signals"]["authentication_data"]["read"], False)
        self.assertEqual(nov["signals"]["authentication_data"]["refused"], True)
        self.assertEqual(self.conn["jpmorganorbital"]["auth"]["scheme"], "multi_header")
        self.assertEqual(self.conn["stripe"]["support"]["repeat-cit"]["Card"], "same")
        for cid in ("elavon", "jpmorgan", "paypal", "worldpayraft"):
            self.assertEqual(self.conn[cid]["support"]["repeat-cit"]["Card"], "works", cid)
        # R45: refusing match arms and the not_supported( helper
        self.assertEqual(self.conn["paynearme"]["support"]["external-3ds"]["Card"], "no")
        for cid, tid in (("aci", "mit-nti"), ("aci", "mit-nt-nti"), ("authorizedotnet", "mit-nt-nti"),
                         ("barclaycard", "mit-nt-nti"), ("billwerk", "mit-nti"), ("billwerk", "mit-nt-nti"),
                         ("finix", "mit-nti"),
                         ("finix", "mit-nt-nti"), ("globalpay", "mit-nti"), ("globalpay", "mit-nt-nti"),
                         ("noon", "mit-nti"), ("noon", "mit-nt-nti"), ("trustpay", "mit-nti"), ("trustpay", "mit-nt-nti"),
                         ("worldpay", "mit-nt-nti"), ("worldpayvantiv", "mit-nt-nti"), ("worldpayxml", "mit-nti"),
                         ("worldpayxml", "mit-nt-nti")):
            self.assertEqual(self.conn[cid]["support"][tid]["Card"], "no", (cid, tid))
        # R44: bound match arms, helper names and value comparisons are reads, not refusals
        for cid, tid in (("merchante", "mit-mandate-id"), ("rapyd", "mit-mandate-id"), ("worldpayxml", "mit-mandate-id"),
                         ("nuvei", "mit-nti"), ("nuvei", "mit-nt-nti"), ("jpmorgan", "cit-nonzero-auto"),
                         ("jpmorgan", "cit-nonzero-manual")):
            self.assertFalse(self.conn[cid]["reasons"][tid]["Card"]["text"].startswith("connector refuses"), (cid, tid))

    def test_probe_gaps_are_not_no(self):  # R31 + R32
        adyen = self.conn["adyen"]["support"]
        self.assertNotEqual(adyen["onetime-manual"]["Card"], "no")
        self.assertEqual(adyen["guest-auto"]["Card"], "works")
        stubbed = {sid for c in self.atlas["connectors"] for sid, st in c["stations"].items()
                   if st["reason"] == "transformer returns not-implemented at runtime" and st["src"]}
        self.assertLessEqual(stubbed, {"EventService.ParseEvent", "EventService.HandleEvent"})
        self.assertIn(("adyen", "PaymentService.Get"),
                      {(w["connector"], w["station"]) for w in self.atlas["warnings"] if w["kind"] == "probe_disagrees"})

    def test_pm_refusals_the_probe_cannot_judge(self):  # R34 on billwerk / finix (tokenize), payhere (local), saferpay
        one_time = ("guest-auto", "guest-manual", "onetime-auto", "onetime-manual")
        for cid in ("billwerk", "finix", "payhere", "saferpay"):
            c = self.conn[cid]
            for tid, pms in c["support"].items():
                if "Card" in pms:
                    r = c["reasons"][tid]["Card"]
                    self.assertFalse(pms["Card"] == "no" and r["station"] == AUTH, (cid, tid, r))
            for tid in one_time:
                if cid == "payhere" and tid.endswith("manual"):  # payhere.rs lists Capture as not_implemented
                    self.assertEqual(c["reasons"][tid]["Card"]["station"], CAPTURE)
                else:
                    self.assertNotEqual(c["support"][tid]["Card"], "no", (cid, tid, c["reasons"][tid]["Card"]))

    def test_type_steps(self):  # R6
        steps = self.conn["paypal"]["type_steps"]["guest-auto"]
        self.assertEqual(steps[0], "MerchantAuthenticationService.CreateServerAuthenticationToken")
        self.assertNotIn("CustomerService.Create", steps)
        self.assertNotIn("CustomerService.Create", self.conn["stripe"]["type_steps"]["guest-auto"])  # always-hook
        self.assertEqual(self.conn["stripe"]["type_steps"]["onetime-auto"][0], "CustomerService.Create")

    def test_markerless_stations(self):
        s = self.conn["stripe"]["stations"]
        self.assertEqual((s["PaymentService.TokenAuthorize"]["status"], s["PaymentService.TokenAuthorize"]["src"]),
                         ("implemented", s["PaymentService.Authorize"]["src"]))
        ev = s["EventService.ParseEvent"]  # an incoming webhook: no outgoing method or format
        self.assertEqual((ev["status"], ev["ev"], ev["format"], ev["http_method"]), ("implemented", "ran", None, None))
        self.assertIn("fn get_event_type", line_at(ev["src"]))
        redirect = self.conn["fire"]["stations"]["PaymentService.VerifyRedirectResponse"]
        self.assertEqual((redirect["status"], redirect["ev"]), ("implemented", "ran"))
        self.assertIn("fn process_redirect_response", line_at(redirect["src"]))
        self.assertEqual(self.conn["worldpayvantiv"]["stations"]["EventService.HandleEvent"]["status"], "stub")  # R14
        no_hooks = next(c for c in self.atlas["connectors"] if not c["webhooks"] and not c["authenticator"])
        p = no_hooks["stations"]["EventService.ParseEvent"]
        self.assertEqual((p["status"], p["ev"], p["reason"]), ("unsupported", "declared", "no IncomingWebhook impl"))

    def test_stations(self):
        st = {s["id"]: s for s in self.atlas["stations"]}
        self.assertEqual([s["id"] for s in self.atlas["stations"]][:len(STATION_ORDER)],
                         [sid for _, sid in STATION_ORDER])
        self.assertEqual(st["DisputeService.Defend"]["phase"], "other")
        self.assertEqual(st["DisputeService.Defend"]["tests"], {"suite": None, "scenarios": []})
        self.assertEqual(st["PaymentService.Authorize"]["tests"]["suite"], "PaymentService/Authorize")
        self.assertIn("no3ds_auto_capture_credit_card", st["PaymentService.Authorize"]["tests"]["scenarios"])
        self.assertEqual(st["RefundService.Get"]["label"], "RefundService.Get")

    def test_check_passes(self):
        self.assertEqual(check.run(self.atlas, self.details.__getitem__), [])

    def test_check_catches_broken_facts(self):
        bad = copy.deepcopy(self.atlas)
        c = {x["id"]: x for x in bad["connectors"]}
        c["stripe"]["auth"]["scheme"] = "basic"
        c["stripe"]["auth_src"] = {**c["stripe"]["auth_src"], "line": 10 ** 6}
        c["adyen"]["support"]["guest-auto"]["Card"] = "maybe"
        c["paypal"]["stations"]["PaymentService.Authorize"]["src"] = None
        c["plaid"]["stations"]["PaymentService.Nope"] = {"status": "unknown", "ev": "guessed"}
        bad["warnings"].append({"kind": "vibes", "connector": None, "station": None, "detail": ""})
        failed = {f.split(":")[0] for f in check.run(bad, self.details.__getitem__)}
        self.assertEqual(failed, {"stripe_authorize", "every_src_points_into_the_repo", "every_support_value_is_a_state",
                                  "every_implemented_fact_has_src", "every_connector_station_is_known",
                                  "every_ev_is_known", "every_warning_kind_is_known"})


if __name__ == "__main__":
    unittest.main()
