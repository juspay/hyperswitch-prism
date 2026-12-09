"""Join the scans and a probe run into atlas.json (schema 1) plus one detail file per connector.

Per connector and station: a status (implemented / stub / unsupported / unknown) with its evidence and source line, then
the support roll-up of every named payment type x payment method. Where source and probe disagree, a warning says so.
"""
import re
import subprocess
from collections import Counter
from datetime import datetime, timezone
from pathlib import Path
from typing import Callable, Optional

import catalog
from crosswalk import (ALIASES, BODY_KINDS, FAMILIES, MACRO_FORMAT, MARKER_TO_STATION, MARKERLESS, PHASES,
                       PM_AWARE_FLOWS, PRE_STEP_HOOKS, SIDE_STEPS, SKIPPED_HOOKS, STATION_ORDER)
from probe_data import infer_auth, load_probe, wire_format
from scan_connectors import TEST_FILE, scan_connectors, signal_refs
from scan_protos import docs, load_protos, shape_signals
from scan_tests import load_base_url_srcs, load_base_urls, load_connector_specs, load_e2e_catalog, load_suites
from util import line_of, mask, src

REPO_URL = "https://github.com/juspay/hyperswitch-prism"
STATES = ("works", "same", "no", "unknown")
WEBHOOK_FLOWS = {"parse_event", "handle_event"}  # incoming webhook bodies (url ""): never auth or format evidence
FROM_PROBE = {"not_implemented": "stub", "not_supported": "unsupported"}
RUNTIME_STUB = "transformer returns not-implemented at runtime"  # R14 (webhook stations only, R32)
# The shared payment-method classifier's error for a variant it can't map yet (domain_types/src/types.rs, the
# `payment_method: Some(_)` arm): raised before any connector code runs, so it says nothing about the connector.
FRAMEWORK_REFUSAL = "The provided payment method variant is not yet supported by this flow"


def norm(s: str) -> str:
    """Join key for connector names across file stems, probe files, config keys and *Config variants."""
    return s.lower().replace("_", "")


def _tail(error: Optional[str]) -> str:
    """" — <probe error>" (at most 160 chars of it) for a reason text, or "" when the probe gave none (R34)."""
    if not error:
        return ""
    return " — " + (error if len(error) <= 160 else error[:159] + "…")


def git_stamp(repo: Path, run=subprocess.run, fetched: bool = True) -> dict:
    """HEAD, branch, dirtiness and distance from origin/main. behind / ahead are None when that can't be read, or when
    this build's fetch failed (fetched=False): an old origin/main ref would show a stale map as fresh (I3). dirty
    counts untracked files too (`git status --porcelain`, ignored files excluded), and a git failure raises (I4)."""
    def git(*args) -> Optional[str]:
        p = run(["git", *args], cwd=repo, capture_output=True, text=True)
        return p.stdout.strip() if p.returncode == 0 else None

    commit = git("rev-parse", "HEAD")
    if not commit:
        raise RuntimeError(f"cannot read HEAD of {repo}")
    status = git("status", "--porcelain")
    if status is None:
        raise RuntimeError(f"git status failed in {repo}, so dirtiness is unknown")
    counts = git("rev-list", "--left-right", "--count", "origin/main...HEAD") if fetched else None
    behind, ahead = (int(n) for n in counts.split()) if counts else (None, None)
    return {"commit": commit, "short": git("rev-parse", "--short", "HEAD"),
            "branch": git("rev-parse", "--abbrev-ref", "HEAD"),
            "built_at": datetime.now(timezone.utc).isoformat(timespec="seconds"), "dirty": bool(status),
            "behind": behind, "ahead": ahead, "repo_url": REPO_URL}


# ---- roll-up -----------------------------------------------------------------------------------------------------

def steps_for(conn: dict, t: dict) -> list:
    """The connector's always-on pre-steps (no customer creation for a guest type), then the type's steps; an optional
    step the connector doesn't implement is dropped."""
    customer = PRE_STEP_HOOKS["should_create_connector_customer"]
    pre = [s for s in conn["pre_steps"] if not (t["guest"] and s == customer)]
    own = [s["station"] for s in t["steps"]
           if not s.get("optional") or (conn["stations"].get(s["station"]) or {}).get("status") == "implemented"]
    return list(dict.fromkeys(pre + own))


