#!/usr/bin/env python3
"""3DS dispatch gate for UCS connectors.

Four static checks over a connector's source, plus an optional cross-check against
the run's plan.json:

  TDS-01  The PostAuthenticate leg must not move money. The composite loop
          (crates/internal/composite-service/src/payments.rs, PostAuthenticate arm)
          has no break condition, so control always returns to next_authentication_step
          and the only non-looping successor is Authorize -- which charges. A
          PostAuthenticate that already charged therefore produces a second,
          independent, full-amount charge with no CAVV/ECI.
  TDS-02  Every authentication marker the connector declares must be reachable:
          next_authentication_step has to be able to return it, and it must agree
          with plan.json .three_ds.legs_used.
  TDS-03  next_authentication_step must terminate from every reachable state.
  TDS-04  Zero-leg 3DS (no marker declared, plan.json .three_ds.applicable): the plan's
          legs_used is [] and return_leg is authorize_redirect_response | psync; the
          Authorize response conversion maps AttemptStatus::AuthenticationPending and sets
          redirection_data to something other than None; and for
          authorize_redirect_response the connector reads request.redirect_response, the
          branch that tells the return Authorize from the initial charge. Without a plan,
          or with three_ds not applicable, a connector with no markers is TDS-00
          not_applicable.

Exit codes: 0 pass, 1 fail, 2 could not parse (treated as fail by the caller).
Stdlib only.
"""

import argparse
import json
import os
import re
import sys

MARKERS = ("PreAuthenticate", "Authenticate", "PostAuthenticate")
STEPS = ("PreAuthenticate", "Authenticate", "PostAuthenticate", "Authorize")
REDIRECT_STATES = ("InitialRequest", "RedirectWithParams", "RedirectWithoutParams")
# completed_step domain: None plus Some(<marker>). Authorize is never a completed_step
# (the composite loop breaks unconditionally on that arm) so it is not in this list.
COMPLETED = (None,) + MARKERS


# --------------------------------------------------------------------------- utils

def _strip_comments(src):
    """Blank out // and /* */ comments, preserving offsets and newlines."""
    out = []
    i, n = 0, len(src)
    while i < n:
        two = src[i:i + 2]
        if two == "//":
            j = src.find("\n", i)
            j = n if j < 0 else j
            out.append(" " * (j - i))
            i = j
        elif two == "/*":
            j = src.find("*/", i + 2)
            j = n if j < 0 else j + 2
            out.append("".join(c if c == "\n" else " " for c in src[i:j]))
            i = j
        elif src[i] == '"':
            j = i + 1
            while j < n and src[j] != '"':
                j += 2 if src[j] == "\\" else 1
            j = min(j + 1, n)
            out.append(src[i:j])
            i = j
        else:
            out.append(src[i])
            i += 1
    return "".join(out)


def _match_delim(src, start, open_ch, close_ch):
    """Index just past the delimiter that opens at or after `start`. -1 if unbalanced."""
    i = src.find(open_ch, start)
    if i < 0:
        return -1
    depth = 0
    while i < len(src):
        if src[i] == open_ch:
            depth += 1
        elif src[i] == close_ch:
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return -1


def _line_of(src, idx):
    return src.count("\n", 0, idx) + 1


def _ev(path, src, idx, text, signal):
    return {
        "file": path,
        "line": _line_of(src, idx),
        "text": text.strip()[:200],
        "signal": signal,
    }


# ------------------------------------------------------------------- source loading

def load_sources(connector, src_root):
    """{path: (raw, decommented)} for <root>/<c>.rs and <root>/<c>/*.rs.

    macros.rs is never included: it holds the macro definitions and would match
    every construct this gate greps for.
    """
    files = {}
    top = os.path.join(src_root, connector + ".rs")
    if os.path.isfile(top):
        files[top] = None
    sub = os.path.join(src_root, connector)
    if os.path.isdir(sub):
        for name in sorted(os.listdir(sub)):
            if name.endswith(".rs") and name != "macros.rs":
                files[os.path.join(sub, name)] = None
    out = {}
    for path in files:
        with open(path, "r", encoding="utf-8", errors="replace") as fh:
            raw = fh.read()
        out[path] = (raw, _strip_comments(raw))
    return out


# --------------------------------------------------------- macro / impl block finders

def macro_impl_blocks(text):
    """[(flow_name, body, start_idx)] for each macros::macro_connector_implementation! call."""
    blocks = []
    for m in re.finditer(r"macro_connector_implementation!\s*\(", text):
        end = _match_delim(text, m.start(), "(", ")")
        if end < 0:
            continue
        body = text[m.start():end]
        fm = re.search(r"\bflow_name\s*:\s*(\w+)", body)
        if fm:
            blocks.append((fm.group(1), body, m.start()))
    return blocks


def get_url_body(macro_body):
    """Normalised text of the macro block's get_url fn, or None."""
    m = re.search(r"fn\s+get_url\s*\(", macro_body)
    if not m:
        return None
    sig_end = _match_delim(macro_body, m.start(), "(", ")")
    if sig_end < 0:
        return None
    body_end = _match_delim(macro_body, sig_end, "{", "}")
    if body_end < 0:
        return None
    body = macro_body[macro_body.index("{", sig_end):body_end]
    body = re.sub(r"\bself\.", "", body)
    body = re.sub(r"\breq\b", "", body)
    return re.sub(r"\s+", "", body)


def impl_header_and_body(text, idx):
    """(header, body, body_start) for the `impl` token at idx."""
    brace = text.find("{", idx)
    if brace < 0:
        return None
    # Skip past generics/where-clause angle brackets to find the real body brace.
    i, depth = idx, 0
    while i < len(text):
        c = text[i]
        if c == "<":
            depth += 1
        elif c == ">":
            depth -= 1
        elif c == "{" and depth <= 0:
            brace = i
            break
        i += 1
    end = _match_delim(text, brace, "{", "}")
    if end < 0:
        return None
    return text[idx:brace], text[brace:end], brace


def postauth_request_impls(text):
    """impl blocks that BUILD a PostAuthenticate request (not parse its response)."""
    found = []
    for m in re.finditer(r"\bimpl\b", text):
        hb = impl_header_and_body(text, m.start())
        if not hb:
            continue
        header, body, body_start = hb
        if "PaymentsPostAuthenticateData" not in header and "PaymentsPostAuthenticateData" not in body:
            continue
        # The response direction is `... for RouterDataV2<...>`; skip it.
        if re.match(r"\s*RouterDataV2\b", _impl_target(header) or header):
            continue
        found.append((header, body, body_start))
    return found


