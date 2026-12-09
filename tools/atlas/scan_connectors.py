"""Connector source -> flows (implemented / stub / unsupported, with reasons), pre-step hooks, webhooks, references.

A connector is a top-level <root>/<stem>.rs whose macro_connector_flow_status_impls! names its struct (macros.rs
only forwards that macro, so it never matches). Parsing runs on masked text (comments and literals blanked), so
commented-out code never counts; status reasons are read back from the raw comments.
"""
import re
from pathlib import Path
from typing import Optional

from util import balanced, line_of, mask, rel, src

SRC = Path("crates/integrations/connector-integration/src")
# Root -> connector kind. netcetera (the 3DS PreAuthenticate / Authenticate / PostAuthenticate connector) lives in
# authenticator_connectors. Payout, FRM and surcharge connectors are out of scope.
ROOTS = {"connectors": "payment", "authenticator_connectors": "authenticator"}
# references() skips test-only files: test.rs, tests.rs, *_test.rs, *_tests.rs and anything under test/ or tests/.
TEST_FILE = re.compile(r"(?:^|/)(?:tests?/|(?:[^/]*_)?tests?\.rs$)")

MACRO = re.compile(r"\bmacro_connector_(implementation|local_flow_implementation|flow_status_impls)!\s*\(")
MANUAL = re.compile(r"(?m)^[ \t]*impl\b[^{;]*?\bConnectorIntegrationV2\s*<\s*(\w+)\s*,")
STATUS_LIST = re.compile(r"\b(not_implemented|not_supported)\s*:\s*\[")
STATUS = {"not_implemented": "stub", "not_supported": "unsupported"}
STRUCT = re.compile(r"\bmacro_connector_flow_status_impls!\s*\(\s*connector\s*:\s*(\w+)")
FN = re.compile(r"\bfn\s+(\w+)")
# R44/R45: an error construction naming the exact variant (IntegrationError::NotSupported…), or a call to a helper
# named exactly not_supported( / not_implemented( (paynearme, citigate, saferpay build IntegrationError::NotSupported
# there); a longer helper name (network_token_mit_not_supported) doesn't count.
REFUSAL = re.compile(r"\b\w*Error::(?:NotSupported|NotImplemented)\b|(?<!\w)(?:not_supported|not_implemented)\s*\(")
# R45: what may follow an identifier in a match-arm pattern up to its `=>`: its own (…), then `| Other(…)` alternatives.
# ponytail: struct patterns ({ .. }), nested tuples and guards (`if …`) aren't arms here, so they stay reads.
ARM = re.compile(r"\s*(?:\(([^()]*)\))?(?:\s*\|\s*[\w:]+\s*(?:\([^()]*\))?)*\s*=>")
BINDS = re.compile(r"(?<!\w)[a-z][a-z0-9_]*\b")  # a name the arm binds; _ / _x / .. bind nothing used


def _field(head: str, name: str) -> Optional[str]:
    m = re.search(rf"\b{name}\s*:\s*(\w+)", head)
    return m.group(1) if m else None


def _fact(status: str, reason: str = "", http_method: Optional[str] = None, kind: Optional[str] = None,
          request_type: Optional[str] = None) -> dict:
    return {"status": status, "reason": reason, "http_method": http_method, "kind": kind,
            "request_type": request_type}


def _reason(lead: str) -> str:
    """Consecutive // lines directly above a status-list item. lead runs from the preceding [ or , to the item."""
    words = []
    for ln in reversed(lead.split("\n")[1:-1]):  # [0] is the rest of the previous item's line, [-1] the indent
        if not ln.strip().startswith("//"):
            break
        words.insert(0, ln.strip().lstrip("/").strip())
    return " ".join(w for w in words if w)


def _facts(text: str) -> list:
    """Every flow fact in one file as (index, marker, fact), in source order; a marker may repeat."""
    masked = mask(text)
    found = []
    for m in MACRO.finditer(masked):
        start, end = m.end(), balanced(masked, m.end() - 1)
        head = masked[start:end].split("{", 1)[0]  # header fields; other_functions bodies come after
        if m.group(1) == "flow_status_impls":
            for lm in STATUS_LIST.finditer(masked, start, end):
                pos, close = lm.end(), balanced(masked, lm.end() - 1)
                for seg in masked[pos:close].split(","):  # masked, so commas inside comments are gone
                    item = re.search(r"\w+", seg)
                    if item:
                        idx = pos + item.start()
                        found.append((idx, item.group(), _fact(STATUS[lm.group(1)], _reason(text[pos:idx]))))
                    pos += len(seg) + 1
        elif m.group(1) == "local_flow_implementation":
            found.append((m.start(), _field(head, "flow_name"), _fact("implemented", kind="local")))
        else:
            curl = re.search(r"\bcurl_request\s*:\s*(\w+)\s*\(", head)
            found.append((m.start(), _field(head, "flow_name"), _fact(
                "implemented", http_method=_field(head, "http_method").upper(), kind=curl and curl.group(1),
                request_type=curl and head[curl.end():balanced(head, curl.end() - 1)].strip())))
    for m in MANUAL.finditer(masked):
        body = masked.index("{", m.end())
        if re.search(r"\bfn\s+get_url\b", masked[body:balanced(masked, body)]):
            found.append((m.start(), m.group(1), _fact("implemented", kind="manual")))
    return sorted(found, key=lambda f: f[0])


def parse_flows(text: str, file: Optional[str] = None) -> dict:
    """{FlowMarker: {status, reason, http_method, kind, request_type, src}}. Rust allows one impl per flow, so a
    marker parsed twice means the parse went wrong: raise rather than pick one."""
    flows = {}
    for idx, marker, fact in _facts(text):
        line = line_of(text, idx)
        if marker in flows:
            raise ValueError(f"{file}: flow marker {marker!r} parsed twice "
                             f"(lines {flows[marker]['src']['line']} and {line})")
        flows[marker] = {**fact, "src": {"file": file, "line": line}}
    return flows


