import sys
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(REPO / "tools/atlas"))

from scan_tests import (load_base_url_srcs, load_base_urls, load_connector_specs, load_e2e_catalog,  # noqa: E402
                        load_suites, parse_catalog_ids, parse_connector_urls)

# Verbatim: tests/e2e/scenarios/catalog.ts:3-6, 26-28. Built: the commented-out id and the block comment holding a `]`.
CATALOG_FIXTURE = """/** Canonical IDs only. Each executable spec owns its metadata and setup requirements. */
export const scenarioIds = [
  "payments/cancel/full-void-authorized-payment",
  "payments/capture/overcapture-authorized-payment",
  // "payments/capture/retired-scenario",
  /* refunds [reverse] */
  "refunds/reverse/reverse-successful-refund-before-settlement",
  "webhooks/payments/payment-status-update",
] as const;
"""

# Verbatim: config/production.toml:28-37, 120-121, 200-206. Built: the dotted `proxy.url` (after 32) and `broker.topic`
# (after 206) lines, which the line regex reads, so only the [connectors] scope keeps them out.
TOML_FIXTURE = r"""[proxy]
idle_pool_connection_timeout = 90
connector_request_timeout = 30
bypass_hosts = ["localhost", "local"]
bypass_urls = ["localhost", "local"]
proxy.url = "http://localhost:3128"

[connectors]
# fire: base_url = API host, secondary_base_url = Bank Pay hosted payment page host
fire.base_url = "https://api.fire.com"
fire.secondary_base_url = "https://securebankpay.com"
adyen.base_url = "https://{{merchant_endpoint_prefix}}-checkout-live.adyenpayments.com/checkout/"
adyen.dispute_base_url = "https://{{merchant_endpoint_prefix}}-ca-live.adyen.com/"
flywire.base_url = "https://api-platform.flywire.com"
givepayments.base_url = "https://api-sandbox.givepayments.com"

# Generic Events Configuration
[events]
enabled = false
brokers = ["localhost:9092"]
broker.topic = "connector-events"
"""

S = None  # load_suites(REPO), set once in setUpClass


def write(repo, path, text):
    p = repo / path
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(text, encoding="utf-8")


def line_at(src):
    return (REPO / src["file"]).read_text(encoding="utf-8").splitlines()[src["line"] - 1]


class ScanTestsTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        global S
        S = load_suites(REPO)

    def test_capture_depends_on_manual_authorize(self):
        d = [x for x in S["PaymentService/Capture"]["depends_on"] if x["suite"] == "PaymentService/Authorize"][0]
        self.assertEqual(d["scenario"], "no3ds_manual_capture_credit_card")
        self.assertIn("amount_to_capture.minor_amount", d["context_map"])

    def test_authorize_scenarios(self):
        sc = S["PaymentService/Authorize"]["scenarios"]
        for n in ["no3ds_auto_capture_credit_card","no3ds_manual_capture_credit_card","threeds_manual_capture_credit_card",
                  "no3ds_auto_capture_google_pay_encrypted","no3ds_auto_capture_apple_pay_decrypted",
                  "no3ds_manual_capture_incremental_auth"]:
            self.assertIn(n, sc)
        self.assertEqual(sc["no3ds_manual_capture_credit_card"]["grpc_req"]["capture_method"], "MANUAL")

    def test_e2e_catalog(self):
        ids = load_e2e_catalog(REPO)
        self.assertIn("payments/capture/overcapture-authorized-payment", ids)
        self.assertIn("planned:payments/create-confirm/card/recurring/network-token-nti/no3ds/setup-mandate-then-recurring", ids)

    def test_base_urls(self):
        u = load_base_urls(REPO)
        self.assertEqual(u["stripe"]["development"]["base_url"], "https://api.stripe.com/")
        self.assertIn("dispute_base_url", u["adyen"]["development"])

    def test_connector_specs(self):
        self.assertIn("PaymentService/Authorize", load_connector_specs(REPO)["stripe"]["supported_suites"])

    def test_real_suites(self):
        cap = S["PaymentService/Capture"]
        self.assertEqual((cap["dir"], cap["src"]), ("PaymentService_Capture", {
            "file": "tests/regression/src/global_suites/PaymentService_Capture/suite_spec.json", "line": 1}))
        self.assertIn({"suite": "CustomerService/Create"}, cap["depends_on"])  # a string dependency, nothing added
        self.assertIn({"suite": "PaymentService/Authorize", "scenario": "no3ds_auto_capture_credit_card"},
                      S["PaymentService/Refund"]["depends_on"])  # an object dependency, kept as written
        sc = S["PaymentService/Authorize"]["scenarios"]
        self.assertIs(sc["no3ds_manual_capture_credit_card"]["is_default"], True)
        self.assertIs(sc["no3ds_auto_capture_credit_card"]["is_default"], False)  # no is_default key in the file
        self.assertEqual(sc["no3ds_auto_capture_credit_card"]["display_name"], "Credit Card | No 3DS | Automatic Capture")
        for sid, s in S.items():
            self.assertTrue((REPO / s["src"]["file"]).is_file(), sid)

    def test_e2e_catalog_complete(self):  # the e2e framework fails discovery for a spec file without a catalog id
        root = REPO / "tests/e2e/scenarios"
        specs = {p.relative_to(root).as_posix()[:-len(".spec.ts")] for p in root.rglob("*.spec.ts")}
        self.assertLessEqual(specs, set(load_e2e_catalog(REPO)))

    def test_real_base_urls_and_specs(self):
        u = load_base_urls(REPO)
        self.assertEqual(set(u["stripe"]), {"development", "sandbox", "production"})
        self.assertIn("{{merchant_endpoint_prefix}}", u["adyen"]["production"]["base_url"])  # a template, kept raw
        self.assertIn("card", load_connector_specs(REPO)["stripe"]["supported_payment_methods"])

    def test_parse_catalog_ids(self):
        self.assertEqual(parse_catalog_ids(CATALOG_FIXTURE, "c.ts"), [
            "payments/cancel/full-void-authorized-payment", "payments/capture/overcapture-authorized-payment",
            "refunds/reverse/reverse-successful-refund-before-settlement", "webhooks/payments/payment-status-update"])
        bad = {'export const scenarioIds = [\n  "a/b",\n  ...legacyIds,\n] as const;': r"c\.ts:3: .*legacyIds",
               'export const scenarioIds = [\n  "a/b",\n': "never closed",
               "export const scenarioIds = [] as const;": "empty",
               "export const ids = [];": "no `scenarioIds"}
        for text, error in bad.items():
            with self.subTest(text), self.assertRaisesRegex(ValueError, error):
                parse_catalog_ids(text, "c.ts")

    def test_parse_connector_urls(self):
        self.assertEqual(parse_connector_urls(TOML_FIXTURE, "x.toml"), {
            "fire": {"base_url": ("https://api.fire.com", 10), "secondary_base_url": ("https://securebankpay.com", 11)},
            "adyen": {
                "base_url": ("https://{{merchant_endpoint_prefix}}-checkout-live.adyenpayments.com/checkout/", 12),
                "dispute_base_url": ("https://{{merchant_endpoint_prefix}}-ca-live.adyen.com/", 13)},
            "flywire": {"base_url": ("https://api-platform.flywire.com", 14)},
            "givepayments": {"base_url": ("https://api-sandbox.givepayments.com", 15)}})
        with self.assertRaisesRegex(ValueError, r"x\.toml:3: .*api\.stripe"):  # malformed: the value is not a string
            parse_connector_urls('[connectors]\nfire.base_url = "https://api.fire.com"\n'
                                 'stripe.base_url = https://api.stripe.com/\n', "x.toml")
        with self.assertRaisesRegex(ValueError, r"x\.toml: no \[connectors\] entries"):
            parse_connector_urls("[server]\nport = 8000\n", "x.toml")
        for header in ["[connectors.newpsp]", "[ connectors . newpsp ]", "[[connectors.newpsp]]"]:  # R21: never silent
            with self.subTest(header), self.assertRaisesRegex(ValueError, r"x\.toml:3: \[connectors\.newpsp\] subtables"):
                parse_connector_urls(f'[connectors]\na.base_url = "https://a"\n{header}\nbase_url = "https://n"\n',
                                     "x.toml")

    def test_connector_url_trailing_comment(self):  # R20: valid TOML parses; only a malformed line is loud
        self.assertEqual(parse_connector_urls('[connectors]\nstripe.base_url = "https://api.stripe.com/"  # "live"\n'
                                              'fire.base_url = "https://api.fire.com"#tight\n', "x.toml"),
                         {"stripe": {"base_url": ("https://api.stripe.com/", 2)},
                          "fire": {"base_url": ("https://api.fire.com", 3)}})
        with self.assertRaisesRegex(ValueError, r"x\.toml:2: "):  # an unescaped quote inside the value
            parse_connector_urls('[connectors]\nstripe.base_url = "https://api."stripe".com/"\n', "x.toml")

    def test_catalog_single_quotes(self):  # R20
        self.assertEqual(parse_catalog_ids("export const scenarioIds = [\n  'payments/a',\n  \"payments/b\",\n"
                                           "] as const;", "c.ts"), ["payments/a", "payments/b"])

    def test_base_url_srcs(self):  # R19
        srcs = load_base_url_srcs(REPO)
        s = srcs["stripe"]["development"]["base_url"]
        self.assertEqual(s["file"], "config/development.toml")
        self.assertIn("stripe.base_url", line_at(s))
        for conn, envs in load_base_urls(REPO).items():  # every value has a src, and it reads back as its own line
            for env, urls in envs.items():
                for key in urls:
                    s = srcs[conn][env][key]
                    self.assertEqual((s["file"], line_at(s).split("=")[0].strip()),
                                     (f"config/{env}.toml", f"{conn}.{key}"))

    def test_optional_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            write(repo, "tests/regression/src/global_suites/PaymentService_Void/suite_spec.json",
                  '{"suite": "PaymentService/Void", "depends_on": ["PaymentService/Authorize"]}')
            write(repo, "tests/regression/src/global_suites/RefundService_Get/scenario.json",
                  '{"refund_sync": {"grpc_req": {"refund_id": "auto_generate"}, "display_name": "Refund Sync"}}')
            write(repo, "tests/regression/src/connector_specs/a/specs.json", '{"connector": "a", "supported_suites": []}')
            write(repo, "tests/regression/src/connector_specs/b/specs.json",
                  '{"connector": "b", "supported_suites": [], "supported_payment_methods": []}')
            s = load_suites(repo)
            self.assertEqual(s["PaymentService/Void"], {  # no scenario.json
                "dir": "PaymentService_Void", "depends_on": [{"suite": "PaymentService/Authorize"}], "scenarios": {},
                "src": {"file": "tests/regression/src/global_suites/PaymentService_Void/suite_spec.json", "line": 1}})
            self.assertEqual(s["RefundService/Get"], {  # no suite_spec.json: id from the folder name
                "dir": "RefundService_Get", "depends_on": [],
                "scenarios": {"refund_sync": {"grpc_req": {"refund_id": "auto_generate"},
                                              "display_name": "Refund Sync", "is_default": False}},
                "src": {"file": "tests/regression/src/global_suites/RefundService_Get/scenario.json", "line": 1}})
            specs = load_connector_specs(repo)  # absent or empty: the harness runs every payment method
            self.assertEqual(specs, {"a": {"supported_suites": [], "supported_payment_methods": None},
                                     "b": {"supported_suites": [], "supported_payment_methods": None}})

    def test_missing_sources_raise(self):
        with tempfile.TemporaryDirectory() as tmp:
            for load in (load_suites, load_connector_specs, load_e2e_catalog, load_base_urls):
                with self.subTest(load.__name__), self.assertRaises(FileNotFoundError):
                    load(Path(tmp))


if __name__ == "__main__":
    unittest.main()