def _impl_target(header):
    """The type after the top-level ` for ` of an impl header, or None for an inherent impl."""
    depth, cut = 0, None
    for i, c in enumerate(header):
        if c == "<":
            depth += 1
        elif c == ">":
            depth -= 1
        elif depth == 0 and header.startswith(" for ", i):
            cut = i + 5
    return None if cut is None else header[cut:]


# ------------------------------------------------------------------ declared markers

def declared_markers(sources):
    """Markers the connector wires up, minus those parked as not_implemented/not_supported.

    Two shapes declare a leg. A leg the connector calls out for appears as a `flow:` entry
    in create_all_prerequisites!. A leg answered locally -- no outbound call -- is declared
    by macro_connector_local_flow_implementation!, which replaces both the prerequisite and
    the ConnectorIntegrationV2 impl, so it has no create_all_prerequisites! entry at all
    (worldpayxml PreAuthenticate). Both must be read: a connector whose only authentication
    leg is local would otherwise come back with declared == set(), which takes the TDS-00
    not_applicable exit and skips all three checks -- TDS-01 included.
    """
    declared, parked = set(), set()
    for path, (_raw, text) in sources.items():
        for m in re.finditer(r"create_all_prerequisites!\s*\(", text):
            end = _match_delim(text, m.start(), "(", ")")
            if end < 0:
                continue
            for fm in re.finditer(r"\bflow\s*:\s*(\w+)\s*,", text[m.start():end]):
                if fm.group(1) in MARKERS:
                    declared.add(fm.group(1))
        for m in re.finditer(r"macro_connector_local_flow_implementation!\s*\(", text):
            end = _match_delim(text, m.start(), "(", ")")
            if end < 0:
                continue
            # one flow_name per invocation; payhere declares Authorize this way, not a marker
            fm = re.search(r"\bflow_name\s*:\s*(\w+)\s*,", text[m.start():end])
            if fm and fm.group(1) in MARKERS:
                declared.add(fm.group(1))
        for m in re.finditer(r"macro_connector_flow_status_impls!\s*\(", text):
            end = _match_delim(text, m.start(), "(", ")")
            if end < 0:
                continue
            body = text[m.start():end]
            for key in ("not_implemented", "not_supported"):
                km = re.search(r"\b%s\s*:\s*\[" % key, body)
                if not km:
                    continue
                lend = _match_delim(body, km.start(), "[", "]")
                if lend < 0:
                    continue
                for name in re.findall(r"\w+", body[body.index("[", km.start()):lend]):
                    if name in MARKERS:
                        parked.add(name)
    return declared - parked, parked


# ------------------------------------------------- next_authentication_step extraction

class HookParseError(Exception):
    pass


def _norm_state_pat(pat):
    pat = pat.strip()
    if pat == "_":
        return list(REDIRECT_STATES)
    names = re.findall(r"RedirectState::(\w+)", pat)
    if not names:
        raise HookParseError("unrecognised redirect_state pattern: %r" % pat[:60])
    for n in names:
        if n not in REDIRECT_STATES:
            raise HookParseError("unknown RedirectState::%s" % n)
    return names


def _norm_completed_pat(pat):
    pat = pat.strip()
    if pat == "_":
        return list(COMPLETED)
    out = []
    if re.search(r"\bNone\b", pat):
        out.append(None)
    for n in re.findall(r"AuthenticationStep::(\w+)", pat):
        if n not in STEPS:
            raise HookParseError("unknown AuthenticationStep::%s" % n)
        out.append(n)
    if not out:
        raise HookParseError("unrecognised completed_step pattern: %r" % pat[:60])
    return out


def _split_top(text, sep):
    """Split on `sep` at nesting depth 0 (parens/brackets/angles)."""
    parts, depth, cur = [], 0, []
    for ch in text:
        if ch in "(<[":
            depth += 1
        elif ch in ")>]":
            depth -= 1
        if ch == sep and depth == 0:
            parts.append("".join(cur))
            cur = []
        else:
            cur.append(ch)
    parts.append("".join(cur))
    return parts


def _find_fat_arrow(text, start):
    """Index of the next `=>` at nesting depth 0. Angle brackets are deliberately not
    counted: `>` is part of the arrow itself."""
    depth = 0
    i = start
    while i < len(text) - 1:
        c = text[i]
        if c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
        elif c == "=" and text[i + 1] == ">" and depth == 0:
            return i
        i += 1
    return -1


