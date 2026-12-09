"""Named payment types (catalog.json): load + validate, request patches derived from regression scenarios, and
discovery of payment-shaping signals and e2e scenarios that no named type covers yet."""
import json
import re
from pathlib import Path
from typing import Optional

from scan_protos import load_protos
from scan_tests import ARRAY_TOKEN, E2E, load_suites
from util import line_of, rel, src

ROOT = Path(__file__).resolve().parents[2]
FAMILIES = {"one_time", "mandate_setup", "recurring", "capture", "authentication", "wallet"}  # not "discovered"
SIDE_STEPS = {"wallet_sheet", "challenge_3ds", "redirect", "external_3ds"}
# The state when connector code references none of a type's identifiers. Never "no": a name match that misses is
# static evidence only, while reaching the signal check means the probe ran every step, so it is ◑ or ? (C3).
MISSING = ("same", "unknown")
PLACEHOLDER = "auto_generate"  # the regression harness fills it in at runtime, so it is never a request difference
# Keys derive_patch never reports, at any depth. The payment method is its own dimension (a type's pms); the
# free-text description and the address phone country code are regression-fixture noise, not a payment type.
IGNORED_KEYS = {"payment_method", "description", "phone_country_code"}
BRANCH_E2E = ("payments/cancel/", "payments/retrieve/", "refunds/", "webhooks/")  # branches of every line, not types


def load_catalog(repo: Path) -> list[dict]:
    """The validated named types. Each gains "patch", relative to its suite's is_default scenario (one baseline for
    every type): the explicit patch, else derived_from's diff, else {}. Each also gains "patch_station", the step the
    patch applies to: signal.station, which validate() has checked is one of the type's steps."""
    types = json.loads((repo / "tools/atlas/catalog.json").read_text(encoding="utf-8"))["types"]
    validate(types, {r["id"] for r in load_protos(repo)["rpcs"]})
    suites = load_suites(repo)
    for t in types:
        if "patch" not in t:  # base_from None: the diff is against the suite's is_default scenario
            t["patch"] = derive_patch(suites, t["derived_from"], None) if t["derived_from"] else {}
        t["patch_station"] = t["signal"]["station"]
    return types


def validate(types: list[dict], stations: set) -> list[dict]:
    """types, unchanged, or a ValueError naming the first problem. stations: the RPC ids a step may name."""
    ids = [t["id"] for t in types]
    for t in types:
        tid, steps, signal = t["id"], [s["station"] for s in t["steps"]], t["signal"]
        if ids.count(tid) > 1:
            raise ValueError(f"duplicate type id {tid!r}")
        if t["family"] not in FAMILIES:
            raise ValueError(f"{tid}: unknown family {t['family']!r}")
        if t["base"] is not None and t["base"] not in ids:
            raise ValueError(f"{tid}: base {t['base']!r} is not a type id")
        for s in steps:
            if s not in stations:
                raise ValueError(f"{tid}: step station {s!r} is not an RPC in the protos")
        if signal["station"] not in steps:
            raise ValueError(f"{tid}: signal.station {signal['station']!r} is not one of its steps")
        if signal["missing"] not in MISSING:
            raise ValueError(f"{tid}: signal.missing {signal['missing']!r} is not 'same' or 'unknown'")
        if not SIDE_STEPS.issuperset(t["side_steps"]):
            raise ValueError(f"{tid}: side_steps {t['side_steps']} not all in {sorted(SIDE_STEPS)}")
    return types


def _suite(path: str) -> str:
    return "/".join(path.split("/", 2)[:2])


def _scenario(suites: dict, path: str) -> dict:
    """grpc_req of "Service/Rpc/scenario": the first two segments name the suite."""
    *suite, name = path.split("/", 2)
    try:
        return suites["/".join(suite)]["scenarios"][name]["grpc_req"]
    except KeyError:
        raise ValueError(f"{path}: no such regression scenario") from None