def station_state(st: dict, pm: Optional[str]) -> str:
    """One connector's state at one station: what the roll-up reads and what every view shows (I2). Only a
    "supported" probe status confirms a step (R32): the pm's for pm-aware flows (pms), else the default. A pm the
    probe refuses (not_implemented / not_supported) is "no", unless the station lists it in probe_gaps (R34)."""
    if st["status"] in ("stub", "unsupported"):
        return "no"
    pms = st.get("pms")
    ps = st.get("probe") if pms is None else pms.get(pm)
    if st["status"] != "implemented" or (pms is not None and pm in (st.get("probe_gaps") or ())):
        return "unknown"
    return "works" if ps == "supported" else "no" if pms is not None and ps in FROM_PROBE else "unknown"


def rollup(conn: dict, t: dict, pm: str, sigs: dict, labels: Optional[dict] = None,
           errors: Optional[dict] = None) -> tuple:
    """(state, reason, station, ev, src) for one payment type and payment method. station is the failing step for
    "no", the signal station for "same", the first unconfirmed step for "unknown", None for "works". ev is what
    decided the cell (I1): "ran" for probe steps alone, "declared" for a signal reference, "inferred" for a
    convergence; src the code that decided it, when one line did (M10). sigs: signal_refs() over the type's
    identifiers; errors: {(station, pm or "default"): probe error}, appended to probe-based reasons."""
    name, err = (labels or {}).get, (errors or {}).get
    unknown = None
    for sid in steps_for(conn, t):
        st = conn["stations"].get(sid) or {"status": "unknown"}
        state, key = station_state(st, pm), "default" if st.get("pms") is None else pm
        if state == "no" and st["status"] != "implemented":
            text = f"{name(sid, sid)}: {st.get('reason') or st['status']}"
            return "no", text, sid, st.get("ev", "declared"), st.get("src")
        if state == "no":
            return "no", f"{name(sid, sid)}: {pm} refused by probe{_tail(err((sid, pm)))}", sid, "ran", None
        if state == "unknown" and unknown is None:  # "ran" when the probe said something there, else nothing did
            probed = (st.get("probe") if st.get("pms") is None else st["pms"].get(pm)) is not None
            unknown = (sid, key, "ran" if probed else "inferred")
    if unknown:
        return "unknown", "probe could not confirm every step" + _tail(err(unknown[:2])), unknown[0], unknown[2], None
    signal, ids = t["signal"], t["signal"]["identifiers"]
    read = [sigs[i]["read"][0] for i in ids if (sigs.get(i) or {}).get("read")]
    refusing = [i for i in ids if (sigs.get(i) or {}).get("refused")]
    if refusing and not read:  # R43: only refusals, no real read
        where = sigs[refusing[0]]["refused"][0]
        return ("no", f"connector refuses {refusing[0]} ({where['file']}:{where['line']})", signal["station"],
                "declared", where)
    if ids and not read:  # C3: a name match that misses is static evidence only, never "no"
        text = (f"{', '.join(ids)} not found in connector code, and the probe never runs this variant"
                if signal["missing"] == "unknown" else f"{', '.join(ids)} not read; same request as {t['base']}")
        return signal["missing"], text, signal["station"], "declared", None
    if not ids and t["base"]:
        return "same", f"identical to {t['base']} at prism level", signal["station"], "inferred", None
    return ("works", "", None, "declared", read[0]) if ids else ("works", "", None, "ran", None)


# ---- station facts per connector ---------------------------------------------------------------------------------

def _fact(status: str, reason: str, ev: str, where: Optional[dict], http_method: Optional[str] = None) -> dict:
    return {"status": status, "reason": reason, "ev": ev, "src": where, "http_method": http_method}


def _warn(kind: str, connector: Optional[str], station: Optional[str], detail: str) -> dict:
    return {"kind": kind, "connector": connector, "station": station, "detail": detail}


