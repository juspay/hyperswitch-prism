"""Regression suites, connector test specs, e2e scenario ids and per-environment connector base URLs.

Suites carry the payment-cycle chains (depends_on, with the context_map of fields passed between calls) and the scenario
request bodies later diffed into payment-type patches. Every reader raises rather than return a partial or empty read.
"""
import json
import re
from pathlib import Path

from util import line_of, rel, src

SUITES = Path("tests/regression/src/global_suites")
SPECS = Path("tests/regression/src/connector_specs")
E2E = Path("tests/e2e/scenarios")
ENVS = ["development", "sandbox", "production"]

# One token of the scenarioIds array body: separators, a comment, an id, the closing bracket, or anything else ("bad":
# a spread, a single-quoted or template string, an escape), which raises instead of dropping an id.
ARRAY_TOKEN = re.compile(r'[\s,]+|//[^\n]*|/\*.*?\*/|"(?P<id>[^"\\\n]*)"|(?P<end>\])|(?P<bad>.)', re.S)
SECTION = re.compile(r"^\s*\[([^\]]*)\]")
URL_LINE = re.compile(r'^([a-z0-9_]+)\.([a-z0-9_]+)\s*=\s*"(.*)"\s*$')


def _json(path: Path):
    return json.loads(path.read_text(encoding="utf-8"))


def load_suites(repo: Path) -> dict[str, dict]:
    """{"Service/Rpc": {dir, depends_on, scenarios, src}} for each global_suites/<Service_Rpc>/ holding a
    suite_spec.json or a scenario.json. Without suite_spec.json the id is the folder name with its first _ as / (the
    harness's rule), depends_on is [] and src is scenario.json; without scenario.json, scenarios is {}."""
    root = repo / SUITES
    dirs = sorted({p.parent for name in ("suite_spec.json", "scenario.json") for p in root.glob("*/" + name)})
    if not dirs:
        raise FileNotFoundError(f"no suite_spec.json or scenario.json under {root}")
    out = {}
    for d in dirs:
        spec_path, scen_path = d / "suite_spec.json", d / "scenario.json"
        if spec_path.is_file():
            spec, where = _json(spec_path), spec_path
        else:
            spec, where = {"suite": d.name.replace("_", "/", 1), "depends_on": []}, scen_path
        scenarios = _json(scen_path) if scen_path.is_file() else {}
        if spec["suite"] in out:
            raise ValueError(f"suite {spec['suite']!r} is declared by both {out[spec['suite']]['dir']} and {d.name}")
        out[spec["suite"]] = {
            "dir": d.name,
            "depends_on": [{"suite": x} if isinstance(x, str) else x for x in spec["depends_on"]],
            "scenarios": {name: {"grpc_req": s["grpc_req"], "display_name": s.get("display_name"),
                                 "is_default": s.get("is_default", False)} for name, s in scenarios.items()},
            "src": src(repo, where, 1),
        }
    return out


def load_connector_specs(repo: Path) -> dict[str, dict]:
    """{connector: {supported_suites, supported_payment_methods}} from connector_specs/<connector>/specs.json.
    supported_payment_methods is None when absent or empty: the harness then runs every payment method."""
    paths = sorted((repo / SPECS).glob("*/specs.json"))
    if not paths:
        raise FileNotFoundError(f"no */specs.json under {repo / SPECS}")
    out = {}
    for p in paths:
        spec = _json(p)
        out[p.parent.name] = {"supported_suites": spec["supported_suites"],
                              "supported_payment_methods": spec.get("supported_payment_methods") or None}
    return out


def parse_catalog_ids(text: str, file: str) -> list[str]:
    """The ids in `scenarioIds = [ … ]`, in order. Comments are skipped; any other token raises."""
    start = re.search(r"\bscenarioIds\s*=\s*\[", text)
    if not start:
        raise ValueError(f"{file}: no `scenarioIds = [` array")
    ids = []
    for tok in ARRAY_TOKEN.finditer(text, start.end()):
        if tok.lastgroup == "end":
            break
        if tok.lastgroup == "bad":
            rest = text[tok.start():].split("\n", 1)[0]
            raise ValueError(f"{file}:{line_of(text, tok.start())}: cannot read {rest!r} in scenarioIds")
        if tok.lastgroup == "id":
            ids.append(tok.group("id"))
    else:
        raise ValueError(f"{file}: scenarioIds is never closed")
    if not ids:
        raise ValueError(f"{file}: scenarioIds is empty")
    return ids


def load_e2e_catalog(repo: Path) -> list[str]:
    """Catalog ids in file order, then "planned:<path>" for each *.planned.ts under tests/e2e/scenarios (path relative
    to it, no suffix). A planned file reserves a scenario name; it is never in the catalog."""
    root = repo / E2E
    catalog = root / "catalog.ts"
    ids = parse_catalog_ids(catalog.read_text(encoding="utf-8"), rel(repo, catalog))
    return ids + ["planned:" + rel(root, p).removesuffix(".planned.ts") for p in sorted(root.rglob("*.planned.ts"))]


def parse_connector_urls(text: str, file: str) -> dict[str, dict[str, str]]:
    """{connector: {key: raw value}} from the [connectors] table, up to the next [section]. Blank and # lines are
    skipped; any other line URL_LINE can't read raises."""
    out, table = {}, None
    for n, line in enumerate(text.splitlines(), 1):
        head = SECTION.match(line)
        if head:
            table = head.group(1).strip()
        elif table == "connectors" and line.strip() and not line.lstrip().startswith("#"):
            m = URL_LINE.match(line)
            if not m:
                raise ValueError(f"{file}:{n}: cannot read [connectors] line {line!r}")
            out.setdefault(m.group(1), {})[m.group(2)] = m.group(3)
    if not out:
        raise ValueError(f"{file}: no [connectors] entries")
    return out


def load_base_urls(repo: Path) -> dict[str, dict[str, dict[str, str]]]:
    """{connector: {env: {key: raw value}}} over config/<env>.toml. Values stay raw: templates such as
    {{merchant_endpoint_prefix}} are filled per merchant at runtime."""
    out = {}
    for env in ENVS:
        path = repo / "config" / f"{env}.toml"
        for conn, urls in parse_connector_urls(path.read_text(encoding="utf-8"), rel(repo, path)).items():
            out.setdefault(conn, {})[env] = urls
    return out
