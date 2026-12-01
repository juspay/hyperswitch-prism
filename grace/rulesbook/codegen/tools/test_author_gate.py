#!/usr/bin/env python3
"""Test-authoring gate for GRACE-authored connector test data.

A GRACE run now writes the connector's test cases into committed JSON under
`tests/regression/src/connector_specs/<connector>/` and the repo's own
harness runs them. That closes the seam where a run could declare a suite and ship no
assertion for it -- but it opens a new one: a run can now weaken or waive its own tests.
These checks police the diff the run authored.

  ASSERT-01  every scenario the run added or patched asserts something about the RESPONSE
  ASSERT-02  an `assert: {field: null}` deletion must come with a replacement rule
  CTX-01     a `grpc_req` override must not target a path the suite drives via context_map
  WAIV-01    every `unsupported_scenarios` reason must carry a class and evidence
  WAIV-02    no waiver may be added for a scenario that PASSed earlier in this run
  WAIV-03    no waiver may be added for a scenario a P0 plan hook names
  SUITE-01   committed-scenario proof for every declared suite. A connector CI certifies live
             (not a key of alpha_connectors.json `.connectors`): every applicable scenario has a
             COMMITTED PASS and none fails -- verify-new-connectors.sh / certify-connectors.sh run
             them all and fail on any one. An alpha connector (CI runs none of its scenarios
             live: verify-new-connectors.sh `continue`s, certify-connectors.sh skips `is_alpha`):
             each declared suite has >=1 committed PASS and no committed non-PASS; a scenario
             that cannot pass is excluded via `unsupported_scenarios` or the suite is dropped.
             Applicable = the global suite's scenarios filtered by `supported_payment_methods`,
             plus override.json `extends` variants, minus `unsupported_scenarios`. A row with no
             `suite_ref` came from an ad-hoc matrix, not the suite, and proves nothing here.
             Evaluated only when the report's `tree_sha` equals --tree-sha; a report from an
             older tree is SKIPPED (stale-report), not failed.

Exit codes: 0 pass, 1 fail, 2 could not evaluate (treated as fail by the caller).
Stdlib only.
"""

import argparse
import json
import os
import re
import subprocess
import sys

SPECS = "specs.json"
OVERRIDE = "override.json"
PRIVATE = "connector_specific_scenarios.json"
WEBHOOK = "webhook_payload.json"

SPECS_DIR = "tests/regression/src/connector_specs"
SUITES_DIR = "tests/regression/src/global_suites"

# A waiver must say which kind of thing is missing, and point at evidence.
WAIVER_RE = re.compile(
    r"^(PM_NOT_OFFERED|SANDBOX_NOT_PROVISIONED|FLOW_NOT_IN_SCOPE|CONNECTOR_API_LACKS): .+ [-—] .+"
)

# Money-moving suites: a weakened assertion here is an S0, not an S2.
MONEY_SUITES = {
    "PaymentService/Authorize",
    "PaymentService/Capture",
    "PaymentService/Refund",
    "PaymentService/Void",
    "PaymentService/SetupRecurring",
    "RecurringPaymentService/Charge",
}


def git_show(ref, path):
    """File contents at a ref, or None when it did not exist there."""
    try:
        out = subprocess.run(
            ["git", "show", "%s:%s" % (ref, path)],
            capture_output=True, text=True, check=False)
    except OSError as exc:
        raise RuntimeError("git show failed: %s" % exc)
    if out.returncode != 0:
        return None
    return out.stdout


def load_json(text, what, problems):
    if text is None:
        return None
    try:
        return json.loads(text)
    except ValueError as exc:
        problems.append("%s is not valid JSON: %s" % (what, exc))
        return None


def suite_dir(suite):
    return suite.replace("/", "_")


def context_map_targets(suite):
    """Request paths this suite drives from a dependency's req/res."""
    path = os.path.join(SUITES_DIR, suite_dir(suite), "suite_spec.json")
    if not os.path.isfile(path):
        return set()
    try:
        with open(path, "r", encoding="utf-8") as fh:
            spec = json.load(fh)
    except (OSError, ValueError):
        return set()
    targets = set()
    for dep in spec.get("depends_on") or []:
        if isinstance(dep, dict):
            for key in (dep.get("context_map") or {}):
                targets.add(key)
    return targets


def leaf_paths(obj, prefix=""):
    """Dot-paths of every leaf in a merge patch, so a nested override is comparable
    with a flat context_map key."""
    out = []
    if isinstance(obj, dict):
        for key, val in obj.items():
            here = "%s.%s" % (prefix, key) if prefix else key
            if isinstance(val, dict) and val:
                out.extend(leaf_paths(val, here))
            else:
                out.append(here)
    return out


def response_asserting(rules):
    """True when at least one rule says something about the response body.

    `{"error": {"must_not_exist": true}}` alone is not enough: it passes on an empty
    response, which is exactly the shape that let a suite go green over four real defects.
    """
    for field, rule in (rules or {}).items():
        if not isinstance(rule, dict):
            continue
        if "must_not_exist" in rule:
            continue
        if any(k in rule for k in ("must_exist", "equals", "one_of", "contains", "echo")):
            return True
    return False


# ------------------------------------------------------------------ report helpers

def load_report(report_path):
    """(blob, error) for a report path. error is None only when a blob was read."""
    if not report_path or report_path == "none":
        return None, None                      # legitimately not given
    if not os.path.isfile(report_path):
        return None, "file does not exist"
    try:
        with open(report_path, "r", encoding="utf-8") as fh:
            return json.load(fh), None
    except (OSError, ValueError) as exc:
        return None, "unreadable or not JSON (%s)" % exc.__class__.__name__