def _some(names: list, n: int = 5) -> str:
    return ", ".join(names[:n]) + (", …" if len(names) > n else "")


def _first_error(entries: dict) -> str:
    return next((e["error"] for e in entries.values() if e["error"]), "")


def _from_probe(entries: dict, find_src: Optional[Callable[[], Optional[dict]]] = None) -> dict:
    """A fact from probe entries alone: one shared not_implemented / not_supported -> stub / unsupported; supported ->
    implemented, but only where find_src() locates the code doing it; anything else -> unknown."""
    statuses = {e["status"] for e in entries.values()}
    if len(statuses) == 1 and statuses <= set(FROM_PROBE):
        got = statuses.pop()
        return _fact(FROM_PROBE[got], _first_error(entries) or f"probe: {got}", "ran", None)
    where = find_src() if find_src and "supported" in statuses else None
    if where:
        return _fact("implemented", "", "ran", where)
    reason = _first_error(entries) or (f"probe: {', '.join(sorted(statuses))}" if entries else "not probed")
    return _fact("unknown", reason, "ran" if entries else "inferred", None)


def _fn_src(repo: Path, conn: dict, fn: str) -> Optional[dict]:
    """Where the connector's own non-test code defines `fn <fn>` (comments and strings skipped), or None."""
    for f in conn["dir_files"]:
        if not TEST_FILE.search(f):
            text = (repo / f).read_text(encoding="utf-8")
            m = re.search(rf"\bfn\s+{fn}\b", mask(text))
            if m:
                return src(repo, repo / f, line_of(text, m.start()))
    return None


def _markerless(repo: Path, conn: dict, sid: str, entries: dict, stations: dict) -> dict:
    """Rulings for stations with no flow marker (MARKERLESS)."""
    own = (entries.get("default") or {}).get("status")
    delegate = MARKERLESS[sid]
    if delegate:  # Token* / Proxy*: the delegate's implementation, confirmed by this station's own probe entry
        d = stations.get(delegate) or {}
        if d.get("status") == "implemented" and own == "supported":
            return _fact("implemented", "", "ran", d["src"])
        return _from_probe(entries)
    if sid == "PaymentService.VerifyRedirectResponse":
        return _from_probe(entries, lambda: _fn_src(repo, conn, "process_redirect_response"))
    if "get_event_type" in conn["webhooks"]:  # EventService.ParseEvent / HandleEvent
        return _fact("implemented", "", "ran" if own == "supported" else "declared", conn["webhooks_src"]["get_event_type"])
    if not conn["webhooks"]:
        return _fact("unsupported", "no IncomingWebhook impl", "declared", None)
    return _fact("unknown", "IncomingWebhook impl has no get_event_type", "declared", None)


def _station_warnings(cid: str, sid: str, fact: dict, kind: Optional[str], entries: dict, samples: list) -> list:
    out = []
    errors = [pm for pm, e in entries.items() if e["status"] == "error"]
    if fact["status"] == "implemented" and errors:
        where = f" on {len(errors)}/{len(entries)} pms, e.g. {errors[0]}" if len(entries) > 1 else ""
        out.append(_warn("impl_probe_error", cid, sid, f"probe error{where}: {entries[errors[0]]['error']}"))
    if fact["status"] == "implemented" and fact["pms"] is None and fact["probe"] in FROM_PROBE:  # R32
        out.append(_warn("probe_disagrees", cid, sid,
                         f"source implements it, but the probe says {fact['probe']}" + _tail(_first_error(entries))))
    supported = [pm for pm, e in entries.items() if e["status"] == "supported"]
    if fact["status"] != "implemented" and supported:
        out.append(_warn("probe_without_impl", cid, sid,
                         f"probe supported ({_some(supported, 3)}) but status is {fact['status']}"))
    seen = sorted({wire_format(s) for _, s in samples} - {"none"})  # M2: no captured body is not a format
    if kind in BODY_KINDS and seen and seen != [MACRO_FORMAT[kind]]:
        out.append(_warn("format_mismatch", cid, sid,
                         f"macro curl_request {kind} ({MACRO_FORMAT[kind]}) but the probe sample is {', '.join(seen)}"))
    return out


