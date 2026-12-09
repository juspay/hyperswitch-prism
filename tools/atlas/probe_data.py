"""field-probe output: run the probe into a scratch dir, read it back, infer auth scheme and wire format per sample.

The probe signs every request with fake credentials (probe_key, probe_secret, probe_access_token…), so auth is read off
where those land. Samples are normalized today (dates, uuids, digests become placeholders); Plan 2 switches to raw ones.
"""
import json
import os
import re
import subprocess
from pathlib import Path
from typing import Optional
from urllib.parse import urlsplit

# A whole fake credential (probe_key, probe_merchant…). The lookahead keeps request ids like probe_txn_001, which
# sit in almost every body, from counting; no leading \b, since url-encoded bodies put %3E right before the value.
CRED = re.compile(r"probe_[a-z_]+(?!\w)")
SIGNED = re.compile(r"^(signature|digest)$|hmac|-signature")
FIELDS = ("status", "sample", "error", "proto_request")
COMPLETE = ".complete"  # written only after a whole probe run succeeded


def probe_complete(out_dir: Path) -> bool:
    """A finished run is in out_dir; a killed or failed one left no marker, so it is never reused (I5)."""
    return (out_dir / COMPLETE).is_file()


def run_probe(repo: Path, out_dir: Path) -> None:
    """cargo run the probe with FIELD_PROBE_OUT_DIR=out_dir, so tracked data/field_probe is never written.

    out_dir must sit inside <repo>/tools/atlas/.cache/ (git-ignored): the run first clears the *.json there."""
    out_dir, cache = out_dir.resolve(), (repo / "tools/atlas/.cache").resolve()
    if cache not in out_dir.parents:
        raise ValueError(f"probe out_dir must be inside {cache}/, got {out_dir}")
    # A connector the probe stops emitting must not linger from an older run, nor the older run's marker.
    # ponytail: assumes full runs; a per-connector run (Plan 2 --connector) must not clear the dir.
    for stale in [*out_dir.glob("*.json"), out_dir / COMPLETE]:
        stale.unlink(missing_ok=True)
    p = subprocess.run(["cargo", "run", "-p", "field-probe", "--profile", "release-fast"], cwd=repo,
                       env={**os.environ, "FIELD_PROBE_OUT_DIR": str(out_dir)}, capture_output=True, text=True)
    if p.returncode:
        tail = "\n".join(p.stderr.splitlines()[-20:])
        raise RuntimeError(f"field-probe exited {p.returncode}:\n{tail}")
    (out_dir / COMPLETE).touch()


def load_probe(probe_dir: Path) -> dict[str, dict]:
    """{conn: {flow_key: {pm_key: {status, sample, error, proto_request}}}}; keys the probe omitted are None."""
    files = sorted(probe_dir.glob("*.json"))
    if not files:
        raise FileNotFoundError(f"no probe output (*.json) in {probe_dir}")
    out = {}
    for f in files:
        data = json.loads(f.read_text(encoding="utf-8"))
        out[data["connector"]] = {flow: {pm: {k: r.get(k) for k in FIELDS} for pm, r in pms.items()}
                                  for flow, pms in data["flows"].items()}
    return out


def _headers(sample: Optional[dict]) -> dict:
    return {k.lower(): v for k, v in ((sample or {}).get("headers") or {}).items()}


def wire_format(sample: Optional[dict]) -> str:
    ct = _headers(sample).get("content-type", "").lower()
    if "x-www-form-urlencoded" in ct:
        return "form"
    if "json" in ct:
        return "json"
    if "xml" in ct or "soap" in ct:
        return "xml"
    if "multipart" in ct:
        return "multipart"
    return "other" if (sample or {}).get("body") else "none"


def infer_auth(sample: Optional[dict], pre_steps: dict) -> dict:
    """Auth scheme of one probe sample. Rules in order, first match wins, on lower-cased header names."""
    def out(scheme, header=None, template=None, evidence=""):
        return {"scheme": scheme, "header": header, "template": template, "ev": "inferred", "evidence": evidence}

    sample = sample or {}
    headers = _headers(sample)
    signed = [k for k in headers if SIGNED.search(k)]
    if signed:
        names = ", ".join(signed)
        return out("signed", names, names, "; ".join(f"{k}: {headers[k]}" for k in signed))
    auth = headers.get("authorization", "")
    line = f"authorization: {auth}"
    if auth.lower().startswith("bearer "):
        if auth[7:].strip() == "probe_access_token":
            return out("oauth", "authorization", "Authorization: Bearer {access_token}", line)
        if pre_steps.get("should_do_access_token") == "always":
            return out("oauth", "authorization", "Authorization: Bearer {access_token}",
                       line + "; should_do_access_token: always")
        return out("bearer", "authorization", "Authorization: Bearer {api_key}", line)
    if auth.lower().startswith("basic "):
        return out("basic", "authorization", "Authorization: Basic base64({api_key}:{api_secret})", line)
    creds = [k for k, v in headers.items() if CRED.search(v)]  # R42: every credential header, value text kept
    if creds:
        return out("multi_header" if len(creds) > 1 else "api_key_header", ", ".join(creds),
                   " · ".join(f"{k}: {CRED.sub('{credential}', headers[k])}" for k in creds),
                   "; ".join(f"{k}: {headers[k]}" for k in creds))
    m = CRED.search(sample.get("body") or "")
    if m:
        return out("body", evidence=f"body: {m.group()}")
    m = CRED.search(urlsplit(sample.get("url") or "").query)
    if m:
        return out("query", evidence=f"query: {m.group()}")
    return out("unknown", evidence="no probe credential in headers, body or url query" if sample else "no sample")
