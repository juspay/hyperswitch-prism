import sys
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(REPO / "tools/atlas"))

from catalog import derive_patch, discover, load_catalog, validate  # noqa: E402
from scan_protos import load_protos, shape_signals  # noqa: E402
from scan_tests import load_e2e_catalog, load_suites  # noqa: E402

CAT = SUITES = PROTOS = E2E = STATIONS = None  # real-repo reads, set once in setUpClass
AUTHN = "PaymentMethodAuthenticationService"


def line_at(src):
    return (REPO / src["file"]).read_text(encoding="utf-8").splitlines()[src["line"] - 1]


def sig(i, kind, field=None, value=None, station="PaymentService.Authorize"):
    return {"id": i, "label": i, "kind": kind, "field": field, "value": value, "station": station,
            "src": {"file": "x.proto", "line": 1}}


def stations(t):
    return [s["station"] for s in t["steps"]]


class CatalogTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        global CAT, SUITES, PROTOS, E2E, STATIONS
        CAT, SUITES, PROTOS, E2E = load_catalog(REPO), load_suites(REPO), load_protos(REPO), load_e2e_catalog(REPO)
        STATIONS = {r["id"] for r in PROTOS["rpcs"]}

    def test_catalog_ids_in_order(self):
        self.assertEqual([t["id"] for t in CAT][:4], ["guest-auto","guest-manual","onetime-auto","onetime-manual"])
        self.assertEqual(len(CAT), 20)
        self.assertEqual([t["id"] for t in CAT][4:], [
            "cit-nonzero-manual", "cit-nonzero-auto", "cit-zero-auto", "cit-zero-manual", "repeat-cit",
            "mit-mandate-id", "mit-nti", "mit-nt-nti", "incremental-auth", "partial-capture", "overcapture", "threeds",
            "external-3ds", "wallet-connector-decrypt", "wallet-hs-decrypt", "wallet-merchant-decrypt"])

    def test_validation_rejects_bad_base(self):
        with self.assertRaisesRegex(ValueError, "base"): validate([{**CAT[2], "base": "nope"}], STATIONS)

    def test_validation_rejects(self):
        g = CAT[0]  # guest-auto: steps Authorize, Get; base null
        cases = {"duplicate type id 'guest-auto'": [g, g],
                 "unknown family 'bnpl'": [{**g, "family": "bnpl"}],
                 "'PaymentService.Nope' is not an RPC":
                     [{**g, "steps": g["steps"] + [{"station": "PaymentService.Nope"}]}],
                 "signal.station 'PaymentService.Capture'":
                     [{**g, "signal": {**g["signal"], "station": "PaymentService.Capture"}}],
                 "signal.missing 'partial'": [{**g, "signal": {**g["signal"], "missing": "partial"}}],
                 "side_steps": [{**g, "side_steps": ["teleport"]}]}
        for error, types in cases.items():
            with self.subTest(error), self.assertRaisesRegex(ValueError, error):
                validate(types, STATIONS)

    def test_entries(self):
        t = {x["id"]: x for x in CAT}
        self.assertEqual([i for i, x in t.items() if x["guest"]], ["guest-auto", "guest-manual"])
        for g in ("guest-auto", "guest-manual"):  # R4: inferred, every regression scenario has a customer
            self.assertEqual((t[g]["derived_from"], t[g]["patch"]), (None, {"customer": None}))
            self.assertIn("customer", t[g]["note"])
        self.assertEqual(stations(t["onetime-manual"]),
                         ["PaymentService.Authorize", "PaymentService.Capture", "PaymentService.Get"])
        self.assertEqual(t["threeds"]["steps"], [
            {"station": f"{AUTHN}.PreAuthenticate", "optional": True},
            {"station": f"{AUTHN}.Authenticate", "optional": True},
            {"station": f"{AUTHN}.PostAuthenticate", "optional": True},
            {"station": "PaymentService.Authorize"}, {"station": "PaymentService.Capture"},
            {"station": "PaymentService.Get"}])
        self.assertEqual(t["threeds"]["base"], "onetime-manual")
        self.assertEqual({i: x["side_steps"] for i, x in t.items() if x["side_steps"]}, {
            "threeds": ["challenge_3ds", "redirect"], "external-3ds": ["external_3ds"],
            "wallet-connector-decrypt": ["wallet_sheet"], "wallet-hs-decrypt": ["wallet_sheet"],
            "wallet-merchant-decrypt": ["wallet_sheet"]})
        self.assertEqual(t["wallet-hs-decrypt"]["steps"][0],
                         {"station": "MerchantAuthenticationService.CreateClientAuthenticationToken", "optional": True})
        self.assertEqual(t["wallet-merchant-decrypt"]["steps"], t["wallet-hs-decrypt"]["steps"])
        self.assertEqual(stations(t["mit-nti"]), ["RecurringPaymentService.Charge", "PaymentService.Get"])
        self.assertEqual(stations(t["cit-zero-auto"]), ["PaymentService.SetupRecurring"])
        self.assertEqual([i for i, x in t.items() if x["signal"]["missing"] == "no"],
                         ["mit-mandate-id", "mit-nti", "mit-nt-nti"])
        for x in CAT:  # verified_by.regression is the derived_from scenario, when there is one
            self.assertEqual(x["verified_by"]["regression"], [x["derived_from"]] if x["derived_from"] else [], x["id"])

    def test_referenced_scenarios_exist(self):
        for x in CAT:
            with self.subTest(x["id"]):
                self.assertTrue(x["verified_by"]["e2e"])
                self.assertLessEqual(set(x["verified_by"]["e2e"]), set(E2E))
                if x["derived_from"]:
                    service, rpc, name = x["derived_from"].split("/", 2)
                    self.assertIn(name, SUITES[f"{service}/{rpc}"]["scenarios"])

    def test_patch_manual_vs_auto(self):
        p = derive_patch(SUITES, "PaymentService/Authorize/no3ds_manual_capture_credit_card",
                         "PaymentService/Authorize/no3ds_auto_capture_credit_card")
        # The real scenarios also differ in their free-text description.
        self.assertEqual(p, {"capture_method": "MANUAL", "description": "No3DS manual capture card payment (credit)"})

    def test_patch_reference_scenario(self):  # R4
        self.assertEqual(derive_patch(SUITES, "PaymentService/Capture/capture_partial_amount",  # other suite: default
                                      "PaymentService/Authorize/no3ds_manual_capture_credit_card"),
                         {"amount_to_capture": {"minor_amount": 3000}})
        self.assertEqual(derive_patch(SUITES, "PaymentService/Authorize/no3ds_auto_capture_credit_card", None),
                         {"capture_method": "AUTOMATIC", "description": "No3DS auto capture card payment (credit)"})
        self.assertEqual(derive_patch(SUITES, "PaymentService/SetupRecurring/setup_recurring", None), {})  # is default

    def test_patch_diff_rules(self):
        new = {"id": "pinned_9", "same": 1, "nested": {"a": 1, "b": 2, "gen": "auto_generate"},
               "wallet": {"token": {"t": "x", "gen": "auto_generate"}}}
        dflt = {"id": "auto_generate", "same": 1, "card": {"n": 1}, "gone": None, "nested": {"a": 1, "b": 1}}
        suites = {"S/R": {"scenarios": {
            "dflt": {"is_default": True, "grpc_req": dflt},
            "other": {"is_default": False, "grpc_req": {"same": 1, "nested": {"a": 1, "b": 2}}},
            "new": {"is_default": False, "grpc_req": new}}},
            "S/NoDefault": {"scenarios": {"only": {"is_default": False, "grpc_req": {"a": 1}}}}}
        # leaves only; a key only the reference has is null; auto_generate on either side is no change
        self.assertEqual(derive_patch(suites, "S/R/new", None),
                         {"card": None, "nested": {"b": 2}, "wallet": {"token": {"t": "x"}}})
        self.assertEqual(derive_patch(suites, "S/R/new", "S/R/other"),
                         {"id": "pinned_9", "wallet": {"token": {"t": "x"}}})
        self.assertEqual(derive_patch(suites, "S/R/new", "S/NoDefault/only"), derive_patch(suites, "S/R/new", None))
        self.assertEqual(derive_patch(suites, "S/NoDefault/only", None), {})
        with self.assertRaisesRegex(ValueError, "S/R/nope"):
            derive_patch(suites, "S/R/nope", None)

    def test_discovery_finds_unlisted(self):
        found = discover(shape_signals(PROTOS), CAT, SUITES, E2E)
        ids = {d["id"] for d in found}
        for i in ["enum:PaymentChannel.MAIL_ORDER","flag:request_extended_authorization",
                  "flag:enable_partial_authorization","enum:CaptureMethod.MANUAL_MULTIPLE"]:
            self.assertIn(i, ids)
        self.assertNotIn("flag:is_stored_credential", ids)
        for i in ["enum:MitCategory.RECURRING_MIT", "enum:PaymentExperience.REDIRECT_TO_URL",
                  "rpc:PaymentService.ProxyAuthorize"]:
            self.assertIn(i, ids)
        for i in ["enum:CaptureMethod.AUTOMATIC", "enum:CaptureMethod.MANUAL", "enum:PaymentChannel.ECOMMERCE",  # req
                  "enum:AuthenticationType.NO_THREE_DS", "enum:FutureUsage.OFF_SESSION", "flag:off_session",  # ids
                  "flag:enrolled_for_3ds", "flag:is_overcapture_enabled", "flag:request_incremental_authorization"]:
            self.assertNotIn(i, ids)
        for d in found:
            self.assertEqual((set(d), d["ev"]), ({"id", "label", "kind", "station", "src", "ev"}, "declared"))

    def test_discovery_uses(self):  # R5
        signals = [sig("flag:ident", "flag", "ident", True), sig("flag:nested", "flag", "nested", True),
                   sig("enum:E.V", "enum", "e", "V"), sig("enum:E.W", "enum", "e", "W"),
                   sig("flag:off", "flag", "off", True), sig("flag:count", "flag", "count", True),
                   sig("flag:patched", "flag", "patched", True),
                   sig("rpc:S.Step", "rpc", station="S.Step"), sig("rpc:S.Other", "rpc", station="S.Other")]
        req = {"outer": {"nested": True, "e": "V"}, "off": False, "count": 1}
        suites = {"S/R": {"scenarios": {"x": {"is_default": True, "grpc_req": req}}}}
        t = {"steps": [{"station": "S.Step"}], "signal": {"identifiers": ["ident"]}, "derived_from": "S/R/x",
             "patch": {"deep": [{"patched": True}]}, "verified_by": {"regression": ["S/R/x"], "e2e": []}}
        self.assertEqual([d["id"] for d in discover(signals, [t], suites, [])],
                         ["enum:E.W", "flag:off", "flag:count", "rpc:S.Other"])

    def test_discovery_e2e(self):  # R25
        self.assertEqual([d for d in discover([], CAT, SUITES, E2E) if d["kind"] == "e2e"], [])  # named or branches
        bare = [{**t, "verified_by": {"regression": [], "e2e": []}} for t in CAT]
        items = {d["id"]: d for d in discover([], bare, SUITES, E2E)}
        for i in ["payments/cancel/full-void-authorized-payment",
                  "planned:payments/cancel/partial-void-authorized-payment", "payments/retrieve/force-sync-payment",
                  "refunds/create/full-refund-captured-payment",
                  "refunds/reverse/reverse-successful-refund-before-settlement",
                  "webhooks/payments/payment-status-update"]:
            self.assertIn(i, E2E)
            self.assertNotIn(i, items)
        self.assertEqual(len(items), 22)
        d = items["payments/capture/overcapture-authorized-payment"]
        self.assertEqual(d, {"id": "payments/capture/overcapture-authorized-payment",
                             "label": "payments/capture/overcapture-authorized-payment", "kind": "e2e",
                             "station": None, "ev": "declared",
                             "src": {"file": "tests/e2e/scenarios/catalog.ts", "line": d["src"]["line"]}})
        for i, d in items.items():
            if i.startswith("planned:"):
                self.assertEqual(d["src"], {"file": f"tests/e2e/scenarios/{i[8:]}.planned.ts", "line": 1})
                self.assertTrue((REPO / d["src"]["file"]).is_file(), i)
            else:
                self.assertEqual(line_at(d["src"]).strip(), f'"{i}",')


if __name__ == "__main__":
    unittest.main()