def connector_stations(repo: Path, conn: dict, probe: dict, flow_keys: dict) -> tuple:
    """({station: fact}, warnings) for one scanned connector. probe: its {flow_key: {pm: entry}} ({} if unprobed);
    flow_keys: {station: probe flow key} for every station to resolve. A station with no source flow, no ruling and
    no probe entry is left out (the roll-up reads it as unknown)."""
    flows = {MARKER_TO_STATION[m]: f for m, f in conn["flows"].items() if m in MARKER_TO_STATION}
    tokenize = PRE_STEP_HOOKS["should_do_payment_method_token"]
    tokenizes = "should_do_payment_method_token" in conn["pre_steps"]  # always or conditional
    stations, warns = {}, []
    for sid in sorted(flow_keys, key=lambda s: s in MARKERLESS):  # markerless last: they read their delegate
        entries, flow, kind = probe.get(flow_keys[sid]) or {}, flows.get(sid), None
        if flow:
            fact, kind = _fact(flow["status"], flow["reason"], "declared", flow["src"], flow["http_method"]), flow["kind"]
        elif sid in MARKERLESS:
            fact = _markerless(repo, conn, sid, entries, stations)
        elif entries:
            fact = _from_probe(entries)
        else:
            continue
        statuses = {pm: e["status"] for pm, e in entries.items()}
        if (flow_keys[sid] in WEBHOOK_FLOWS and fact["status"] == "implemented" and fact["ev"] == "declared"
                and set(statuses.values()) == {"not_implemented"}):
            fact.update(status="stub", ev="ran", reason=RUNTIME_STUB)  # R14, kept by R32 for webhook stations only
        samples = sorted(((pm, e["sample"]) for pm, e in entries.items() if e["status"] == "supported" and e["sample"]
                          and flow_keys[sid] not in WEBHOOK_FLOWS), key=lambda x: x[0] != "Card")  # Card first
        pm_aware = flow_keys[sid] in PM_AWARE_FLOWS
        # R34: pm refusals the probe can't be trusted on (a local flow sends nothing; a connector that tokenizes first
        # refuses the raw card the probe sends to its later steps; the probe's capture method) are gaps, not "no".
        # I8: so is a FRAMEWORK_REFUSAL, and every other pm refused with one identical error (cashtocode: "The given
        # currency is not configured…"): that is the probe's request or config, not a payment-method fact.
        framework = {pm for pm, e in entries.items() if FRAMEWORK_REFUSAL in (e["error"] or "")}
        own = [e for pm, e in entries.items() if pm not in framework]
        uniform = len(own) > 1 and {e["status"] for e in own} <= set(FROM_PROBE) and len({e["error"] for e in own}) == 1
        gaps = [pm for pm, e in entries.items() if fact["status"] == "implemented" and e["status"] in FROM_PROBE
                and (pm in framework or uniform or kind == "local" or (tokenizes and sid != tokenize)
                     or "capture" in (e["error"] or "").lower())]
        fact.update(format=MACRO_FORMAT.get(kind) or (wire_format(samples[0][1]) if samples else None),
                    http_method=fact["http_method"] or (samples[0][1]["method"].upper() if samples else None),
                    probe=None if pm_aware else statuses.get("default"), pms=statuses if pm_aware else None,
                    probe_gaps=gaps if pm_aware else None)
        fact.update(state=None if pm_aware else station_state(fact, None),  # I2: the views read these, never re-derive
                    pm_states={pm: station_state(fact, pm) for pm in statuses} if pm_aware else None)
        stations[sid] = fact
        warns += _station_warnings(conn["id"], sid, fact, kind, entries, samples)
        gaps = [pm for pm in gaps if pm not in framework]  # every connector has these: no warning for them
        if pm_aware and gaps:
            why = ("a local flow sends no HTTP request" if kind == "local" else
                   "the connector tokenizes first" if tokenizes and sid != tokenize else
                   "every payment method refused with one error" if uniform else "the probe's capture method")
            warns.append(_warn("probe_disagrees", conn["id"], sid, f"source implements it, but the probe refuses "
                               f"{len(gaps)}/{len(entries)} pms ({_some(gaps, 3)}), read as a probe gap: {why}"
                               + _tail(_first_error({pm: entries[pm] for pm in gaps}))))
    return stations, warns