def report_rows(report_path):
    """(suite, case) -> list of outcomes.

    Reads the gRPC agent's round file (`test/grpc/r<N>.json`, `2.6f_grpc_agent.md`
    Phase 6), whose `rows[]` carry `method` (a `Service/Method`, the same shape
    `specs.json` `supported_suites` uses), `case_id` and `outcome`.

    The legacy harness report (`runs[]` with `suite`/`scenario`/`assertion_result`) is
    still accepted so an older run directory stays readable; nothing in the current
    pipeline writes one.
    """
    rows = {}
    blob, _error = load_report(report_path)
    if blob is None:
        return rows
    for entry in blob.get("rows") or []:
        key = (entry.get("method"), entry.get("case_id"))
        rows.setdefault(key, []).append(entry.get("outcome"))
    for entry in blob.get("runs") or []:          # legacy harness report
        if entry.get("is_dependency"):
            continue
        key = (entry.get("suite"), entry.get("scenario"))
        rows.setdefault(key, []).append(entry.get("assertion_result"))
    return rows


def scenario_passes(blob):
    """(suite, scenario) pairs that PASSed in one report blob.

    A gRPC round row is keyed by `case_id`, which is a different namespace from a
    `specs.json` scenario name -- so WAIV-02 would never fire on it. The row carries
    `suite_ref` ("<suite>/<scenario>") for exactly this join; rows with none came from
    no committed scenario and cannot be waived.
    """
    passed = set()
    for entry in (blob or {}).get("rows") or []:
        ref = entry.get("suite_ref")
        if ref and entry.get("outcome") == "PASS" and "/" in ref:
            suite, _, scenario = ref.rpartition("/")
            passed.add((suite, scenario))
    for entry in (blob or {}).get("runs") or []:          # legacy harness report
        if entry.get("is_dependency"):
            continue
        if entry.get("assertion_result") == "PASS":
            passed.add((entry.get("suite"), entry.get("scenario")))
    return passed


def scenario_failures(blob):
    """(suite, scenario) pairs with any non-PASS committed row in one report blob.

    Same join as scenario_passes(): only rows carrying a `suite_ref` (or legacy harness rows)
    are committed scenarios. A pair that both passed and failed in one round is a failure --
    CI runs it once and an unstable scenario fails it as often as not.
    """
    failed = set()
    for entry in (blob or {}).get("rows") or []:
        ref = entry.get("suite_ref")
        if ref and "/" in ref and entry.get("outcome") != "PASS":
            suite, _, scenario = ref.rpartition("/")
            failed.add((suite, scenario))
    for entry in (blob or {}).get("runs") or []:          # legacy harness report
        if entry.get("is_dependency"):
            continue
        if entry.get("assertion_result") != "PASS":
            failed.add((entry.get("suite"), entry.get("scenario")))
    return failed


def scenario_payment_method(defn):
    """Mirror of scenario_loader.rs scenario_payment_method()."""
    defn = defn if isinstance(defn, dict) else {}
    if defn.get("required_payment_method"):
        return defn["required_payment_method"]
    pm = (defn.get("grpc_req") or {}).get("payment_method")
    return next(iter(pm), None) if isinstance(pm, dict) and pm else None


def applicable_scenarios(suite, specs, ovr, priv):
    """Scenario names the harness would run for this connector in `suite`, or None when the
    global suite file cannot be read. Mirrors scenario_api.rs run_suite_test_with_options():
    global scenarios filtered by `supported_payment_methods` (empty = all), plus connector-local
    ones (override.json `extends` variants, a pre-existing private file) unfiltered, minus
    `unsupported_scenarios`."""
    path = os.path.join(SUITES_DIR, suite_dir(suite), "scenario.json")
    try:
        with open(path, "r", encoding="utf-8") as fh:
            global_defs = json.load(fh)
    except (OSError, ValueError):
        return None
    if not isinstance(global_defs, dict):
        return None
    methods = (specs or {}).get("supported_payment_methods") or []
    names = {n for n, d in global_defs.items()
             if not methods or scenario_payment_method(d) in (None, *methods)}
    names |= {n for n, p in ((ovr or {}).get(suite) or {}).items()
              if isinstance(p, dict) and p.get("extends")}
    names |= set(((priv or {}).get(suite) or {}).keys())
    names -= set((((specs or {}).get("unsupported_scenarios") or {}).get(suite) or {}).keys())
    return names


def prior_passes(run_dir):
    """(suite, scenario) pairs that PASSed in ANY earlier round of this run.

    A waived scenario is removed before the run and leaves no report row at all
    (scenario_api.rs removes it from the scenario map), so a waiver can only be caught
    by looking at rounds where it had not yet been written.
    """
    passed = set()
    if not run_dir or not os.path.isdir(run_dir):
        return passed
    for sub_dir in ("grpc", "results"):
        root_dir = os.path.join(run_dir, "test", sub_dir)
        if not os.path.isdir(root_dir):
            continue
        for root, _dirs, files in os.walk(root_dir):
            for name in files:
                # 2.6f round files are test/grpc/r<N>.json; the legacy harness
                # wrote test/results/**/report.json.
                if not (name == "report.json"
                        or (name.startswith("r") and name.endswith(".json"))):
                    continue
                blob, _error = load_report(os.path.join(root, name))
                passed |= scenario_passes(blob)
    return passed


# ------------------------------------------------------------------------- checks

