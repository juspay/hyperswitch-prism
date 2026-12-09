import io
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

REPO = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(REPO / "tools/atlas"))

from probe_data import COMPLETE, infer_auth, load_probe, probe_complete, run_probe, wire_format  # noqa: E402

PROBE_DIR = REPO / "tools/atlas/.cache/probe-test"


def S(headers, body="{}", url="https://api.example.com/v1/payments"):
    return {"url": url, "method": "Post", "headers": headers, "body": body}


class ProbeDataTest(unittest.TestCase):
    def test_auth_bearer(self):  self.assertEqual(infer_auth(S({"authorization":"Bearer probe_key"}), {})["scheme"], "bearer")
    def test_auth_oauth(self):   self.assertEqual(infer_auth(S({"authorization":"Bearer probe_access_token"}), {})["scheme"], "oauth")
    def test_auth_header(self):
        a = infer_auth(S({"x-api-key":"probe_key","content-type":"application/json"}), {})
        self.assertEqual((a["scheme"], a["header"]), ("api_key_header", "x-api-key"))
    def test_auth_signed(self):
        self.assertEqual(infer_auth(S({"digest":"SHA-256=x","signature":'keyid="probe_key", algorithm="HmacSHA256"'}), {})["scheme"], "signed")
    def test_auth_multi_header(self):  # R42: jpmorganorbital.rs get_auth_header sends three credentials
        a = infer_auth(S({"content-type": "application/json", "merchantid": "probe_key",
                          "orbitalconnectionpassword": "probe_key", "orbitalconnectionusername": "probe_key",
                          "via": "HyperSwitch"}), {})
        self.assertEqual(a["scheme"], "multi_header")
        for h in ("merchantid", "orbitalconnectionpassword", "orbitalconnectionusername"):
            self.assertIn(f"{h}: {{credential}}", a["template"])
        self.assertEqual(a["template"].count(" · "), 2)
        self.assertNotIn("{api_key}", a["template"])
        self.assertNotIn("via", a["template"])
    def test_auth_header_keeps_value_prefix(self):  # R42: calida, worldpayraft
        calida = infer_auth(S({"authorization": "token probe_key"}), {})
        self.assertEqual((calida["scheme"], calida["template"]), ("api_key_header", "authorization: token {credential}"))
        raft = infer_auth(S({"authorization": 'VANTIV license="probe_key"'}), {})
        self.assertEqual(raft["template"], 'authorization: VANTIV license="{credential}"')
    def test_wire_format(self):
        self.assertEqual(wire_format(S({"content-type":"application/x-www-form-urlencoded"}, body="a=1")), "form")
        self.assertEqual(wire_format(S({"content-type":"application/json;charset=utf-8"}, body="{}")), "json")
        self.assertEqual(wire_format(S({}, body=None)), "none")

    def test_auth_remaining_rules(self):
        oauth = infer_auth(S({"authorization": "Bearer probe_key"}), {"should_do_access_token": "always"})
        self.assertEqual((oauth["scheme"], oauth["template"]), ("oauth", "Authorization: Bearer {access_token}"))
        basic = infer_auth(S({"Authorization": "Basic cHJvYmVfa2V5OnByb2JlX3NlY3JldA=="}), {})
        self.assertEqual((basic["scheme"], basic["header"]), ("basic", "authorization"))
        signed = infer_auth(S({"x-mb-key": "probe_key", "x-mb-signature": "abc", "x-hmac-nonce": "n"}), {})
        self.assertEqual((signed["scheme"], signed["template"]), ("signed", "x-mb-signature, x-hmac-nonce"))
        self.assertEqual(infer_auth(S({}, body='{"apiKey":"probe_key"}'), {})["scheme"], "body")
        # Verbatim prefix of elavon's url-encoded XML body (data/field_probe/elavon.json, authorize/Card).
        elavon = ("xmldata=%3Ctxn%3E%3Cssl_transaction_type%3Eccsale%3C%2Fssl_transaction_type%3E"
                  "%3Cssl_account_id%3Eprobe_merchant%3C%2Fssl_account_id%3E%3C")
        self.assertEqual(infer_auth(S({}, body=elavon), {})["evidence"], "body: probe_merchant")
        # A request id is not a credential (bambora's Passcode header is base64, so nothing else names one).
        self.assertEqual(infer_auth(S({"authorization": "Passcode cHJvYmVf"}, body='{"order_number":"probe_txn_001"}'),
                                    {})["scheme"], "unknown")
        self.assertEqual(infer_auth(S({}, body=None, url="https://x.test/pay?key=probe_key"), {})["scheme"], "query")
        unknown = infer_auth(S({"content-type": "application/json"}), {})
        self.assertEqual((unknown["scheme"], unknown["header"], unknown["ev"]), ("unknown", None, "inferred"))
        self.assertEqual(infer_auth(None, {})["scheme"], "unknown")

    def test_wire_format_remaining(self):
        self.assertEqual(wire_format(S({"Content-Type": "application/soap+xml"})), "xml")
        self.assertEqual(wire_format(S({"content-type": "text/xml"})), "xml")
        self.assertEqual(wire_format(S({"content-type": "multipart/form-data; boundary=x"})), "multipart")
        self.assertEqual(wire_format(S({"content-type": "text/plain"}, body="x")), "other")
        self.assertEqual(wire_format(None), "none")

    def test_load_probe_fills_missing_keys(self):
        with tempfile.TemporaryDirectory() as tmp:
            entry = {"status": "not_implemented"}
            Path(tmp, "acme.json").write_text(json.dumps({"connector": "acme", "flows": {"get": {"default": entry}}}))
            self.assertEqual(load_probe(Path(tmp)), {"acme": {"get": {"default": {
                "status": "not_implemented", "sample": None, "error": None, "proto_request": None}}}})

    def test_run_probe_raises_on_failure(self):
        with tempfile.TemporaryDirectory() as tmp:  # no Cargo.toml here, so cargo exits non-zero
            with self.assertRaisesRegex(RuntimeError, "Cargo.toml"):
                run_probe(Path(tmp), Path(tmp, "tools/atlas/.cache/probe"))

    def test_run_probe_refuses_dir_outside_cache(self):  # R24: the stale-json sweep must never reach tracked files
        tracked = REPO / "data" / "field_probe"
        before = sorted((p.name, p.stat().st_mtime_ns) for p in tracked.iterdir())
        # A broken guard trips these mocks instead of deleting tracked files or running cargo.
        with mock.patch.object(Path, "unlink", side_effect=AssertionError("run_probe deleted a file")), \
                mock.patch("probe_data.subprocess.run", side_effect=AssertionError("run_probe ran cargo")):
            for out in (tracked, REPO / "tools/atlas/.cache", REPO / "tools/atlas/.cache/../../../data/field_probe"):
                with self.assertRaisesRegex(ValueError, "tools/atlas/.cache"):
                    run_probe(REPO, out)
        self.assertEqual(sorted((p.name, p.stat().st_mtime_ns) for p in tracked.iterdir()), before)

    def test_run_probe_redirects_output(self):  # I7: the only guard that cargo never writes tracked data/field_probe
        ok = mock.Mock(returncode=0, stderr="")
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp, "tools/atlas/.cache/probe/abc")
            out.mkdir(parents=True)
            with mock.patch("probe_data.subprocess.run", return_value=ok) as run, \
                    mock.patch.dict("os.environ", {"PATH": "/usr/bin:/x"}):
                run_probe(Path(tmp), out)
            env = run.call_args.kwargs["env"]
            self.assertEqual((env["FIELD_PROBE_OUT_DIR"], env["PATH"]), (str(out.resolve()), "/usr/bin:/x"))
            self.assertTrue(probe_complete(out))

    def test_partial_run_is_never_complete(self):  # I5: a killed or failed run must not be reused by --skip-probe
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp, "tools/atlas/.cache/probe/abc")
            out.mkdir(parents=True)
            (out / COMPLETE).touch()  # an earlier run's marker
            failed = mock.Mock(returncode=101, stderr="error: could not compile")
            with mock.patch("probe_data.subprocess.run", return_value=failed):
                with self.assertRaises(RuntimeError):
                    run_probe(Path(tmp), out)
            self.assertFalse(probe_complete(out))
            self.assertFalse(probe_complete(Path(tmp, "nowhere")))

    @unittest.skipUnless(PROBE_DIR.exists(), "run the probe into tools/atlas/.cache/probe-test first")
    def test_real_probe(self):
        d = load_probe(PROBE_DIR)
        self.assertEqual(d["stripe"]["authorize"]["Card"]["sample"]["url"], "https://api.stripe.com/v1/payment_intents")
        # The plan pinned netcetera here, but netcetera is an AuthenticatorConnectorEnum variant and the probe iterates
        # ConnectorEnum only, so a fresh run never writes netcetera.json (data/field_probe/netcetera.json is stale).
        self.assertEqual(d["cybersource"]["pre_authenticate"]["default"]["status"], "supported")
        self.assertNotIn("netcetera", d)


class FetchTest(unittest.TestCase):
    def test_fetch_never_prompts_and_keeps_stderr(self):  # I3: a failed fetch is reported, with git's reason
        import atlas
        bad = subprocess.CalledProcessError(128, "git fetch", stderr=b"fatal: could not read Username")
        with mock.patch("atlas.subprocess.run", side_effect=bad) as run, \
                mock.patch("sys.stderr", new_callable=io.StringIO) as err:
            self.assertFalse(atlas.fetch())
        self.assertEqual(run.call_args.kwargs["env"]["GIT_TERMINAL_PROMPT"], "0")
        self.assertIn("could not read Username", err.getvalue())
        with mock.patch("atlas.subprocess.run", return_value=mock.Mock(returncode=0)):
            self.assertTrue(atlas.fetch())


if __name__ == "__main__":
    unittest.main()