def parse_hook(sources):
    """[(state_list, completed_list, step, line)] in source order, or None if the fn
    is absent. Raises HookParseError on a shape this gate cannot reason about."""
    for path, (_raw, text) in sources.items():
        m = re.search(r"fn\s+next_authentication_step\s*\(", text)
        if not m:
            continue
        sig_end = _match_delim(text, m.start(), "(", ")")
        if sig_end < 0:
            raise HookParseError("unbalanced signature")
        body_start = text.index("{", sig_end)
        body_end = _match_delim(text, sig_end, "{", "}")
        if body_end < 0:
            raise HookParseError("unbalanced body")
        body = text[body_start:body_end]

        mm = re.search(r"\bmatch\s+(.+?)\s*\{", body, re.S)
        if not mm:
            bare = re.search(r"AuthenticationStep::(\w+)", body)
            if bare:
                return [(list(REDIRECT_STATES), list(COMPLETED), bare.group(1),
                         _line_of(text, body_start + bare.start()))], path
            raise HookParseError("no match expression and no AuthenticationStep returned")

        scrutinee = mm.group(1).strip()
        tuple_form = scrutinee.startswith("(")
        if not tuple_form and "redirect_state" not in scrutinee:
            raise HookParseError("unsupported match scrutinee: %r" % scrutinee[:60])

        arms_end = _match_delim(body, mm.start(), "{", "}")
        if arms_end < 0:
            raise HookParseError("unbalanced match arms")
        arms_src = body[body.index("{", mm.start()) + 1:arms_end - 1]

        arms, pos = [], 0
        while pos < len(arms_src):
            fat = _find_fat_arrow(arms_src, pos)
            if fat < 0:
                break
            pat = arms_src[pos:fat].strip().strip(",").strip()
            if re.search(r"\bif\b", pat):
                raise HookParseError("guarded match arm: %r" % pat[:60])

            # Advance past the arm body: either a braced block or everything up to the
            # next top-level comma. Getting this wrong walks into the next arm's pattern.
            k = fat + 2
            while k < len(arms_src) and arms_src[k].isspace():
                k += 1
            if k < len(arms_src) and arms_src[k] == "{":
                end = _match_delim(arms_src, k, "{", "}")
                if end < 0:
                    raise HookParseError("unbalanced arm block")
                rhs, pos = arms_src[k:end], end
                while pos < len(arms_src) and (arms_src[pos].isspace() or arms_src[pos] == ","):
                    pos += 1
            else:
                depth, e = 0, k
                while e < len(arms_src):
                    c = arms_src[e]
                    if c in "([{":
                        depth += 1
                    elif c in ")]}":
                        depth -= 1
                    elif c == "," and depth == 0:
                        break
                    e += 1
                rhs, pos = arms_src[k:e], e + 1

            rm = re.search(r"AuthenticationStep::(\w+)", rhs)
            if not rm:
                raise HookParseError("arm does not return an AuthenticationStep: %r" % pat[:60])
            step = rm.group(1)
            if step not in STEPS:
                raise HookParseError("unknown AuthenticationStep::%s" % step)

            if pat.startswith("(") and pat.endswith(")"):
                halves = _split_top(pat[1:-1], ",")
                halves = [h for h in halves if h.strip()]
                if len(halves) != 2:
                    raise HookParseError("tuple arm is not a pair: %r" % pat[:60])
                states = _norm_state_pat(halves[0])
                completed = _norm_completed_pat(halves[1])
            elif tuple_form:
                if pat == "_":
                    states, completed = list(REDIRECT_STATES), list(COMPLETED)
                else:
                    raise HookParseError("non-tuple arm in a tuple match: %r" % pat[:60])
            else:
                states = _norm_state_pat(pat) if pat != "_" else list(REDIRECT_STATES)
                completed = list(COMPLETED)
            arms.append((states, completed, step,
                         _line_of(text, body_start + mm.start() + fat)))
        if not arms:
            raise HookParseError("no arms parsed")
        return arms, path
    return None, None


def resolve(arms, state, completed):
    """First-match-wins, like rustc. Falls back to the trait default (Authorize)."""
    for states, completes, step, _line in arms:
        if state in states and completed in completes:
            return step
    return "Authorize"


# ------------------------------------------------------------------------- the checks

def check_tds01(sources, plan, declared):
    """PostAuthenticate must not move money."""
    evidence, warn = [], []

    # Signal A -- the request builder derives a transaction type from the capture method,
    # or otherwise reads capture_method. This is what distinguishes "settle the payment"
    # from "validate the authentication result".
    for path, (raw, text) in sources.items():
        for _header, body, body_start in postauth_request_impls(text):
            for pat, sig in (
                (r"get_from_capture_method", "get_from_capture_method"),
                (r"\brequest\.capture_method\b", "request.capture_method"),
                (r"\bcapture_method\b", "capture_method"),
            ):
                m = re.search(pat, body)
                if m:
                    idx = body_start + m.start()
                    line_text = raw.splitlines()[_line_of(text, idx) - 1] if raw else ""
                    evidence.append(_ev(path, text, idx, line_text, "A:" + sig))
                    break
            m = re.search(r"\brequest\.(?:money|amount)\b", body)
            if m:
                idx = body_start + m.start()
                line_text = raw.splitlines()[_line_of(text, idx) - 1] if raw else ""
                warn.append(_ev(path, text, idx, line_text, "C:" + m.group(0)))

    # Signal B -- PostAuthenticate posts to the same URL as Authorize.
    urls = {}
    for path, (_raw, text) in sources.items():
        for flow, body, start in macro_impl_blocks(text):
            if flow in ("Authorize", "PostAuthenticate"):
                u = get_url_body(body)
                if u:
                    urls.setdefault(flow, []).append((u, path, text, start))
    if "Authorize" in urls and "PostAuthenticate" in urls:
        auth_urls = {u for u, _p, _t, _s in urls["Authorize"]}
        for u, path, text, start in urls["PostAuthenticate"]:
            if u in auth_urls:
                justified = False
                for call in (plan or {}).get("three_ds", {}).get("calls", []) or []:
                    if call.get("maps_to") == "PostAuthenticate" and call.get("same_endpoint_justified"):
                        justified = True
                if not justified:
                    evidence.append(_ev(path, text, start,
                                        "PostAuthenticate get_url == Authorize get_url",
                                        "B:same_endpoint_as_authorize"))

    # TDS-01b -- code declares the marker, the plan does not map a call to it.
    if plan is not None and "PostAuthenticate" in declared:
        td = plan.get("three_ds") or {}
        if td.get("applicable"):
            mapped = [c for c in (td.get("calls") or []) if c.get("maps_to") == "PostAuthenticate"]
            if not mapped:
                evidence.append({
                    "file": "plan.json", "line": 0,
                    "text": "three_ds.calls[] has no entry with maps_to == PostAuthenticate",
                    "signal": "TDS-01b:plan_code_divergence",
                })

    msg = ("PostAuthenticate moves money. The composite loop's PostAuthenticate arm has no "
           "break, so control returns to next_authentication_step and routes to Authorize, "
           "which charges again -- a second full-amount charge with no CAVV/ECI.")
    return {
        "id": "TDS-01", "name": "postauth_charges", "pass": not evidence,
        "evidence": evidence, "warnings": warn,
        "message": msg if evidence else "PostAuthenticate does not move money.",
    }