def _impl_block(masked: str, trait: str) -> Optional[int]:
    """Index of the { opening the first `impl … <trait> for …` body."""
    m = re.search(rf"(?m)^[ \t]*impl\b[^{{;]*?\b{trait}\s+for\b", masked)
    return masked.index("{", m.end()) if m else None


def _fns(masked: str, open_idx: int):
    """(name, body, index of `fn`) of each fn defined directly inside the block opening at open_idx."""
    end, pos = balanced(masked, open_idx), open_idx + 1
    while True:
        m = FN.search(masked, pos, end)
        if not m:
            return
        body = masked.index("{", m.end())
        pos = balanced(masked, body) + 1
        yield m.group(1), masked[body + 1:pos - 1], m.start()


def _impl_fns(text: str, trait: str) -> list:
    """_fns of the first `impl … <trait> for …` block; [] when the file has none."""
    masked = mask(text)
    block = _impl_block(masked, trait)
    return [] if block is None else list(_fns(masked, block))


def parse_pre_steps(text: str) -> dict:
    """{should_* hook: "always" (body is `true`) | "conditional"} from the ValidationTrait impl; `false` is left out."""
    return {name: "always" if body.strip() == "true" else "conditional"
            for name, body, _ in _impl_fns(text, "ValidationTrait")
            if name.startswith("should_") and body.strip() != "false"}


def parse_webhooks(text: str) -> dict:
    """{fn name: True} for each fn the IncomingWebhook impl defines."""
    return {name: True for name, _, _ in _impl_fns(text, "IncomingWebhook")}


def scan_connectors(repo: Path) -> dict[str, dict]:
    out = {}
    for root, kind in ROOTS.items():
        for path in sorted((repo / SRC / root).glob("*.rs")):
            text = path.read_text(encoding="utf-8")
            masked = mask(text)
            struct = STRUCT.search(masked)
            if not struct:
                continue
            if path.stem in out:
                raise ValueError(f"connector id {path.stem!r} is defined under two roots")
            file, auth = rel(repo, path), re.search(r"\bfn\s+get_auth_header\b", masked)
            pre_steps = parse_pre_steps(text)
            out[path.stem] = {
                "id": path.stem, "kind": kind, "struct": struct.group(1), "file": file,
                "flows": parse_flows(text, file), "pre_steps": pre_steps,
                "pre_steps_src": {n: src(repo, path, line_of(text, i))
                                  for n, _, i in _impl_fns(text, "ValidationTrait") if n in pre_steps},
                "webhooks": parse_webhooks(text),
                "webhooks_src": {n: src(repo, path, line_of(text, i))
                                 for n, _, i in _impl_fns(text, "IncomingWebhook")},
                "auth_src": src(repo, path, line_of(text, auth.start())) if auth else None,
                "dir_files": [file] + sorted(rel(repo, p) for p in path.with_suffix("").rglob("*.rs")),
            }
    return out


def references(repo: Path, conn: dict, identifiers: list[str]) -> dict[str, bool]:
    """{identifier: appears as a whole word in the connector's own non-test files}. Plain text, so comments count."""
    blob = "\n".join((repo / f).read_text(encoding="utf-8") for f in conn["dir_files"] if not TEST_FILE.search(f))
    return {i: re.search(rf"\b{re.escape(i)}\b", blob) is not None for i in identifiers}


def code_refs(text: str, identifier: str) -> list:
    """(line, refused) for each whole-word identifier in the masked text (comments and strings don't count). R44:
    refused only when its line is an existence check on it (`<id>[.as_ref()].is_some()` / `.is_some_and(`, or
    `if let Some(…` naming it) and that line or one of the next 4 constructs a `…Error::NotSupported / NotImplemented`.
    Anything else (a bound match arm, `== Some(true)`…) is a read."""
    masked = mask(text)
    lines = masked.split("\n")
    ident = re.escape(identifier)
    exists = re.compile(rf"\b{ident}(?:\s*\.\s*as_ref\(\))?\s*\.\s*is_some(?:_and)?\s*\(|\bif\s+let\s+Some\s*\(.*\b{ident}\b")
    out = []
    for m in re.finditer(rf"\b{ident}\b", masked):
        ln = line_of(masked, m.start())
        refused = bool(exists.search(lines[ln - 1]) and REFUSAL.search("\n".join(lines[ln - 1:ln + 4])))
        arm = ARM.match(masked, m.end())
        if arm and not BINDS.search(arm.group(1) or ""):  # R45: a non-binding arm whose body is the error
            arrow = line_of(masked, arm.end())
            body = masked[arm.end():len("\n".join(lines[:arrow + 3]))].split("=>")[0]  # stop at the next arm
            refused = refused or bool(REFUSAL.search(body))
        out.append((ln, refused))
    return out


def refusals(repo: Path, conn: dict, identifiers: list[str]) -> dict[str, list]:
    """{identifier: [src of each refusal]} when every code reference in the connector's own non-test files is a
    refusal; [] when there is none or any reference is a real read."""
    refs = {i: [] for i in identifiers}
    for f in conn["dir_files"]:
        if not TEST_FILE.search(f):
            text = (repo / f).read_text(encoding="utf-8")
            for i in identifiers:
                refs[i] += [({"file": f, "line": ln}, refused) for ln, refused in code_refs(text, i)]
    return {i: [w for w, _ in r] if r and all(refused for _, refused in r) else [] for i, r in refs.items()}
