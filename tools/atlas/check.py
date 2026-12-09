"""Invariants and golden facts over the built atlas.json. Prints "check: OK" or every failed check and exits 1.

    python3 tools/atlas/check.py        (or: python3 tools/atlas/atlas.py check)
"""
import json
import re
import sys
from pathlib import Path

from scan_connectors import TEST_FILE
from util import mask

ROOT = Path(__file__).resolve().parents[2]
DATA = ROOT / "tools/atlas/web/public/data"
STATES = {"works", "same", "no", "unknown"}
EVIDENCE = {"ran", "declared", "tested", "inferred"}
WARNING_KINDS = {"impl_probe_error", "probe_without_impl", "probe_disagrees", "format_mismatch", "unjoined_name",
                 "unmapped_marker", "unmapped_probe_flow", "unprobed_authenticator", "unprobed_connector"}
AUTHN = "PaymentMethodAuthenticationService"


def _dicts(x):
    """Every dict nested anywhere in x, x included."""
    if isinstance(x, dict):
        yield x
        for v in x.values():
            yield from _dicts(v)
    elif isinstance(x, list):
        for v in x:
            yield from _dicts(v)


def _conn(a, cid):
    return next(c for c in a["connectors"] if c["id"] == cid)


# ---- invariants ----------------------------------------------------------------------------------------------------

def every_step_station_exists(a, detail):
    known = {s["id"] for s in a["stations"]}
    bad = [(t["id"], s["station"]) for t in a["payment_types"] for s in t["steps"] if s["station"] not in known]
    for c in a["connectors"]:
        bad += [(c["id"], s) for s in c["pre_steps"] + c["pre_steps_conditional"] if s not in known]
        bad += [(c["id"], s) for steps in c["type_steps"].values() for s in steps if s not in known]
        bad += [(c["id"], r["station"]) for pms in c["reasons"].values() for r in pms.values()
                if r["station"] not in known | {None}]
    assert not bad, f"unknown stations: {bad[:5]}"


def every_connector_station_is_known(a, detail):
    known = {s["id"] for s in a["stations"]}
    bad = [(c["id"], sid) for c in a["connectors"] for sid in c["stations"] if sid not in known]
    assert not bad, f"unknown stations: {bad[:5]}"


def every_implemented_fact_has_src(a, detail):
    bad = [(c["id"], sid) for c in a["connectors"] for sid, st in c["stations"].items()
           if st["status"] == "implemented" and not st["src"]]
    assert not bad, f"implemented without src: {bad[:5]}"


def every_support_value_is_a_state(a, detail):
    types = {t["id"]: t["pms"] for t in a["payment_types"]}
    bad = [(c["id"], t, pm, s) for c in a["connectors"] for t, pms in c["support"].items() for pm, s in pms.items()
           if s not in STATES]
    assert not bad, f"bad support states: {bad[:5]}"
    gaps = [(c["id"], t) for c in a["connectors"] if not c["authenticator"] for t, pms in types.items()
            if set(c["support"].get(t, {})) != set(pms)]
    assert not gaps, f"payment connectors missing a type x pm: {gaps[:5]}"


def every_ev_is_known(a, detail):
    bad = sorted({str(d["ev"]) for d in _dicts(a) if "ev" in d and d["ev"] not in EVIDENCE})
    assert not bad, f"unknown evidence values: {bad}"


def every_warning_kind_is_known(a, detail):
    bad = sorted({w["kind"] for w in a["warnings"]} - WARNING_KINDS)
    assert not bad, f"unknown warning kinds: {bad}"


def every_src_points_into_the_repo(a, detail):
    lines, bad = {}, []
    for d in _dicts(a):
        if set(d) == {"file", "line"}:
            path = ROOT / d["file"]
            if d["file"] not in lines:
                lines[d["file"]] = len(path.read_text(encoding="utf-8").splitlines()) if path.is_file() else 0
            if not 1 <= d["line"] <= lines[d["file"]]:
                bad.append(f"{d['file']}:{d['line']}")
    assert not bad, f"{len(bad)} src links point nowhere, e.g. {bad[:3]}"


def station_states_agree_with_the_rollup(a, detail):  # I2: the views show these, so they must match the cells
    bad = []
    for c in a["connectors"]:
        for t in a["payment_types"]:
            for pm, state in c["support"].get(t["id"], {}).items():
                for sid in c["type_steps"][t["id"]] if state == "works" else ():
                    st = c["stations"].get(sid) or {}
                    got = st.get("state") if st.get("pm_states") is None else st["pm_states"].get(pm)
                    if got != "works":
                        bad.append((c["id"], t["id"], pm, sid, got))
    assert not bad, f"{len(bad)} ● cells with a step the station state doesn't call works, e.g. {bad[:3]}"


def enough_connectors_and_stations(a, detail):
    assert len(a["connectors"]) >= 119, f"{len(a['connectors'])} connectors"
    assert len(a["stations"]) >= 28, f"{len(a['stations'])} stations"


# ---- golden facts (verified on main, 2026-12-09) -------------------------------------------------------------------