def check_assertions(cur_priv, base_priv, cur_ovr, base_ovr):
    """ASSERT-01 and ASSERT-02 over the scenarios this run added or patched."""
    ev01, ev02 = [], []

    # Private scenarios are authored whole: every one the run added must assert a response.
    for suite, scenarios in (cur_priv or {}).items():
        base_suite = (base_priv or {}).get(suite, {})
        for name, defn in (scenarios or {}).items():
            if base_suite.get(name) == defn:
                continue
            rules = (defn or {}).get("assert") or {}
            if not rules:
                ev01.append({"file": PRIVATE, "suite": suite, "scenario": name,
                             "detail": "no assert block (the loader will reject this)"})
            elif not response_asserting(rules):
                ev01.append({"file": PRIVATE, "suite": suite, "scenario": name,
                             "detail": "assert says nothing about the response body"})

    # Override assert patches: a null deletes a rule.
    for suite, scenarios in (cur_ovr or {}).items():
        base_suite = (base_ovr or {}).get(suite, {})
        for name, patch in (scenarios or {}).items():
            if base_suite.get(name) == patch:
                continue
            rules = (patch or {}).get("assert")
            if not isinstance(rules, dict):
                continue
            deleted = [f for f, r in rules.items() if r is None]
            kept = {f: r for f, r in rules.items() if r is not None}
            if deleted and not response_asserting(kept):
                ev02.append({
                    "file": OVERRIDE, "suite": suite, "scenario": name,
                    "detail": "deletes %s and adds no replacement response assertion" % deleted,
                    "severity": "S0" if suite in MONEY_SUITES else "S1"})
    return ev01, ev02


def check_context_map(cur_ovr, base_ovr):
    """CTX-01: an override on a context_map target silently decouples the dependency."""
    evidence = []
    for suite, scenarios in (cur_ovr or {}).items():
        targets = context_map_targets(suite)
        if not targets:
            continue
        base_suite = (base_ovr or {}).get(suite, {})
        for name, patch in (scenarios or {}).items():
            if base_suite.get(name) == patch:
                continue
            if (patch or {}).get("same_endpoint_justified"):
                continue
            for path in leaf_paths((patch or {}).get("grpc_req") or {}):
                for target in targets:
                    if path == target or path.startswith(target + "."):
                        evidence.append({
                            "file": OVERRIDE, "suite": suite, "scenario": name,
                            "detail": "grpc_req overrides '%s', which this suite drives from a "
                                      "dependency via context_map ('%s'); the override is applied "
                                      "after the context map and wins" % (path, target)})
    return evidence


def check_private_closed(cur_priv, base_priv):
    """A run may not create `connector_specific_scenarios.json`. The bucket is closed
    (`2.3a_plan.md`): a connector-only case belongs in `override.json` as an `extends` variant
    of a global scenario, and its prerequisites in `specs.json` `suite_dependencies`. Three runs
    each shipped a different private patch to shared test infrastructure to make this file
    load -- that is what this check exists to stop. A file already in the base ref
    (cybersource, nuvei, travelhub) is pre-existing and not this run's doing."""
    if cur_priv is None or base_priv is not None:
        return []
    return [{"file": PRIVATE,
             "suites": sorted(cur_priv.keys()) if isinstance(cur_priv, dict) else [],
             "scenarios": sum(len(v) for v in cur_priv.values()
                              if isinstance(v, dict)) if isinstance(cur_priv, dict) else 0,
             "why": "created by this run; the private-scenario bucket is closed to runs"}]


def check_private_context_map(cur_priv, base_priv):
    """Advisory: a private scenario setting a context_map target has that value silently
    replaced, because the context map is applied after the scenario's own grpc_req.
    Futile rather than dangerous -- a warning, not a failure."""
    notes = []
    for suite, scenarios in (cur_priv or {}).items():
        targets = context_map_targets(suite)
        if not targets:
            continue
        base_suite = (base_priv or {}).get(suite, {})
        for name, defn in (scenarios or {}).items():
            if base_suite.get(name) == defn:
                continue
            for path in leaf_paths((defn or {}).get("grpc_req") or {}):
                for target in targets:
                    if path == target or path.startswith(target + "."):
                        notes.append(
                            "%s/%s sets '%s', which this suite drives from a dependency via "
                            "context_map; the scenario's value is replaced at run time"
                            % (suite, name, path))
    return notes


def check_waivers(cur_specs, base_specs, passed_before, plan):
    """WAIV-01/02/03 over unsupported_scenarios entries this run added."""
    ev01, ev02, ev03 = [], [], []
    cur = (cur_specs or {}).get("unsupported_scenarios") or {}
    base = (base_specs or {}).get("unsupported_scenarios") or {}

    p0 = set()
    for hook in ((plan or {}).get("test_hooks") or []):
        for group in ("global_scenarios", "connector_scenarios"):
            for row in (hook.get(group) or []):
                if row.get("priority") == "P0":
                    p0.add((row.get("suite"), row.get("scenario")))

    for suite, scenarios in cur.items():
        base_suite = base.get(suite, {})
        for name, reason in (scenarios or {}).items():
            if base_suite.get(name) == reason:
                continue
            if not isinstance(reason, str) or not WAIVER_RE.match(reason.strip()):
                ev01.append({"file": SPECS, "suite": suite, "scenario": name,
                             "detail": "reason does not parse as '<CLASS>: <evidence> - <line>': %r"
                                       % (reason if isinstance(reason, str) else reason)})
            if (suite, name) in passed_before:
                ev02.append({"file": SPECS, "suite": suite, "scenario": name,
                             "detail": "this scenario PASSed earlier in this run; waiving it now "
                                       "would bury a working test"})
            if (suite, name) in p0:
                ev03.append({"file": SPECS, "suite": suite, "scenario": name,
                             "detail": "a P0 plan hook names this scenario; it may not be waived"})
    return ev01, ev02, ev03


def is_alpha(connector, specs_dir):
    """True when `connector` is a key of <specs_dir>/alpha_connectors.json `.connectors`.
    Unreadable or malformed file -> False: the strict rule is the safe default."""
    try:
        with open(os.path.join(specs_dir, "alpha_connectors.json"), "r", encoding="utf-8") as fh:
            conns = json.load(fh).get("connectors")
    except (OSError, ValueError, AttributeError):
        return False
    return isinstance(conns, dict) and connector in conns