# ---- connectors ----------------------------------------------------------------------------------------------------

def _by_norm(d: dict, what: str) -> dict:
    out = {}
    for k, v in d.items():
        if norm(k) in out:
            raise ValueError(f"{what}: two names normalise to {norm(k)!r} (one is {k!r})")
        out[norm(k)] = v
    return out


def _auth_sample(probe: dict) -> Optional[dict]:
    """The first supported sample: authorize/Card, any authorize pm, then any flow's default (webhooks excluded)."""
    auth = probe.get("authorize", {})
    order = [auth.get("Card"), *auth.values(), *(pms.get("default") for k, pms in probe.items() if k not in WEBHOOK_FLOWS)]
    return next((e["sample"] for e in order if e and e["status"] == "supported" and e["sample"]), None)


def _formats(conn: dict, probe: dict) -> list:
    """Probe content types of supported samples (webhooks excluded) plus declared macro kinds; "none" (no body, no
    content-type) is not a format."""
    seen = {wire_format(e["sample"]) for k, pms in probe.items() if k not in WEBHOOK_FLOWS
            for e in pms.values() if e["status"] == "supported" and e["sample"]}
    seen |= {MACRO_FORMAT[f["kind"]] for f in conn["flows"].values() if f["kind"] in MACRO_FORMAT}
    return sorted(seen - {"none"})


def _samples(probe: dict, flow_keys: dict) -> dict:
    """{station: {pm: request}} for every probe entry that carries a sample or an error."""
    out = {}
    for sid, key in flow_keys.items():
        for pm, e in (probe.get(key) or {}).items():
            if e["sample"] or e["error"]:
                s = e["sample"] or {}
                out.setdefault(sid, {})[pm] = {**{k: s.get(k) for k in ("url", "method", "headers", "body")},
                                               "proto_request": e["proto_request"], "error": e["error"]}
    return out


def _connector(repo: Path, c: dict, probe: dict, ctx: dict) -> tuple:
    """(connector, detail, warnings) for one scanned connector."""
    cid, key, payment = c["id"], norm(c["id"]), c["kind"] == "payment"
    unknown_hooks = sorted(set(c["pre_steps"]) - set(PRE_STEP_HOOKS) - set(SKIPPED_HOOKS))
    if unknown_hooks:
        raise ValueError(f"{cid}: ValidationTrait hooks {unknown_hooks} are in neither PRE_STEP_HOOKS nor SKIPPED_HOOKS")
    probe = probe if payment else {}  # R22: an authenticator keeps its source-declared status
    stations, warns = connector_stations(repo, c, probe, ctx["flow_keys"])
    hooks = {PRE_STEP_HOOKS[h]: v for h, v in c["pre_steps"].items() if h in PRE_STEP_HOOKS}
    sigs = signal_refs(repo, c, ctx["identifiers"]) if payment else {}
    out = {
        "id": cid, "name": docs.display_name(cid), "kind": c["kind"], "authenticator": not payment,
        "src": {"file": c["file"], "line": 1},
        "auth": infer_auth(_auth_sample(probe), c["pre_steps"]), "auth_src": c["auth_src"],
        "formats": _formats(c, probe),
        "base_urls": ctx["base_urls"].get(key, {}), "base_url_srcs": ctx["base_url_srcs"].get(key, {}),
        "credentials": ctx["credentials"].get(key),
        "pre_steps": sorted((s for s, v in hooks.items() if v == "always"), key=ctx["rank"].__getitem__),
        "pre_steps_conditional": sorted((s for s, v in hooks.items() if v == "conditional"), key=ctx["rank"].__getitem__),
        "pre_steps_src": {PRE_STEP_HOOKS[h]: c["pre_steps_src"][h] for h in c["pre_steps"] if h in PRE_STEP_HOOKS},
        "webhooks": c["webhooks"], "webhooks_src": c["webhooks_src"],
        "supported_suites": (ctx["specs"].get(key) or {}).get("supported_suites") or [],
        "stations": stations,
        "signals": {i: {"read": bool(r["read"]), "refused": bool(r["refused"] and not r["read"]), "ev": "declared",
                        "src": (r["read"] or r["refused"] or [None])[0]} for i, r in sigs.items()},  # M10
        "support": {}, "reasons": {}, "type_steps": {},
    }
    samples = _samples(probe, ctx["flow_keys"])
    errors = {(sid, pm): s["error"] for sid, pms in samples.items() for pm, s in pms.items() if s["error"]}
    if payment:
        if not probe:  # I5: a probe file that never got written reads all-? otherwise, with no word why
            warns.append(_warn("unprobed_connector", cid, None, "no probe output for this payment connector, so "
                               "every step reads ?"))
        for t in ctx["types"]:
            out["type_steps"][t["id"]] = steps_for(out, t)
            for pm in t["pms"]:
                state, text, at, ev, where = rollup(out, t, pm, sigs, ctx["labels"], errors)
                out["support"].setdefault(t["id"], {})[pm] = state
                out["reasons"].setdefault(t["id"], {})[pm] = {"text": text, "station": at, "ev": ev, "src": where}
    else:
        warns.append(_warn("unprobed_authenticator", cid, None, "the probe iterates payment connectors only, so these "
                           "stations are source-declared and the connector is left out of payment-type support"))
    out["summary"] = dict.fromkeys(STATES, 0)
    for t in ctx["types"]:
        if t["id"] in out["support"]:
            out["summary"][out["support"][t["id"]][t["pms"][0]]] += 1
    return out, {"samples": samples, "dir_files": c["dir_files"]}, warns