def stripe_authorize(a, detail):
    c = _conn(a, "stripe")
    st = c["stations"]["PaymentService.Authorize"]
    assert (st["http_method"], st["format"]) == ("POST", "form"), (st["http_method"], st["format"])
    assert c["auth"]["scheme"] == "bearer", c["auth"]
    url = detail("stripe")["samples"]["PaymentService.Authorize"]["Card"]["url"]
    assert url == "https://api.stripe.com/v1/payment_intents", url


def adyen_api_key_json(a, detail):
    c = _conn(a, "adyen")
    assert (c["auth"]["scheme"], c["auth"]["header"]) == ("api_key_header", "x-api-key"), c["auth"]
    assert c["stations"]["PaymentService.Authorize"]["format"] == "json", c["stations"]["PaymentService.Authorize"]


def paypal_oauth_server_token(a, detail):
    c = _conn(a, "paypal")
    assert c["auth"]["scheme"] == "oauth", c["auth"]
    assert "MerchantAuthenticationService.CreateServerAuthenticationToken" in c["pre_steps"], c["pre_steps"]


def cybersource_signed(a, detail):
    assert _conn(a, "cybersource")["auth"]["scheme"] == "signed", _conn(a, "cybersource")["auth"]


def netcetera_authenticates(a, detail):  # R22: an authenticator connector; its Authorize is not checked
    c = _conn(a, "netcetera")
    assert c["kind"] == "authenticator", c["kind"]
    for rpc in ("PreAuthenticate", "Authenticate", "PostAuthenticate"):
        assert c["stations"][f"{AUTHN}.{rpc}"]["status"] == "implemented", rpc


def zero_cit_is_setup_recurring(a, detail):
    t = next(t for t in a["payment_types"] if t["id"] == "cit-zero-auto")
    assert [s["station"] for s in t["steps"]] == ["PaymentService.SetupRecurring"], t["steps"]


def stored_credential_readers(a, detail):
    read = {c["id"] for c in a["connectors"] if c["signals"].get("is_stored_credential", {}).get("read")}
    missing = {"elavon", "jpmorgan", "paypal", "tsys_transit", "worldpayraft"} - read
    assert not missing, f"is_stored_credential not read by {sorted(missing)}"


THREE_DS = re.compile(r"AuthenticationType::ThreeDs\b|\bis_three_ds\b|\benrolled_for_3ds\b")


def threeds_rests_on_3ds_code(a, detail):  # C1: never on `auth_type`, the credentials parameter of most connectors
    bad = []
    for c in a["connectors"]:
        if c["support"].get("threeds", {}).get("Card") == "works":
            files = [f for f in detail(c["id"])["dir_files"] if not TEST_FILE.search(f)]
            if not any(THREE_DS.search(mask((ROOT / f).read_text(encoding="utf-8"))) for f in files):
                bad.append(c["id"])
    assert not bad, f"threeds ● without 3DS code: {bad}"


def mandate_id_mit_is_decided_by_the_probe(a, detail):  # C3: it reads the mandate id via connector_mandate_id()
    for cid in ("etisalat", "givepayments", "ppro", "trustpayments"):
        assert _conn(a, cid)["support"]["mit-mandate-id"]["Card"] != "no", cid


def comment_mentions_are_not_reads(a, detail):  # C2: merchante names NTI only in NotSupported error text
    for tid in ("mit-nti", "mit-nt-nti"):
        assert _conn(a, "merchante")["support"][tid]["Card"] != "works", tid
    assert _conn(a, "citigate")["support"]["partial-capture"]["Card"] != "works"


CHECKS = [every_step_station_exists, every_connector_station_is_known, every_implemented_fact_has_src,
          every_support_value_is_a_state, every_ev_is_known, every_warning_kind_is_known, every_src_points_into_the_repo,
          enough_connectors_and_stations, stripe_authorize, adyen_api_key_json, paypal_oauth_server_token,
          cybersource_signed, netcetera_authenticates, zero_cit_is_setup_recurring, stored_credential_readers,
          station_states_agree_with_the_rollup, threeds_rests_on_3ds_code, mandate_id_mit_is_decided_by_the_probe,
          comment_mentions_are_not_reads]


def run(a: dict, detail) -> list:
    """Failure messages of every check; detail(connector id) returns that connector's detail file."""
    failures = []
    for check in CHECKS:
        try:
            check(a, detail)
        except Exception as e:  # a missing key or connector fails that check, never the whole run
            failures.append(f"{check.__name__}: {type(e).__name__}: {e}")
    return failures


def main() -> int:
    path = DATA / "atlas.json"
    if not path.is_file():
        print(f"check: no {path.relative_to(ROOT)}; run `python3 tools/atlas/atlas.py build` first")
        return 1
    a = json.loads(path.read_text(encoding="utf-8"))
    failures = run(a, lambda cid: json.loads((DATA / "connectors" / f"{cid}.json").read_text(encoding="utf-8")))
    for f in failures:
        print(f"FAIL {f}")
    if failures:
        print(f"check: {len(failures)} of {len(CHECKS)} checks failed")
        return 1
    print(f"check: OK ({len(CHECKS)} checks; {len(a['connectors'])} connectors, {len(a['stations'])} stations, "
          f"{len(a['warnings'])} warnings)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