def report_is_current(blob, tree_sha):
    """(current, reason). SUITE-01 judges the tree the report ran against; a report from an
    older tree (a fix batch landed after it, the sweep that tests the fix has not run yet) is
    stale and its failures are the ones being fixed."""
    recorded = (blob or {}).get("tree_sha")
    if not recorded:
        return False, "stale-report: the report records no tree_sha"
    if recorded != tree_sha:
        return False, "stale-report: report tree_sha %s != current %s" % (recorded, tree_sha)
    return True, None


def check_suites(cur_specs, base_specs, passes, failures=frozenset(), cur_ovr=None,
                 cur_priv=None, alpha=False):
    """SUITE-01: declared suites are proven by committed scenarios.

    Non-alpha connector: every applicable scenario PASSed and none failed. CI runs every
    applicable scenario of every suite in `supported_suites` against the live sandbox and fails
    the PR on any one -- verify-new-connectors.sh for a new connector, certify-connectors.sh
    (`is_spec_modified`, no merge-base arbitration) when the PR edits an existing connector's
    specs.json/override.json. The only exclusions the harness honours are
    `supported_payment_methods` and `unsupported_scenarios`.

    Alpha connector (`alpha=True`, a key of alpha_connectors.json): CI runs none of its
    scenarios live, so the bar is >=1 committed PASS per declared suite and no committed
    non-PASS. A scenario that cannot pass is still excluded via `unsupported_scenarios` (or the
    suite dropped) -- a committed failure is not left in the data.

    `passes` / `failures` are scenario_passes() / scenario_failures() sets, which count a gRPC
    row only when it carries a `suite_ref` -- that is, only when a scenario committed to
    specs.json/override.json drove it. Joining on the row's `method` instead would accept an
    ad-hoc grpcurl matrix, because `method` and `supported_suites` share the `Service/Method`
    shape. When the global suite file cannot be read, applicability is unknown and the check
    falls back to "at least one PASS and no failure" for a suite this run added.
    """
    for given in (passes, failures):
        if isinstance(given, dict):
            # report_rows()'s dict is keyed by (method, case_id), so iterating it yields
            # 2-tuples too and would silently reinstate the `method` join. Refuse the shape.
            raise TypeError(
                "check_suites takes scenario_passes()/scenario_failures() (suite, scenario) sets, "
                "not report_rows()'s method-keyed dict; that dict's keys unpack the same way and "
                "would restore the ad-hoc-matrix join SUITE-01 exists to reject")
    evidence = []
    declared = list(dict.fromkeys((cur_specs or {}).get("supported_suites") or []))
    base = set((base_specs or {}).get("supported_suites") or [])
    waived = (cur_specs or {}).get("unsupported_scenarios") or {}
    passed = {}
    for suite, scenario in (passes or set()):
        passed.setdefault(suite, set()).add(scenario)
    for suite in sorted(declared):
        skip = set((waived.get(suite) or {}).keys())
        for _s, scenario in sorted(f for f in (failures or set()) if f[0] == suite):
            if scenario in skip:
                continue
            evidence.append({
                "file": SPECS, "suite": suite, "scenario": scenario,
                "detail": "declared suite has a committed scenario that did not PASS; CI runs it "
                          "and fails the PR. Fix it, waive it in unsupported_scenarios with its "
                          "reason, or do not declare the suite"})
        applicable = applicable_scenarios(suite, cur_specs, cur_ovr, cur_priv)
        got = passed.get(suite, set())
        if applicable is None:
            if suite not in base and not got:
                evidence.append({
                    "file": SPECS, "suite": suite, "scenario": None,
                    "detail": "declared in supported_suites but no committed scenario of it PASSed "
                              "(global suite file unreadable, so applicability is unknown; a PASS "
                              "whose row carries no suite_ref came from an ad-hoc matrix and is not "
                              "the suite)"})
            continue
        if alpha:
            if not got:
                evidence.append({
                    "file": SPECS, "suite": suite, "scenario": None,
                    "detail": "alpha connector: declared suite has no committed scenario that "
                              "PASSed (a PASS whose row carries no suite_ref came from an ad-hoc "
                              "matrix and is not the suite)"})
            continue
        for scenario in sorted(applicable - got):
            if any(f == (suite, scenario) for f in (failures or set())):
                continue                       # already reported above
            evidence.append({
                "file": SPECS, "suite": suite, "scenario": scenario,
                "detail": "applicable scenario of a declared suite has no committed PASS in the "
                          "report; CI runs every one of them (a PASS whose row carries no "
                          "suite_ref came from an ad-hoc matrix and is not the suite)"})
    return evidence