def derive_patch(suites: dict, derived_from: str, base_from: Optional[str]) -> dict:
    """Merge patch (RFC 7386, leaves only, IGNORED_KEYS left out) from a reference request to derived_from's
    grpc_req. The reference is base_from's scenario when both are in one suite, else that suite's is_default
    scenario; with neither, {}."""
    new, suite = _scenario(suites, derived_from), _suite(derived_from)
    if base_from and _suite(base_from) == suite:
        return _diff(new, _scenario(suites, base_from))
    ref = next((s["grpc_req"] for s in suites[suite]["scenarios"].values() if s["is_default"]), None)
    return {} if ref is None else _diff(new, ref)


def _diff(new: dict, old: dict) -> dict:
    """Leaves new adds or changes, plus None for each key only old has (null and absent are the same). A leaf with
    the placeholder on either side is filled in at runtime, so it is no change. IGNORED_KEYS never appear."""
    out = {k: None for k, v in old.items() if k not in IGNORED_KEYS and new.get(k) is None and v is not None}
    for k, v in new.items():
        if k in IGNORED_KEYS:
            continue
        was = old.get(k)
        if isinstance(v, dict):
            sub = _diff(v, was if isinstance(was, dict) else {})
            if sub:
                out[k] = sub
        elif v is not None and v != was and PLACEHOLDER not in (v, was):
            out[k] = v
    return out


def _holds(body, field: str, value) -> bool:
    """field == value in a dict at any depth of body. The types must match too, so a flag's True never matches 1."""
    if isinstance(body, dict):
        v = body.get(field)
        return (v == value and type(v) is type(value)) or any(_holds(x, field, value) for x in body.values())
    return isinstance(body, list) and any(_holds(x, field, value) for x in body)


def discover(signals: list[dict], catalog: list[dict], suites: dict, e2e: list[str], repo: Path = ROOT) -> list[dict]:
    """Payment types found in code but not named: the shape signals no catalog type uses, then the e2e ids that no
    type's verified_by.e2e names, branch operations excluded. A type uses a signal when the signal's field is one of
    its signal.identifiers; when field=value (enum) or field=true (flag) appears at any depth of its derived_from
    request or explicit patch; or, for an rpc signal, when that rpc is one of its steps."""
    uses = [(t["signal"]["identifiers"], {s["station"] for s in t["steps"]},
             [t.get("patch") or {}] + ([_scenario(suites, t["derived_from"])] if t["derived_from"] else []))
            for t in catalog]

    def used(s: dict) -> bool:
        if s["kind"] == "rpc":
            return any(s["station"] in steps for _, steps, _ in uses)
        return any(s["field"] in ids or any(_holds(b, s["field"], s["value"]) for b in bodies)
                   for ids, _, bodies in uses)

    named = {i for t in catalog for i in t["verified_by"]["e2e"]}
    return ([{**{k: s[k] for k in ("id", "label", "kind", "station", "src")}, "ev": "declared"}
             for s in signals if not used(s)]
            + [{"id": i, "label": i, "kind": "e2e", "station": None, "src": _e2e_src(repo, i), "ev": "declared"}
               for i in e2e if i not in named and not i.removeprefix("planned:").startswith(BRANCH_E2E)])


def _e2e_src(repo: Path, e2e_id: str) -> dict:
    """Line 1 of a planned id's .planned.ts file, or the catalog.ts line holding the id. The ids are read with
    parse_catalog_ids' tokenizer, so a commented-out copy of an id never matches."""
    if e2e_id.startswith("planned:"):
        return {"file": (E2E / (e2e_id[len("planned:"):] + ".planned.ts")).as_posix(), "line": 1}
    path = repo / E2E / "catalog.ts"
    text = path.read_text(encoding="utf-8")
    for tok in ARRAY_TOKEN.finditer(text, re.search(r"\bscenarioIds\s*=\s*\[", text).end()):
        if tok.lastgroup == "end":
            break
        if e2e_id in (tok.group("id"), tok.group("sq_id")):
            return src(repo, path, line_of(text, tok.start()))
    raise ValueError(f"{rel(repo, path)}: no scenario id {e2e_id!r} in scenarioIds")