def check_tds02(declared, parked, arms, hook_path, plan):
    """Declared markers must be reachable, and must agree with the plan."""
    evidence = []
    returned = set()
    if arms:
        for _s, _c, step, _line in arms:
            if step in MARKERS:
                returned.add(step)

    for marker in sorted(declared - returned):
        evidence.append({
            "file": hook_path or "<no next_authentication_step>", "line": 0,
            "text": "%s is wired up but next_authentication_step never returns it" % marker,
            "signal": "TDS-02:dead_leg",
        })
    for marker in sorted(returned & parked):
        evidence.append({
            "file": hook_path or "?", "line": 0,
            "text": "next_authentication_step returns %s, which is parked as "
                    "not_implemented/not_supported (runtime error, not a compile error)" % marker,
            "signal": "TDS-02:returns_unimplemented",
        })
    if plan is not None:
        td = plan.get("three_ds") or {}
        if td.get("applicable"):
            legs = set(td.get("legs_used") or [])
            if legs != declared:
                evidence.append({
                    "file": "plan.json", "line": 0,
                    "text": "three_ds.legs_used %s != declared markers %s"
                            % (sorted(legs), sorted(declared)),
                    "signal": "TDS-02:legs_used_mismatch",
                })
    return {
        "id": "TDS-02", "name": "marker_reachability", "pass": not evidence,
        "evidence": evidence, "warnings": [],
        "message": ("A declared marker the dispatch hook never returns is dead code on the "
                    "composite path." if evidence else "Declared markers are reachable."),
    }


def check_tds03(arms, hook_path, plan):
    """next_authentication_step must terminate from every reachable state."""
    if not arms:
        return {"id": "TDS-03", "name": "termination", "pass": True, "evidence": [],
                "warnings": [], "message": "No dispatch hook; trait default returns Authorize."}

    justified = {b.get("leg") for b in ((plan or {}).get("three_ds", {}) or {}).get(
        "break_justifications", []) or []}
    evidence, warnings = [], []

    for start_state in REDIRECT_STATES:
        seen, completed, guard = [], None, 0
        saw_postauth = False
        while guard < 32:
            guard += 1
            key = (start_state, completed)
            if key in seen:
                cycle = seen[seen.index(key):]
                if saw_postauth:
                    evidence.append({
                        "file": hook_path, "line": 0,
                        "text": "cycle from (%s, None): %s" % (
                            start_state,
                            " -> ".join("(%s, %s)" % (s, c) for s, c in cycle)),
                        "signal": "TDS-03:postauth_cycle",
                    })
                else:
                    legs = {c for _s, c in cycle if c}
                    if not legs & justified:
                        warnings.append({
                            "file": hook_path, "line": 0,
                            "text": "cycle from (%s, None) over %s relies on an unrecorded break"
                                    % (start_state, sorted(legs)),
                            "signal": "TDS-03:unjustified_break",
                        })
                break
            seen.append(key)
            step = resolve(arms, start_state, completed)
            if step == "Authorize":
                break
            if step == "PostAuthenticate":
                saw_postauth = True
            # Pessimistic walk: assume the leg did not produce a break condition.
            completed = step
    return {
        "id": "TDS-03", "name": "termination", "pass": not evidence,
        "evidence": evidence, "warnings": warnings,
        "message": ("next_authentication_step cannot terminate: a PostAuthenticate cycle is "
                    "unconditional, because that arm has no break."
                    if evidence else "Dispatch terminates from every reachable state."),
    }


RETURN_LEGS = ("authorize_redirect_response", "psync")


def _blank_strings(text):
    """Blank string- and char-literal contents (offsets kept) so a brace in a format string or
    a `'{'` is not counted as nesting. Char literals go first: `'"'` (adyen) would otherwise
    open a string that runs to the next quote."""
    return re.sub(r"'(?:\\.|[^'\\])'|\"(?:\\.|[^\"\\])*\"",
                  lambda m: m.group(0)[0] + "".join(c if c == "\n" else " "
                                                    for c in m.group(0)[1:-1]) + m.group(0)[-1],
                  text, flags=re.S)


def _response_impls(text):
    """[(header, body, body_start, target)] for impls whose target is RouterDataV2<...>.
    `target` is the header text after the top-level ` for `."""
    found = []
    for m in re.finditer(r"\bimpl\b", text):
        hb = impl_header_and_body(text, m.start())
        if not hb:
            continue
        header, body, body_start = hb
        target = (_impl_target(header) or "").strip()
        if re.match(r"RouterDataV2\b", target):
            found.append((header, body, body_start, target))
    return found


def _fn_bodies(text, plain, lo, hi):
    """{name: (body, body_start, fn_at)} for every `fn` between lo and hi of `text`."""
    out = {}
    for m in re.finditer(r"\bfn\s+(\w+)\b", plain[lo:hi]):
        at = lo + m.end()
        sig_end = _match_delim(plain, at, "(", ")")
        body_end = _match_delim(plain, sig_end, "{", "}") if sig_end >= 0 else -1
        if body_end < 0 or body_end > hi:
            continue
        start = plain.index("{", sig_end)
        out.setdefault(m.group(1), (text[start:body_end], start, lo + m.start()))
    return out


def _helper_fns(text):
    """({name: (body, start)} free fns at brace depth 0, {name: (body, start)} methods of
    inherent `impl X { ... }` blocks -- citigate `response.attempt_status()`, mollie
    `status.to_attempt_status()`)."""
    plain = _blank_strings(text)
    free = {}
    for name, (body, start, fn_at) in _fn_bodies(text, plain, 0, len(plain)).items():
        if plain.count("{", 0, fn_at) == plain.count("}", 0, fn_at):
            free[name] = (body, start)
    methods = {}
    for m in re.finditer(r"\bimpl\b", plain):
        hb = impl_header_and_body(plain, m.start())
        if hb and _impl_target(hb[0]) is None:
            lo = hb[2] + 1
            for name, (body, start, _at) in _fn_bodies(text, plain, lo,
                                                        lo + len(hb[1]) - 1).items():
                methods.setdefault(name, (body, start))
    return free, methods


def _type_aliases(sources):
    """{alias: target} from `use ... A as B` and `type B = A;`, so a response_body named by
    an alias (rapyd `RapydPaymentsResponse as RapydAuthorizeResponse`, ppro / pinelabs_online
    `pub type ...AuthorizeResponse = ...;`) still finds the impl written against its target."""
    out = {}
    for _path, (_raw, text) in sources.items():
        for m in re.finditer(r"\b(\w+)\s+as\s+(\w+)\b", text):
            out.setdefault(m.group(2), m.group(1))
        for m in re.finditer(r"\btype\s+(\w+)(?:\s*<[^=;]*>)?\s*=\s*(?:\w+::)*(\w+)", text):
            out.setdefault(m.group(1), m.group(2))
    return out