def main():
    ap = argparse.ArgumentParser(description="Test-authoring gate for connector test data")
    ap.add_argument("--connector", required=True)
    ap.add_argument("--base-sha", required=True,
                    help="the run's base_sha; the diff is computed against it")
    ap.add_argument("--specs-dir", default=SPECS_DIR)
    ap.add_argument("--report", default="none",
                    help="this round's test/grpc/r<N>.json; omit before the first test round")
    ap.add_argument("--tree-sha", default=None,
                    help="current tree hash (2.3b Phase 7 recipe); required with --report. "
                         "SUITE-01 runs only when the report's tree_sha equals it")
    ap.add_argument("--run-dir", default="none",
                    help="RUN_DIR, so WAIV-02 can see earlier rounds' reports")
    ap.add_argument("--plan", default="none")
    ap.add_argument("--out")
    args = ap.parse_args()

    base = os.path.join(args.specs_dir, args.connector)
    problems = []
    report = {"connector": args.connector, "pass": True, "checks": [],
              "unparsed": [], "needs_human": []}

    def read_pair(name):
        cur_path = os.path.join(base, name)
        cur_text = None
        if os.path.isfile(cur_path):
            with open(cur_path, "r", encoding="utf-8") as fh:
                cur_text = fh.read()
        return (load_json(cur_text, name, problems),
                load_json(git_show(args.base_sha, cur_path), "%s@base" % name, problems))

    cur_specs, base_specs = read_pair(SPECS)
    cur_ovr, base_ovr = read_pair(OVERRIDE)
    cur_priv, base_priv = read_pair(PRIVATE)

    if cur_specs is None:
        report["unparsed"].append({"what": SPECS, "why": "missing or unreadable"})
        report["needs_human"].append(
            "%s/%s is missing; the connector declares no suites and nothing can be checked"
            % (args.connector, SPECS))
    for problem in problems:
        report["unparsed"].append({"what": "json", "why": problem})

    plan = None
    if args.plan and args.plan != "none" and os.path.isfile(args.plan):
        with open(args.plan, "r", encoding="utf-8") as fh:
            plan = json.load(fh)

    # A --report path that was given but does not exist must fail, not skip. A skipped
    # check carries pass: None, which `all(... is not False ...)` counts as passing -- so
    # a mistyped or stale path would silently turn SUITE-01 and WAIV-02 off while the gate
    # still reported pass. "none" (or omitted) stays a legitimate "no round has run yet".
    # A --report that was given but yields nothing must fail, not skip. A skipped check
    # carries pass: None, which `all(... is not False ...)` counts as passing -- so a stale
    # path, a truncated file or a round that executed no rows would silently turn SUITE-01
    # and WAIV-02 off while the gate still reported pass. "none" (or omitted) stays a
    # legitimate "no round has run yet".
    report_blob, report_error = load_report(args.report)
    rows = report_rows(args.report)
    if args.report and args.report != "none" and not rows:
        report_error = report_error or "contains no rows"
    report_missing = bool(report_error)
    if report_missing:
        report["unparsed"].append({
            "what": "--report %s" % args.report,
            "why": "%s, so the checks that need it could not run; that is a failure, not a skip"
                   % report_error})
    have_report = bool(rows)
    if have_report and not args.tree_sha:
        report["unparsed"].append({
            "what": "--tree-sha",
            "why": "--report was given without --tree-sha, so SUITE-01 cannot tell whether the "
                   "report ran against the current tree"})
    passed_before = prior_passes(None if args.run_dir == "none" else args.run_dir)

    ev01, ev02 = check_assertions(cur_priv, base_priv, cur_ovr, base_ovr)
    ctx = check_context_map(cur_ovr, base_ovr)
    report["needs_human"].extend(check_private_context_map(cur_priv, base_priv))
    w1, w2, w3 = check_waivers(cur_specs, base_specs, passed_before, plan)

    def add(cid, name, evidence, message, skipped=None):
        report["checks"].append({
            "id": cid, "name": name,
            # None, not False, when the check could not run -- a reader must be able to tell
            # "did not evaluate" from "evaluated and failed".
            "pass": None if skipped else not evidence,
            "skipped": skipped, "evidence": evidence,
            "message": message if evidence else ("not evaluated: %s" % skipped if skipped
                                                 else "ok")})

    add("ASSERT-01", "scenario_asserts_response", ev01,
        "A scenario that asserts nothing about the response passes on an empty response. "
        "Assert a response field, not only the absence of an error.")
    add("ASSERT-02", "assert_deletion_replaced", ev02,
        "Deleting an assertion without replacing it weakens the suite silently. "
        "On a money-moving suite that is an S0.")
    add("CTX-01", "override_vs_context_map", ctx,
        "The override is applied after the context map, so overriding a context_map target "
        "detaches the scenario from the dependency that was supposed to feed it.")
    add("PRIV-01", "private_scenarios_not_created",
        check_private_closed(cur_priv, base_priv),
        "connector_specific_scenarios.json is closed to runs: its loader has never worked end "
        "to end, so every run that authored one also patched the shared harness to make it load. "
        "Put the case in override.json as a named variant (`extends: <global scenario>` plus its "
        "differences, optional depends_on/dependency_scope), its prerequisites in specs.json "
        "suite_dependencies, or raise a scenario that >=2 connectors need as a GLOBAL proposal.")
    add("WAIV-01", "waiver_reason_parses", w1,
        "A waiver is the only record of why a scenario is not run. It must name a class and cite "
        "evidence.")
    add("WAIV-03", "waiver_not_p0", w3,
        "A P0 hook is the run's own statement that this scenario matters.")

    if have_report or passed_before:
        add("WAIV-02", "waiver_not_over_a_pass", w2,
            "Waiving a scenario that already passed in this run hides a working test.")
    else:
        add("WAIV-02", "waiver_not_over_a_pass", [], "",
            skipped=("--report %s: %s" % (args.report, report_error)) if report_missing
            else "no report from an earlier round")

    current, stale_reason = report_is_current(report_blob, args.tree_sha)
    alpha = is_alpha(args.connector, args.specs_dir)
    if have_report and args.tree_sha and current:
        add("SUITE-01", "declared_suite_all_scenarios_pass",
            check_suites(cur_specs, base_specs, scenario_passes(report_blob),
                         scenario_failures(report_blob), cur_ovr, cur_priv, alpha),
            ("Alpha connector (alpha_connectors.json): CI runs none of its scenarios live. Each "
             "declared suite needs a committed PASS and no committed failure; exclude what cannot "
             "pass in unsupported_scenarios, with its reason, or do not declare the suite.")
            if alpha else
            "CI runs every applicable scenario of every declared suite live and fails on any one. "
            "Every one needs a committed PASS; waive what cannot pass, with its reason, or do not "
            "declare the suite.")
    elif have_report and args.tree_sha:
        add("SUITE-01", "declared_suite_all_scenarios_pass", [], "",
            skipped="%s; enforced by the next gate run against a report of this tree"
                    % stale_reason)
    else:
        add("SUITE-01", "declared_suite_all_scenarios_pass", [], "",
            skipped=("--report %s: %s" % (args.report, report_error)) if report_missing
            else "--report given without --tree-sha" if have_report else "no --report given")

    for chk in report["checks"]:
        if chk.get("skipped"):
            report["needs_human"].append("%s not evaluated: %s" % (chk["id"], chk["skipped"]))

    report["pass"] = all(c["pass"] is not False for c in report["checks"]) \
        and not report["unparsed"]

    blob = json.dumps(report, indent=1)
    if args.out:
        os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
        with open(args.out, "w", encoding="utf-8") as fh:
            fh.write(blob + "\n")
    print(blob)

    if report["unparsed"]:
        return 2
    return 0 if report["pass"] else 1