# ---- atlas ---------------------------------------------------------------------------------------------------------

def _check_crosswalk(rpcs: list) -> None:
    """Every station the crosswalk names is an RPC, and the tables agree with the catalog's ids."""
    ids, keys = {r["id"] for r in rpcs}, Counter(r["flow_key"] for r in rpcs if r["flow_key"])
    named = ({s for _, s in STATION_ORDER} | set(MARKER_TO_STATION.values()) | set(MARKERLESS) | set(ALIASES)
             | set(PRE_STEP_HOOKS.values()) | {s for s in MARKERLESS.values() if s})
    problems = [f"{s} is not an RPC in services.proto" for s in sorted(named - ids)]
    problems += [f"flow key {k!r} is shared by {n} RPCs" for k, n in keys.items() if n > 1]
    if len(set(MARKER_TO_STATION.values())) < len(MARKER_TO_STATION) or set(MARKERLESS) & set(MARKER_TO_STATION.values()):
        problems.append("a station has two flow markers, or a marker and a MARKERLESS entry")
    if {f["id"] for f in FAMILIES} != catalog.FAMILIES | {"discovered"} or {s["id"] for s in SIDE_STEPS} != catalog.SIDE_STEPS:
        problems.append("FAMILIES / SIDE_STEPS ids differ from catalog.py's")
    if {p for p, _ in STATION_ORDER} - {p["id"] for p in PHASES}:
        problems.append("STATION_ORDER uses a phase PHASES doesn't list")
    if problems:
        raise ValueError("crosswalk: " + "; ".join(problems))


def _stations(protos: dict, suites: dict, labels: dict) -> list:
    """Every RPC in services.proto: metro stations in STATION_ORDER, then the rest (phase "other") in proto order."""
    rank, phase = {s: i for i, (_, s) in enumerate(STATION_ORDER)}, {s: p for p, s in STATION_ORDER}
    marker = {s: m for m, s in MARKER_TO_STATION.items()}
    out = []
    for r in sorted(protos["rpcs"], key=lambda r: rank.get(r["id"], len(rank))):
        suite = r["id"].replace(".", "/", 1)
        out.append({"id": r["id"], "label": labels[r["id"]], "phase": phase.get(r["id"], "other"),
                    "flow_key": r["flow_key"], "marker": marker.get(r["id"]), "aliases": ALIASES.get(r["id"], []),
                    "request": r["request"], "response": r["response"], "description": r["description"],
                    "ev": "declared", "src": r["src"], "request_src": protos["message_src"][r["request"]],
                    "tests": {"suite": suite if suite in suites else None,
                              "scenarios": list(suites[suite]["scenarios"]) if suite in suites else []}})
    return out