def authorize_response_closure(sources):
    """[(path, text, body_start, body)]: the Authorize response conversion plus what it
    delegates to -- a generic `RouterDataV2<F, ...>` impl when it calls `Self::try_from`
    (stripe) or `Self::foreign_try_from` (adyen), the free fns (ilixium `map_attempt_status`)
    and inherent methods (citigate `.attempt_status()`) it calls, and `From<_> for
    AttemptStatus` impls when it converts a status (stripe), to a fixed point.

    The conversion is an impl for `RouterDataV2<Authorize, ...>`, one for
    `RouterDataV2<F, PaymentFlowData, PaymentsAuthorizeData<..>, ...>` (braintree), or one
    whose `ResponseRouterData<X, ...>` names the Authorize `response_body` or an alias of it;
    for a locally answered Authorize (payhere `macro_connector_local_flow_implementation!`) it
    is the macro's `handle_response` fn.

    ponytail: name-level reachability, not a call graph -- a helper with the same name in
    another file of the connector is pulled in too. Over-inclusion can only make the check
    pass more easily, never fail a correct connector.
    """
    aliases = _type_aliases(sources)
    resp_types, local_handlers = set(), set()
    for _path, (_raw, text) in sources.items():
        for m in re.finditer(r"macro_connector_local_flow_implementation!\s*\(", text):
            body = text[m.start():_match_delim(text, m.start(), "(", ")")]
            hm = re.search(r"\bhandle_response\s*:\s*(\w+)", body)
            if hm and re.search(r"\bflow_name\s*:\s*Authorize\s*,", body):
                local_handlers.add(hm.group(1))
        for m in re.finditer(r"create_all_prerequisites!\s*\(", text):
            end = _match_delim(text, m.start(), "(", ")")
            for em in re.finditer(r"\bflow\s*:\s*Authorize\s*,\s*request_body\s*:\s*[^,]+,\s*"
                                  r"response_body\s*:\s*(\w+)", text[m.start():end]):
                name = em.group(1)
                while name not in resp_types:
                    resp_types.add(name)
                    name = aliases.get(name, name)

    impls, fns, methods, status_from_impls = [], {}, {}, []
    for path, (_raw, text) in sources.items():
        for header, body, start, target in _response_impls(text):
            impls.append((path, text, start, body, header, target))
        free, meth = _helper_fns(text)
        for name, (body, start) in free.items():
            fns.setdefault(name, (path, text, start, body))
        for name, (body, start) in meth.items():
            methods.setdefault(name, (path, text, start, body))
        for m in re.finditer(r"\bimpl\b", text):
            hb = impl_header_and_body(text, m.start())
            if hb and re.search(r"\bFrom<[^{]*>\s+for\s+(?:\w+::)*AttemptStatus$", hb[0].strip()):
                status_from_impls.append((path, text, hb[2], hb[1].replace("Self::", "AttemptStatus::")))

    picked = [i for i in impls
              if re.match(r"RouterDataV2\s*<\s*(?:Authorize\b|\w+\s*,\s*PaymentFlowData\s*,"
                          r"\s*PaymentsAuthorizeData\b)", i[5])
              or any(re.search(r"ResponseRouterData\s*<\s*(?:\w+::)*%s\b" % re.escape(t), i[4])
                     for t in resp_types)]
    closure = [(p, t, s, b) for p, t, s, b, _h, _g in picked]
    closure += [fns[h] for h in sorted(local_handlers) if h in fns]
    seen, generic_added, from_added = set(), False, False
    for _round in range(8):
        before = len(closure)
        joined = "\n".join(b for _p, _t, _s, b in closure)
        if not generic_added and re.search(r"\b(?:Self|RouterDataV2)::(?:foreign_)?try_from\(",
                                           joined):
            generic_added = True
            closure += [(p, t, s, b) for p, t, s, b, _h, g in impls
                        if re.match(r"RouterDataV2\s*<\s*[A-Z]\w*\s*,", g)
                        and (p, t, s, b) not in closure]
        if not from_added and re.search(r"AttemptStatus::from\(|\.into\(\)", joined):
            from_added = True
            closure += status_from_impls
        calls = [(fns, n) for n in re.findall(r"(?<![.\w])([a-z_]\w*)\s*\(", joined)]
        calls += [(methods, n) for n in re.findall(r"\.\s*([a-z_]\w*)\s*\(", joined)]
        for table, name in calls:
            if name in table and (id(table), name) not in seen:
                seen.add((id(table), name))
                closure.append(table[name])
        if len(closure) == before:
            break
    return closure, bool(closure)


def check_tds04(sources, three_ds):
    """Zero-leg 3DS: Authorize itself returns the redirect, and the return leg is wired."""
    evidence = []
    legs = list(three_ds.get("legs_used") or [])
    ret = three_ds.get("return_leg")
    if legs:
        evidence.append({"file": "plan.json", "line": 0,
                         "text": "three_ds.legs_used %s but the connector declares no "
                                 "authentication markers" % legs,
                         "signal": "TDS-04:legs_used_not_empty"})
    if ret not in RETURN_LEGS:
        evidence.append({"file": "plan.json", "line": 0,
                         "text": "three_ds.return_leg %r is not one of %s" % (ret, list(RETURN_LEGS)),
                         "signal": "TDS-04:return_leg_missing"})

    closure, found = authorize_response_closure(sources)
    if not found:
        evidence.append({"file": "", "line": 0,
                         "text": "no Authorize response conversion found (no impl for "
                                 "RouterDataV2<Authorize, ...> or for the Authorize response_body)",
                         "signal": "TDS-04:no_authorize_response"})
    else:
        pending = redirect = None
        for path, text, start, body in closure:
            pending = pending or re.search(r"\bAttemptStatus::AuthenticationPending\b", body)
            for rm in re.finditer(r"\bredirection_data\b", body):
                if not re.match(r"\s*[:=]\s*(?:None\b|Box::new\(\s*None\s*\))", body[rm.end():]):
                    redirect = redirect or rm
        if pending is None:
            evidence.append({"file": closure[0][0], "line": _line_of(closure[0][1], closure[0][2]),
                             "text": "the Authorize response never maps to "
                                     "AttemptStatus::AuthenticationPending",
                             "signal": "TDS-04:no_authentication_pending"})
        if redirect is None:
            evidence.append({"file": closure[0][0], "line": _line_of(closure[0][1], closure[0][2]),
                             "text": "the Authorize response only ever sets redirection_data: None",
                             "signal": "TDS-04:no_redirection_data"})

    if ret == "authorize_redirect_response":
        reads = [(p, t, m) for p, (_r, t) in sources.items()
                 for m in [re.search(r"\.\s*redirect_response\b", t)] if m]
        if not reads:
            evidence.append({"file": "", "line": 0,
                             "text": "return_leg is authorize_redirect_response but no code reads "
                                     "request.redirect_response, so the return Authorize would "
                                     "re-run the initial charge",
                             "signal": "TDS-04:no_redirect_response_branch"})
    return {
        "id": "TDS-04", "name": "zero_leg_redirect", "pass": not evidence,
        "evidence": evidence, "warnings": [],
        "message": ("Zero-leg 3DS is not wired: Authorize must return AuthenticationPending "
                    "with redirection_data, and the plan's return_leg must be served."
                    if evidence else "Authorize returns the 3DS redirect and the return leg is wired."),
    }


