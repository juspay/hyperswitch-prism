import sys
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(REPO / "tools/atlas"))

from scan_protos import load_protos, shape_signals  # noqa: E402

P = None  # load_protos(REPO), set once in setUpClass


def by_id(items, i):
    return next(x for x in items if x["id"] == i)


def line_at(src):
    return (REPO / src["file"]).read_text(encoding="utf-8").splitlines()[src["line"] - 1]


class ScanProtosTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        global P
        P = load_protos(REPO)

    def test_authorize_rpc(self):
        r = by_id(P["rpcs"], "PaymentService.Authorize")
        self.assertEqual((r["flow_key"], r["request"]), ("authorize", "PaymentServiceAuthorizeRequest"))
        self.assertTrue(r["src"]["file"].endswith("services.proto")); self.assertGreater(r["src"]["line"], 0)

    def test_flow_keys_cover_probe_keys(self):
        keys = {r["flow_key"] for r in P["rpcs"]}
        for k in ["authorize","capture","void","reverse","get","refund","refund_get","setup_recurring",
                  "recurring_charge","recurring_revoke","incremental_authorization","create_order","tokenize",
                  "customer_create","create_server_authentication_token","create_server_session_authentication_token",
                  "create_client_authentication_token","pre_authenticate","authenticate","post_authenticate",
                  "verify_redirect","parse_event","handle_event","token_authorize","proxy_authorize"]:
            self.assertIn(k, keys)

    def test_capture_method_values(self):
        self.assertEqual([v["name"] for v in P["enums"]["CaptureMethod"]],
                         ["AUTOMATIC","MANUAL","MANUAL_MULTIPLE","SCHEDULED","SEQUENTIAL_AUTOMATIC"])

    def test_authorize_request_fields(self):
        f = {x["name"]: x for x in P["messages"]["PaymentServiceAuthorizeRequest"]}
        self.assertEqual((f["is_stored_credential"]["type"], f["is_stored_credential"]["optional"]), ("bool", True))
        self.assertEqual((f["capture_method"]["type"], f["capture_method"]["type_name"]), ("enum", "CaptureMethod"))

    def test_connector_configs(self):
        self.assertTrue({"api_key","merchant_account"} <= set(P["connector_configs"]["Adyen"]))
        self.assertIn("api_key", P["connector_configs"]["Stripe"])

    def test_shape_signals(self):
        ids = {s["id"]: s for s in shape_signals(P)}
        for i in ["enum:PaymentChannel.MAIL_ORDER","enum:CaptureMethod.MANUAL_MULTIPLE",
                  "flag:request_extended_authorization","flag:is_overcapture_enabled","rpc:PaymentService.ProxyAuthorize"]:
            self.assertIn(i, ids)
        self.assertEqual(ids["flag:is_overcapture_enabled"]["station"], "PaymentService.Capture")
        self.assertEqual(ids["enum:PaymentChannel.MAIL_ORDER"]["station"], "PaymentService.Authorize")

    def test_message_src(self):
        s = P["message_src"]["PaymentServiceAuthorizeRequest"]
        self.assertTrue(s["file"].endswith("payment.proto")); self.assertGreater(s["line"], 0)
        self.assertTrue(line_at(s).startswith("message PaymentServiceAuthorizeRequest "))

    def test_src_lines_point_at_declarations(self):
        ids = {s["id"]: s for s in shape_signals(P)}
        self.assertIn("MAIL_ORDER = ", line_at(ids["enum:PaymentChannel.MAIL_ORDER"]["src"]))
        self.assertIn("bool is_overcapture_enabled = ", line_at(ids["flag:is_overcapture_enabled"]["src"]))
        self.assertIn("rpc ProxyAuthorize(", line_at(ids["rpc:PaymentService.ProxyAuthorize"]["src"]))


if __name__ == "__main__":
    unittest.main()