def _pm_families(probe: dict) -> list:
    """The docs generator's payment-method categories, plus "Other" for probed pms it doesn't list."""
    fams = [{"id": cat.lower().replace(" ", "_"), "label": cat, "pms": [{"id": k, "label": v} for k, v in pms]}
            for cat, pms in docs._PROBE_PM_BY_CATEGORY]
    listed = {pm["id"] for f in fams for pm in f["pms"]}
    rest = sorted({pm for p in probe.values() for pm in p.get("authorize", {})} - listed)
    return fams + ([{"id": "other", "label": "Other", "pms": [{"id": k, "label": k} for k in rest]}] if rest else [])


def build_model(repo: Path, probe_dir: Path, fetched: bool = True) -> tuple:
    """(atlas, details): atlas.json schema 1 and {connector id: detail}. fetched: this build refreshed origin/main."""
    protos, suites = load_protos(repo), load_suites(repo)
    rpcs = protos["rpcs"]
    _check_crosswalk(rpcs)
    names = Counter(r["rpc"] for r in rpcs)
    labels = {r["id"]: r["rpc"] if r["service"] == "PaymentService" or names[r["rpc"]] == 1 else r["id"] for r in rpcs}
    types = [{**t, "named": True, "ev": t.get("ev") or ("tested" if t["derived_from"] else "inferred")}
             for t in catalog.load_catalog(repo)]
    source, probe = scan_connectors(repo), load_probe(probe_dir)
    joined, by_norm = _by_norm(source, "connector source"), _by_norm(probe, "probe output")
    ctx = {"types": types, "labels": labels, "flow_keys": {r["id"]: r["flow_key"] for r in rpcs},
           "rank": {s: i for i, (_, s) in enumerate(STATION_ORDER)},
           "identifiers": sorted({i for t in types for i in t["signal"]["identifiers"]}),
           "base_urls": _by_norm(load_base_urls(repo), "base URLs"),
           "base_url_srcs": _by_norm(load_base_url_srcs(repo), "base URL srcs"),
           "specs": _by_norm(load_connector_specs(repo), "connector specs"),
           "credentials": _by_norm(protos["connector_configs"], "ConnectorSpecificConfig")}
    warnings = [_warn("unjoined_name", name, None, "probe output names no connector in source")
                for name in sorted(probe) if norm(name) not in joined]
    connectors, details, unmapped = [], {}, {}
    for cid in sorted(source):
        out, detail, warns = _connector(repo, source[cid], by_norm.get(norm(cid), {}), ctx)
        connectors.append(out)
        details[cid] = detail
        warnings += warns
        for m in source[cid]["flows"]:
            if m not in MARKER_TO_STATION:
                unmapped.setdefault(m, []).append(cid)
    warnings += [_warn("unmapped_marker", None, None, f"flow marker {m} ({len(cs)} connectors: {_some(cs)}) maps to "
                       "no station") for m, cs in sorted(unmapped.items())]
    known = set(ctx["flow_keys"].values())
    keys = Counter(k for flows in probe.values() for k in flows if k not in known)
    warnings += [_warn("unmapped_probe_flow", None, None, f"probe flow {k!r} matches no RPC flow key ({n} connectors)")
                 for k, n in sorted(keys.items())]
    atlas = {"schema": 1, "build": git_stamp(repo, fetched=fetched), "phases": PHASES,
             "stations": _stations(protos, suites, labels),
             "side_steps": SIDE_STEPS, "families": FAMILIES, "payment_types": types,
             "discovered": catalog.discover(shape_signals(protos), types, suites, load_e2e_catalog(repo), repo),
             "pm_families": _pm_families(probe), "connectors": connectors, "warnings": warnings}
    return atlas, details