def zero_leg_check(sources, plan):
    """No authentication marker declared: TDS-04 when the plan says 3DS applies (Authorize
    carries the redirect), else TDS-00 not_applicable."""
    three_ds = (plan or {}).get("three_ds") or {}
    if three_ds.get("applicable"):
        return check_tds04(sources, three_ds)
    return {"id": "TDS-00", "name": "not_applicable", "pass": True, "evidence": [],
            "warnings": [], "message": "Connector declares no authentication markers."}


def main():
    ap = argparse.ArgumentParser(description="3DS dispatch gate for UCS connectors")
    ap.add_argument("--connector", required=True)
    ap.add_argument("--src", default="crates/integrations/connector-integration/src/connectors")
    ap.add_argument("--plan", help="RUN_DIR/plan/plan.json (optional)")
    ap.add_argument("--out", help="write the JSON report here")
    args = ap.parse_args()

    sources = load_sources(args.connector, args.src)
    if not sources:
        print("threeds_gate: no source for connector %r under %s" % (args.connector, args.src),
              file=sys.stderr)
        return 2

    plan = None
    if args.plan and os.path.isfile(args.plan):
        with open(args.plan, "r", encoding="utf-8") as fh:
            plan = json.load(fh)

    declared, parked = declared_markers(sources)
    report = {"connector": args.connector, "pass": True, "checks": [],
              "unparsed": [], "needs_human": []}

    if not declared and not any("PaymentsPostAuthenticateData" in t for _r, t in sources.values()):
        report["checks"].append(zero_leg_check(sources, plan))
    else:
        try:
            arms, hook_path = parse_hook(sources)
        except HookParseError as exc:
            arms, hook_path = None, None
            report["unparsed"].append({"what": "next_authentication_step", "why": str(exc)})
            report["needs_human"].append(
                "next_authentication_step could not be parsed (%s); TDS-02 and TDS-03 were "
                "not evaluated. Review by hand." % exc)
        report["checks"].append(check_tds01(sources, plan, declared))
        if not report["unparsed"]:
            report["checks"].append(check_tds02(declared, parked, arms, hook_path, plan))
            report["checks"].append(check_tds03(arms, hook_path, plan))

    for chk in report["checks"]:
        for w in chk.get("warnings") or []:
            report["needs_human"].append("%s: %s" % (chk["id"], w["text"]))
    report["pass"] = all(c["pass"] for c in report["checks"]) and not report["unparsed"]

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
    """Self-check over the three checks and the Rust parsers they depend on.

    `sources` is {path: (raw, comment_stripped)}, so fixture Rust strings exercise the real
    parsers without a checkout. Fixtures reproduce the SHAPES that caused the defects these
    checks exist for, not simplified stand-ins.
    """
    def src(text):
        return {"nuvei.rs": (text, _strip_comments(text))}

    # -- comment stripping must preserve offsets so reported line numbers stay true --------
    raw = "let a = 1; // kill\nlet b = /* kill */ 2;\n"
    st = _strip_comments(raw)
    assert len(st) == len(raw), "offsets shifted; every reported line number would be wrong"
    assert st.count("\n") == raw.count("\n")
    assert "kill" not in st
    assert _line_of(raw, raw.index("let b")) == 2

    # -- brace matching -------------------------------------------------------------------
    t = "f( a, g(b), c ) tail"
    end = _match_delim(t, 0, "(", ")")
    # the index is PAST the closing delimiter, and the nested g(b) must not end the match early
    assert t[:end] == "f( a, g(b), c )", t[:end]
    assert "tail" not in t[:end]
    assert _match_delim("f( unclosed", 0, "(", ")") < 0, "an unbalanced delimiter must report -1"

    # -- declared_markers: wired up, minus parked -----------------------------------------
    rs = """
    create_all_prerequisites!(
        connector_name: Nuvei,
        api: [ (flow: PreAuthenticate, request_body: X,), (flow: Authenticate, request_body: Y,),
               (flow: PostAuthenticate, request_body: Z,), ],
    );
    macro_connector_flow_status_impls!(
        connector: Nuvei,
        not_implemented: [PostAuthenticate],
    );
    """
    declared, parked = declared_markers(src(rs))
    # PostAuthenticate is wired up AND parked, so the subtraction is load-bearing: without it
    # a leg that only errors at runtime would read as implemented.
    assert declared == {"PreAuthenticate", "Authenticate"}, declared
    assert parked == {"PostAuthenticate"}, parked
    assert "PostAuthenticate" not in declared

    # a leg answered locally has no create_all_prerequisites! entry (worldpayxml shape)
    rs = """
    macros::macro_connector_local_flow_implementation!(
        connector: Worldpayxml,
        flow_name: PreAuthenticate,
        flow_request: PaymentsPreAuthenticateData<T>,
    );
    macros::macro_connector_local_flow_implementation!(
        connector: Payhere,
        flow_name: Authorize,
        flow_request: PaymentsAuthorizeData<T>,
    );
    macro_connector_flow_status_impls!(
        connector: Worldpayxml,
        not_implemented: [PostAuthenticate, Authenticate],
    );
    """
    declared, parked = declared_markers(src(rs))
    # without this the connector reads as having no markers at all, takes the TDS-00
    # not_applicable exit, and every check including TDS-01 is skipped
    assert declared == {"PreAuthenticate"}, declared
    assert parked == {"PostAuthenticate", "Authenticate"}, parked
    # an unclosed invocation contributes nothing rather than its truncated body
    declared, _ = declared_markers(src(
        "macro_connector_local_flow_implementation!(\n  flow_name: PreAuthenticate,\n"))
    assert declared == set(), declared

    # -- resolve: first-match-wins, then the trait default --------------------------------
    arms = [({"InitialRequest"}, {None}, "PreAuthenticate", 1),
            ({"InitialRequest"}, {"PreAuthenticate"}, "Authenticate", 2)]
    assert resolve(arms, "InitialRequest", None) == "PreAuthenticate"
    assert resolve(arms, "InitialRequest", "PreAuthenticate") == "Authenticate"
    assert resolve(arms, "RedirectWithParams", None) == "Authorize", "must fall back to the default"

    # -- TDS-02: dead leg, parked return, and plan disagreement ---------------------------
    c = check_tds02({"PostAuthenticate"}, set(), arms, "nuvei.rs", None)
    assert not c["pass"] and c["evidence"][0]["signal"] == "TDS-02:dead_leg", c
    c = check_tds02(set(), {"Authenticate"}, arms, "nuvei.rs", None)
    assert not c["pass"] and c["evidence"][0]["signal"] == "TDS-02:returns_unimplemented", c
    c = check_tds02({"PreAuthenticate", "Authenticate"}, set(), arms, "nuvei.rs",
                    {"three_ds": {"applicable": True, "legs_used": ["PreAuthenticate"]}})
    assert not c["pass"] and c["evidence"][0]["signal"] == "TDS-02:legs_used_mismatch", c
    # agreement passes, and a non-applicable plan is not cross-checked at all
    assert check_tds02({"PreAuthenticate", "Authenticate"}, set(), arms, "nuvei.rs",
                       {"three_ds": {"applicable": True,
                                     "legs_used": ["PreAuthenticate", "Authenticate"]}})["pass"]
    assert check_tds02({"PreAuthenticate", "Authenticate"}, set(), arms, "nuvei.rs",
                       {"three_ds": {"applicable": False, "legs_used": []}})["pass"]

    # -- TDS-03: no hook is a pass; a PostAuthenticate cycle is evidence ------------------
    assert check_tds03([], None, None)["pass"], "no dispatch hook -> trait default, nothing to check"
    loop = [({"InitialRequest"}, {None, "PostAuthenticate"}, "PostAuthenticate", 1)]
    c = check_tds03(loop, "nuvei.rs", None)
    assert not c["pass"] and any(e["signal"] == "TDS-03:postauth_cycle" for e in c["evidence"]), c
    # a terminating hook has nothing to report
    assert check_tds03([({"InitialRequest"}, {None}, "Authorize", 1)], "nuvei.rs", None)["pass"]

    # -- TDS-01: the money-moving signal, in the shape that caused the defect -------------
    # A PostAuthenticate request builder that reads capture_method is settling the payment,
    # not validating an authentication result -- and the composite loop's only non-looping
    # successor is Authorize, so this charges twice with no CAVV/ECI.
    bad = """
    impl TryFrom<Router<PaymentsPostAuthenticateData>> for NuveiPaymentsRequest {
        fn try_from(item: Router) -> Result<Self> {
            let tx = get_from_capture_method(item.request.capture_method);
            Ok(Self { transaction_type: tx })
        }
    }
    """
    c = check_tds01(src(bad), None, set())
    assert not c["pass"], c
    assert any(e["signal"].startswith("A:") for e in c["evidence"]), c["evidence"]
    # the RESPONSE direction (`... for RouterDataV2<...>`) must be skipped, not flagged
    resp = """
    impl TryFrom<Response> for RouterDataV2<PaymentsPostAuthenticateData> {
        fn try_from(item: Response) -> Result<Self> { let x = item.capture_method; Ok(x) }
    }
    """
    assert check_tds01(src(resp), None, set())["pass"], "the response impl must not be flagged"
    # a clean builder passes
    ok = """
    impl TryFrom<Router<PaymentsPostAuthenticateData>> for NuveiPaymentsRequest {
        fn try_from(item: Router) -> Result<Self> { Ok(Self { cavv: item.request.cavv }) }
    }
    """
    assert check_tds01(src(ok), None, set())["pass"], check_tds01(src(ok), None, set())

    # -- TDS-04: zero-leg 3DS, where Authorize itself returns the redirect ----------------
    # a char literal holding a quote must not open a string that swallows the next fn (adyen)
    assert "fn after" in _blank_strings("let q = '\"'; fn after() {}"), "char literal opened a string"
    zl = {"applicable": True, "legs_used": [], "return_leg": "authorize_redirect_response"}
    prereq = """
    create_all_prerequisites!(connector_name: Acme, api: [
        (flow: Authorize, request_body: AcmeAuthorizeRequest<T>, response_body: AcmePaymentResponse,
         response_router_data: x,), ],);
    """
    # ilixium shape: the status comes from a free helper fn the response impl calls
    resp = """
    fn map_attempt_status(r: &AcmePaymentResponse) -> AttemptStatus {
        match r.code { Code::Pending => AttemptStatus::AuthenticationPending, _ => AttemptStatus::Charged }
    }
    impl<T: PaymentMethodDataTypes> TryFrom<ResponseRouterData<AcmePaymentResponse, Self>>
        for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
    {
        fn try_from(item: ResponseRouterData<AcmePaymentResponse, Self>) -> Result<Self, Self::Error> {
            let status = map_attempt_status(&item.response);
            let redirection_data = item.response.acs_url.map(|u| Box::new(RedirectForm::from(u)));
            Ok(Self { response: Ok(PaymentsResponseData::TransactionResponse { redirection_data, }), })
        }
    }
    """
    branch = """
    impl<T: PaymentMethodDataTypes> TryFrom<AcmeRouterData<RouterDataV2<Authorize, F, PaymentsAuthorizeData<T>, R>, T>>
        for AcmeAuthorizeRequest<T>
    {
        fn try_from(item: X) -> Result<Self, Self::Error> {
            if item.router_data.request.redirect_response.is_some() { return complete(item); }
            Ok(Self::sale(item))
        }
    }
    """
    c = check_tds04(src(prereq + resp + branch), zl)
    assert c["pass"], c
    # Authorize answers the challenge with a plain Pending: HS never sends the shopper away
    c = check_tds04(src(prereq + resp.replace("AuthenticationPending", "Pending") + branch), zl)
    assert not c["pass"] and [e["signal"] for e in c["evidence"]] == [
        "TDS-04:no_authentication_pending"], c
    # a return leg that comes back through Authorize but nothing reads redirect_response:
    # the second Authorize would re-run the initial charge
    c = check_tds04(src(prereq + resp), zl)
    assert not c["pass"] and [e["signal"] for e in c["evidence"]] == [
        "TDS-04:no_redirect_response_branch"], c
    # stripe shape: delegate via Self::try_from to a generic impl, status via From for AttemptStatus;
    # a psync return needs no redirect_response branch
    stripe = """
    impl From<StripeStatus> for common_enums::AttemptStatus {
        fn from(s: StripeStatus) -> Self { match s { S::RequiresCustomerAction => Self::AuthenticationPending, _ => Self::Charged } }
    }
    impl<F, Req> TryFrom<ResponseRouterData<PaymentIntentResponse, Self>>
        for RouterDataV2<F, PaymentFlowData, Req, PaymentsResponseData>
    {
        fn try_from(item: X) -> Result<Self, Self::Error> {
            let status = common_enums::AttemptStatus::from(item.response.status);
            Ok(Self { response: Ok(TransactionResponse { redirection_data: redirection_data.map(Box::new), }) })
        }
    }
    impl<T> TryFrom<ResponseRouterData<AcmePaymentResponse, Self>>
        for RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
    {
        fn try_from(item: X) -> Result<Self, Self::Error> { Self::try_from(ResponseRouterData { response: item.response.0 }) }
    }
    """
    c = check_tds04(src(prereq + stripe), dict(zl, return_leg="psync"))
    assert c["pass"], c
    # the Authorize response_body is an alias of the type the impl is written against (rapyd
    # `use .. as`, ppro `pub type`), the status comes from an inherent method (citigate), and a
    # generic-F impl over PaymentsAuthorizeData is the Authorize conversion (braintree)
    psync = dict(zl, return_leg="psync")
    aliased = """
    use transformers::{AcmePaymentsResponse as AcmeAuthorizeResponse};
    create_all_prerequisites!(connector_name: Acme, api: [
        (flow: Authorize, request_body: AcmeAuthorizeRequest<T>, response_body: AcmeAuthorizeResponse,
         response_router_data: x,), ],);
    impl AcmePaymentsResponse {
        fn attempt_status(&self) -> AttemptStatus {
            match self.code { Code::ThreeDs => AttemptStatus::AuthenticationPending, _ => AttemptStatus::Charged }
        }
    }
    impl<F> TryFrom<ResponseRouterData<AcmePaymentsResponse, Self>>
        for RouterDataV2<F, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>
    {
        fn try_from(item: X) -> Result<Self, Self::Error> {
            let status = item.response.attempt_status();
            Ok(Self { response: Ok(TransactionResponse { redirection_data: form.map(Box::new), }) })
        }
    }
    """
    assert check_tds04(src(aliased), psync)["pass"], check_tds04(src(aliased), psync)
    typed = aliased.replace("use transformers::{AcmePaymentsResponse as AcmeAuthorizeResponse};",
                            "pub type AcmeAuthorizeResponse = AcmePaymentsResponse;")
    assert check_tds04(src(typed), psync)["pass"], "a `pub type` alias must resolve too"
    # without the alias the impl is not found; without the method the status is not seen
    c = check_tds04(src(aliased.replace("as AcmeAuthorizeResponse", "as Unrelated")), psync)
    assert [e["signal"] for e in c["evidence"]] == ["TDS-04:no_authorize_response"], c
    c = check_tds04(src(aliased.replace("item.response.attempt_status()", "Code::x()")), psync)
    assert [e["signal"] for e in c["evidence"]] == ["TDS-04:no_authentication_pending"], c
    braintree = aliased.replace("response_body: AcmeAuthorizeResponse", "response_body: Other").replace(
        "PaymentsSyncData", "PaymentsAuthorizeData<T>")
    assert check_tds04(src(braintree), psync)["pass"], check_tds04(src(braintree), psync)
    # payhere: a locally answered Authorize is its macro's handle_response fn
    local = """
    macros::macro_connector_local_flow_implementation!(
        connector: Payhere, flow_name: Authorize, flow_request: PaymentsAuthorizeData<T>,
        handle_response: handle_authorize_response, generic_type: T,);
    fn handle_authorize_response(router_data: R) -> Result<R, E> {
        router_data.response = Ok(TransactionResponse { redirection_data: Some(Box::new(form)), });
        router_data.resource_common_data.status = AttemptStatus::AuthenticationPending;
        Ok(router_data)
    }
    """
    assert check_tds04(src(local), psync)["pass"], check_tds04(src(local), psync)

    # a non-3DS connector, or a plan with no three_ds, is still not_applicable
    assert zero_leg_check(src(prereq + resp), None)["id"] == "TDS-00"
    assert zero_leg_check(src(prereq + resp), {"three_ds": None})["id"] == "TDS-00"
    assert zero_leg_check(src(prereq + stripe), {"three_ds": dict(zl, return_leg="psync")})["id"] == "TDS-04"
    # a plan that names legs, or no return_leg, cannot be zero-leg
    c = check_tds04(src(prereq + resp + branch), {"applicable": True, "legs_used": ["Authenticate"]})
    assert {e["signal"] for e in c["evidence"]} == {
        "TDS-04:legs_used_not_empty", "TDS-04:return_leg_missing"}, c

    print("replay OK: comment stripping preserves offsets so line numbers stay true, "
          "_match_delim reports -1 on an unbalanced delimiter, declared_markers subtracts "
          "parked legs and reads a locally-answered leg, resolve is first-match-wins with the Authorize default, TDS-02 catches "
          "a dead leg / a parked return / plan disagreement, TDS-03 passes with no hook and "
          "flags a PostAuthenticate cycle, and TDS-01 flags a PostAuthenticate builder that "
          "reads capture_method while skipping the response-direction impl; TDS-04 passes a "
          "zero-leg Authorize redirect (helper-fn, inherent-method, aliased response_body, generic-F, "
          "local-handler and delegated-impl shapes), fails one that is "
          "never AuthenticationPending or whose redirect_response return has no branch, and a "
          "plan without three_ds stays TDS-00")
    return 0


if __name__ == "__main__":
    sys.exit(_replay() if sys.argv[1:2] == ["--replay"] else main())