def _replay():
    """Self-check over the seven checks, exercising each one's pass AND fail path.

    The checks are pure functions over parsed JSON, so they are testable without a repo: the
    only disk dependency is `context_map_targets`, which reads SUITES_DIR, and that is a module
    global a fixture can point elsewhere.
    """
    global SUITES_DIR
    import tempfile

    # -- response_asserting: the trap this gate exists for -------------------------------
    # `{"error": {"must_not_exist": true}}` passes on an EMPTY response, which is how a suite
    # went green over four real defects. It must not count as asserting the response.
    assert not response_asserting({"error": {"must_not_exist": True}})
    assert not response_asserting({}) and not response_asserting(None)
    assert response_asserting({"status": {"equals": "APPROVED"}})
    assert response_asserting({"id": {"must_exist": True}})
    # a non-dict rule must not crash or count
    assert not response_asserting({"status": "APPROVED"})
    # the `continue` is load-bearing, not decorative: a field carrying must_not_exist is
    # skipped WHOLE, so a contradictory rule cannot smuggle itself in via a sibling key.
    assert not response_asserting({"error": {"must_not_exist": True, "equals": "x"}})
    # ...while a must_not_exist field alongside a SEPARATE asserting field is fine
    assert response_asserting({"error": {"must_not_exist": True},
                               "status": {"equals": "OK"}})

    # -- leaf_paths: a nested override must be comparable with a flat context_map key ----
    assert sorted(leaf_paths({"a": {"b": 1}, "c": 2})) == ["a.b", "c"]
    assert leaf_paths({"a": {}}) == ["a"], "an empty dict is a leaf, not a branch"

    # -- ASSERT-01: private scenarios the run added -------------------------------------
    base_priv = {"PaymentService/Authorize": {"old": {"assert": {"id": {"must_exist": True}}}}}
    cur_priv = {"PaymentService/Authorize": {
        "old":      {"assert": {"id": {"must_exist": True}}},        # unchanged -> skipped
        "no_block": {"grpc_req": {}},                                 # no assert at all
        "silent":   {"assert": {"error": {"must_not_exist": True}}},  # says nothing of the body
        "good":     {"assert": {"status": {"equals": "APPROVED"}}},
    }}
    ev01, _ = check_assertions(cur_priv, base_priv, {}, {})
    names = sorted(e["scenario"] for e in ev01)
    assert names == ["no_block", "silent"], names
    assert "loader will reject" in [e for e in ev01 if e["scenario"] == "no_block"][0]["detail"]

    # -- ASSERT-02: a null deletion needs a replacement response assertion ---------------
    cur_ovr = {"PaymentService/Authorize": {"s": {"assert": {"status": None}}}}
    _, ev02 = check_assertions({}, {}, cur_ovr, {})
    assert len(ev02) == 1 and ev02[0]["severity"] == "S0", ev02
    # same shape off a money suite is S1, not S0
    _, ev02b = check_assertions({}, {}, {"CustomerService/Create": {"s": {"assert": {"x": None}}}}, {})
    assert ev02b and ev02b[0]["severity"] == "S1", ev02b
    # a deletion WITH a replacement response assertion is fine
    _, ev02c = check_assertions({}, {}, {"PaymentService/Authorize":
        {"s": {"assert": {"status": None, "id": {"must_exist": True}}}}}, {})
    assert ev02c == [], ev02c

    # -- CTX-01 / private context_map: need a fixture suite_spec.json --------------------
    saved = SUITES_DIR
    try:
        tmp = tempfile.mkdtemp()
        os.makedirs(os.path.join(tmp, "PaymentService_Capture"))
        with open(os.path.join(tmp, "PaymentService_Capture", "suite_spec.json"), "w") as fh:
            json.dump({"depends_on": [{"context_map": {"amount_to_capture.value": "res.amount"}}]}, fh)
        SUITES_DIR = tmp
        assert context_map_targets("PaymentService/Capture") == {"amount_to_capture.value"}
        assert context_map_targets("PaymentService/Nope") == set(), "a missing suite yields no targets"

        # a nested grpc_req override on that target is caught via leaf_paths
        hit = check_context_map({"PaymentService/Capture":
            {"s": {"grpc_req": {"amount_to_capture": {"value": 100}}}}}, {})
        assert len(hit) == 1 and "context_map" in hit[0]["detail"], hit
        # the documented escape hatch is honoured
        assert check_context_map({"PaymentService/Capture":
            {"s": {"grpc_req": {"amount_to_capture": {"value": 1}},
                   "same_endpoint_justified": True}}}, {}) == []
        # an unrelated path is not caught
        assert check_context_map({"PaymentService/Capture": {"s": {"grpc_req": {"other": 1}}}}, {}) == []
        # a PRIVATE scenario on the same target is advisory only -- a note, never evidence
        notes = check_private_context_map({"PaymentService/Capture":
            {"s": {"grpc_req": {"amount_to_capture": {"value": 1}}}}}, {})
        assert len(notes) == 1 and "replaced at run time" in notes[0], notes
    finally:
        SUITES_DIR = saved

    # -- WAIV-01/02/03 -------------------------------------------------------------------
    plan = {"test_hooks": [{"global_scenarios": [
        {"suite": "PaymentService/Authorize", "scenario": "p0_case", "priority": "P0"}]}]}
    cur_specs = {"unsupported_scenarios": {"PaymentService/Authorize": {
        "bad_reason": "just because",
        "was_passing": "PM_NOT_OFFERED: docs p4 - the method is not offered",
        "p0_case":     "PM_NOT_OFFERED: docs p4 - the method is not offered",
    }}}
    passed_before = {("PaymentService/Authorize", "was_passing")}
    ev1, ev2, ev3 = check_waivers(cur_specs, {}, passed_before, plan)
    assert [e["scenario"] for e in ev1] == ["bad_reason"], ev1
    assert [e["scenario"] for e in ev2] == ["was_passing"], ev2
    assert [e["scenario"] for e in ev3] == ["p0_case"], ev3
    # the class list and BOTH dash forms are accepted
    for dash in ("-", "\u2014"):
        assert WAIVER_RE.match("CONNECTOR_API_LACKS: spec:x %s no endpoint" % dash)
    assert not WAIVER_RE.match("NOT_A_CLASS: spec:x - y")
    # an unchanged waiver is not re-reported
    assert check_waivers(cur_specs, cur_specs, set(), {}) == ([], [], [])

    # -- SUITE-01: every applicable scenario of every declared suite PASSed ----------------
    # Non-alpha: CI (verify-new-connectors.sh / certify-connectors.sh) runs them all and fails on any one,
    # so one PASS per suite is not enough. Fixture suites keep applicability deterministic.
    A, V = "PaymentService/Authorize", "PaymentService/Void"
    saved = SUITES_DIR
    try:
        tmp = tempfile.mkdtemp()
        for d, defs in (("PaymentService_Authorize", {"auth_ok": {}}),
                        ("PaymentService_CompleteAuthorize",
                         {"threeds_complete_authorize_credit_card": {}}),
                        ("PaymentService_Void", {
                            "void_ok": {},
                            "void_card": {"grpc_req": {"payment_method": {"card": {}}}},
                            "void_upi": {"grpc_req": {"payment_method": {"upi_collect": {}}}}})):
            os.makedirs(os.path.join(tmp, d))
            with open(os.path.join(tmp, d, "scenario.json"), "w") as fh:
                json.dump(defs, fh)
        SUITES_DIR = tmp

        specs = {"supported_suites": [A, V], "supported_payment_methods": ["card"]}
        base = {"supported_suites": [A]}
        all_pass = {(A, "auth_ok"), (V, "void_ok"), (V, "void_card")}
        # an all-pass suite passes; void_upi is filtered out by supported_payment_methods
        assert check_suites(specs, base, all_pass) == []
        assert applicable_scenarios(V, specs, None, None) == {"void_ok", "void_card"}

        # a suite with ONE failing scenario is rejected, naming that scenario only
        ev = check_suites(specs, base, all_pass - {(V, "void_card")}, {(V, "void_card")})
        assert [(e["suite"], e["scenario"]) for e in ev] == [(V, "void_card")], ev
        assert "did not PASS" in ev[0]["detail"], ev
        # ...even when another scenario of it passed (the old one-PASS-per-suite rule)
        assert check_suites(specs, base, {(A, "auth_ok"), (V, "void_ok")}) != []
        # an applicable scenario with no committed row at all is unproven, not passing
        ev = check_suites(specs, base, all_pass - {(V, "void_card")})
        assert [e["scenario"] for e in ev] == ["void_card"] and "no committed PASS" in ev[0]["detail"]
        # unsupported_scenarios is the exclusion CI honours: a waived failure is not counted
        waived = dict(specs, unsupported_scenarios={V: {"void_card": "PM_NOT_OFFERED: x - y"}})
        assert check_suites(waived, base, all_pass - {(V, "void_card")}, {(V, "void_card")}) == []
        # a suite already in base is checked too: an edited specs.json reruns every suite in CI
        ev = check_suites(specs, base, all_pass - {(A, "auth_ok")}, {(A, "auth_ok")})
        assert [(e["suite"], e["scenario"]) for e in ev] == [(A, "auth_ok")], ev
        # an override.json `extends` variant is applicable and must pass as well
        ovr = {V: {"void_variant": {"extends": "void_ok"}, "void_ok": {"grpc_req": {}}}}
        ev = check_suites(specs, base, all_pass, set(), ovr)
        assert [e["scenario"] for e in ev] == ["void_variant"], ev
        assert check_suites(specs, base, all_pass | {(V, "void_variant")}, set(), ovr) == []

        # the join must be scenario_passes', not the row's `method`: a gRPC row with no
        # suite_ref came from an ad-hoc matrix, and `method` shares supported_suites' shape.
        blob = {"rows": [{"method": A, "case_id": "Authorize/card/ok", "outcome": "PASS",
                          "suite_ref": None}]}
        assert scenario_passes(blob) == set() and scenario_failures(blob) == set()
        one = {"supported_suites": [A]}
        assert len(check_suites(one, {}, scenario_passes(blob))) == 1
        blob["rows"][0]["suite_ref"] = A + "/auth_ok"
        assert check_suites(one, {}, scenario_passes(blob), scenario_failures(blob)) == []
        blob["rows"].append({"method": A, "case_id": "c2", "outcome": "FAIL",
                             "suite_ref": A + "/auth_ok"})
        assert scenario_failures(blob) == {(A, "auth_ok")}, "PASS then FAIL in one round fails"
        assert check_suites(one, {}, scenario_passes(blob), scenario_failures(blob)) != []
        # the legacy harness report still counts: those rows ARE committed scenarios
        legacy = {"runs": [{"suite": A, "scenario": "auth_ok", "assertion_result": "PASS"},
                           {"suite": A, "scenario": "dep", "assertion_result": "FAIL",
                            "is_dependency": True}]}
        assert check_suites(one, {}, scenario_passes(legacy), scenario_failures(legacy)) == []
        # CompleteAuthorize dispatches as types.PaymentService/Authorize (scenario_api.rs), but
        # its row's suite_ref names the suite, so it is proven like any declared suite and an
        # Authorize PASS does not stand in for it
        CA = "PaymentService/CompleteAuthorize"
        ca = {"supported_suites": [A, CA]}
        ca_blob = {"rows": [
            {"method": CA, "case_id": "committed/%s/threeds_complete_authorize_credit_card" % CA,
             "outcome": "PASS", "suite_ref": CA + "/threeds_complete_authorize_credit_card"},
            {"method": A, "case_id": "committed/%s/auth_ok" % A, "outcome": "PASS",
             "suite_ref": A + "/auth_ok"}]}
        assert check_suites(ca, {}, scenario_passes(ca_blob)) == []
        ev = check_suites(ca, {}, {(A, "auth_ok")})
        assert [(e["suite"], e["scenario"]) for e in ev] == [
            (CA, "threeds_complete_authorize_credit_card")], ev
        # report_rows()'s shape is refused outright, in either position
        for bad in ((one, {}, {(A, "x"): ["PASS"]}), (one, {}, set(), {(A, "x"): ["FAIL"]})):
            try:
                check_suites(*bad)
            except TypeError:
                pass
            else:
                raise AssertionError("check_suites must refuse report_rows()'s method-keyed dict")
        # no readable global suite file: applicability unknown, fall back to one PASS for a
        # suite this run added
        nope = {"supported_suites": ["PaymentService/Nope"]}
        assert len(check_suites(nope, {}, set())) == 1
        assert check_suites(nope, {}, {("PaymentService/Nope", "x")}) == []
    finally:
        SUITES_DIR = saved

    # -- PRIV-01: a run may not create the private-scenario file -----------------------
    priv = {"PaymentService/Authorize": {"x_only_here": {"assert": {"status": "CHARGED"}}}}
    # created by this run -> fails, and reports what it found
    ev = check_private_closed(priv, None)
    assert len(ev) == 1 and ev[0]["scenarios"] == 1, ev
    assert ev[0]["suites"] == ["PaymentService/Authorize"], ev
    # already in base (cybersource / nuvei / travelhub) -> not this run's doing
    assert check_private_closed(priv, priv) == []
    assert check_private_closed(priv, {}) == []
    # absent -> nothing to say
    assert check_private_closed(None, None) == []

    # -- SUITE-01 alpha rule and alpha detection ----------------------------------------
    saved = SUITES_DIR
    try:
        tmp = tempfile.mkdtemp()
        os.makedirs(os.path.join(tmp, "PaymentService_Void"))
        with open(os.path.join(tmp, "PaymentService_Void", "scenario.json"), "w") as fh:
            json.dump({"void_ok": {}, "void_card": {}}, fh)
        SUITES_DIR = tmp
        V = "PaymentService/Void"
        specs = {"supported_suites": [V]}
        # alpha: one PASS, nothing failing, void_card never ran -> passes
        assert check_suites(specs, {}, {(V, "void_ok")}, set(), alpha=True) == []
        # alpha: a committed FAIL fails, even next to a PASS
        ev = check_suites(specs, {}, {(V, "void_ok")}, {(V, "void_card")}, alpha=True)
        assert [e["scenario"] for e in ev] == ["void_card"], ev
        # alpha: no PASS at all fails
        assert len(check_suites(specs, {}, set(), set(), alpha=True)) == 1
        # alpha: a waived failure is excluded
        w = dict(specs, unsupported_scenarios={V: {"void_card": "PM_NOT_OFFERED: x - y"}})
        assert check_suites(w, {}, {(V, "void_ok")}, {(V, "void_card")}, alpha=True) == []
        # non-alpha: the same one-PASS report fails on the missing scenario
        ev = check_suites(specs, {}, {(V, "void_ok")}, set())
        assert [e["scenario"] for e in ev] == ["void_card"], ev

        os.makedirs(os.path.join(tmp, "specs"))
        assert not is_alpha("acme", os.path.join(tmp, "specs")), "unreadable -> not alpha"
        with open(os.path.join(tmp, "specs", "alpha_connectors.json"), "w") as fh:
            json.dump({"connectors": {"acme": {}}}, fh)
        assert is_alpha("acme", os.path.join(tmp, "specs"))
        assert not is_alpha("other", os.path.join(tmp, "specs"))
        with open(os.path.join(tmp, "specs", "alpha_connectors.json"), "w") as fh:
            fh.write("[1]")
        assert not is_alpha("acme", os.path.join(tmp, "specs")), "malformed -> not alpha"
    finally:
        SUITES_DIR = saved

    # -- SUITE-01 staleness: a report from an older tree is skipped, not failed -------------
    assert report_is_current({"tree_sha": "t1"}, "t1") == (True, None)
    ok, why = report_is_current({"tree_sha": "t0"}, "t1")
    assert not ok and why.startswith("stale-report"), why
    ok, why = report_is_current({"rows": []}, "t1")
    assert not ok and "no tree_sha" in why, why

    print("replay OK: response_asserting rejects a must_not_exist-only block (the shape that let "
          "a suite go green over four defects), ASSERT-01/02 fire only on scenarios this run "
          "changed and grade money suites S0, CTX-01 matches nested overrides against "
          "context_map targets and honours same_endpoint_justified while the private-scenario "
          "case stays advisory, WAIV-01/02/03 catch a malformed reason / waiving a passing test / "
          "waiving a P0 hook, and SUITE-01 refuses a declared suite unless every applicable scenario "
          "(payment-method filtered, override variants in, waivers out) has a COMMITTED PASS and none "
          "failed (a suite_ref-less ad-hoc row does not count) -- or, for an alpha connector, one PASS and no committed failure per suite -- and is skipped on a report from an older tree, and PRIV-01 refuses a connector_specific_scenarios.json this run created while leaving a pre-existing one alone")
    return 0


if __name__ == "__main__":
    sys.exit(_replay() if sys.argv[1:2] == ["--replay"] else main())
