"""Protos -> rpcs, enums, messages, connector configs and payment-shaping signals.

Reuses the docs generator's descriptor set and flow keys, so stations join the probe data.
"""
import contextlib
import io
import re
import sys
from pathlib import Path

from google.protobuf.descriptor_pb2 import FieldDescriptorProto as FD

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts/generators/docs"))
import generate as docs  # noqa: E402

PROTO_DIR = "crates/types-traits/grpc-api-types/proto"

FIELD_TYPES = {FD.TYPE_BOOL: "bool", FD.TYPE_ENUM: "enum", FD.TYPE_MESSAGE: "message", FD.TYPE_STRING: "string",
               **dict.fromkeys([FD.TYPE_INT32, FD.TYPE_INT64, FD.TYPE_UINT32, FD.TYPE_UINT64, FD.TYPE_SINT32,
                                FD.TYPE_SINT64, FD.TYPE_FIXED32, FD.TYPE_FIXED64, FD.TYPE_SFIXED32,
                                FD.TYPE_SFIXED64], "int")}  # everything else is "other"

# Probe flow keys the docs generator's naming doesn't produce. Its own mappings stay untouched (docs output).
FLOW_KEY_FIXES = {
    "PaymentMethodService.Refresh": "refresh",  # field-probe keys it from FFI refresh_req_transformer
}
# Connector config fields that override URLs / endpoints; connector_configs keeps every other field.
URL_OVERRIDES = re.compile(r"(^|_)url$|base_url|endpoint_prefix")
# Optional bools that are test plumbing, not a way to pay: never a shape signal.
NON_SHAPING_FLAGS = {"test_mode"}

SIGNAL_ENUMS = ["CaptureMethod", "AuthenticationType", "FutureUsage", "PaymentChannel", "MitCategory",
                "PaymentExperience"]
# Stations whose requests carry the flags and enum fields, in lookup order: the first carrier wins.
SIGNAL_STATIONS = ["PaymentService.Authorize", "PaymentService.SetupRecurring", "RecurringPaymentService.Charge",
                   "PaymentService.Capture"]
SIGNAL_RPCS = ["PaymentService.TokenAuthorize", "PaymentService.TokenSetupRecurring",
               "PaymentService.ProxyAuthorize", "PaymentService.ProxySetupRecurring"]


def load_protos(repo: Path) -> dict:
    proto_dir = repo / PROTO_DIR
    ds = docs._build_descriptor_set(proto_dir, sorted(p.name for p in proto_dir.glob("*.proto")))
    with contextlib.redirect_stderr(io.StringIO()):  # its "auto-derived flow keys" note is for docs maintainers
        meta = {m["service_rpc"]: m for m in docs._extract_flow_metadata(ds)}
    out = {"rpcs": [], "enums": {}, "enum_src": {}, "messages": {}, "message_src": {}, "connector_configs": {}}
    for f in ds.file:
        file = f"{PROTO_DIR}/{f.name}"
        loc = {tuple(x.path): x for x in f.source_code_info.location}

        def src(*path):
            return {"file": file, "line": loc[path].span[0] + 1}

        if f.name == "services.proto":
            for si, svc in enumerate(f.service):
                for mi, rpc in enumerate(svc.method):
                    rid = f"{svc.name}.{rpc.name}"
                    m = meta.get(rid, {})
                    out["rpcs"].append({
                        "id": rid, "service": svc.name, "rpc": rpc.name,
                        "flow_key": FLOW_KEY_FIXES.get(rid, m.get("flow_key")),
                        "request": rpc.input_type.split(".")[-1], "response": rpc.output_type.split(".")[-1],
                        "description": m.get("description", ""), "src": src(6, si, 2, mi)})
        for ei, enum in enumerate(f.enum_type):
            out["enum_src"][enum.name] = src(5, ei)
            out["enums"][enum.name] = [{"name": v.name, "line": src(5, ei, 2, vi)["line"]}
                                       for vi, v in enumerate(enum.value) if not v.name.endswith("_UNSPECIFIED")]
        for mi, msg in enumerate(f.message_type):
            out["message_src"][msg.name] = src(4, mi)
            out["messages"][msg.name] = [_field(fd, loc[(4, mi, 2, fi)]) for fi, fd in enumerate(msg.field)]
    for variant in out["messages"]["ConnectorSpecificConfig"]:
        cfg = variant["type_name"]
        out["connector_configs"][cfg.removesuffix("Config")] = [
            x["name"] for x in out["messages"][cfg] if not URL_OVERRIDES.search(x["name"])]
    return out


def _field(fd, where) -> dict:
    kind = FIELD_TYPES.get(fd.type, "other")
    return {"name": fd.name, "type": kind,
            "type_name": fd.type_name.split(".")[-1] if kind in ("enum", "message") else None,
            "optional": fd.proto3_optional,
            "comment": " ".join((where.trailing_comments or where.leading_comments).split()),
            "line": where.span[0] + 1}


def shape_signals(protos: dict) -> list[dict]:
    rpcs = {r["id"]: r for r in protos["rpcs"]}
    carried = [(sid, f) for sid in SIGNAL_STATIONS for f in protos["messages"][rpcs[sid]["request"]]]
    signals = []
    for enum in SIGNAL_ENUMS:
        sid, field = next(((sid, f["name"]) for sid, f in carried if f["type_name"] == enum), (None, None))
        file = protos["enum_src"][enum]["file"]
        signals += [{"id": f"enum:{enum}.{v['name']}", "label": f"{enum}.{v['name']}", "kind": "enum",
                     "field": field, "value": v["name"], "station": sid, "src": {"file": file, "line": v["line"]}}
                    for v in protos["enums"][enum]]
    seen = set(NON_SHAPING_FLAGS)  # skip these; emit every other flag once, at its first carrier
    for sid, f in carried:
        if f["type"] == "bool" and f["optional"] and f["name"] not in seen:
            seen.add(f["name"])
            signals.append({"id": f"flag:{f['name']}", "label": f["name"], "kind": "flag", "field": f["name"],
                            "value": True, "station": sid,
                            "src": {"file": protos["message_src"][rpcs[sid]["request"]]["file"], "line": f["line"]}})
    signals += [{"id": f"rpc:{rid}", "label": rpcs[rid]["rpc"], "kind": "rpc", "field": None, "value": None,
                 "station": rid, "src": rpcs[rid]["src"]} for rid in SIGNAL_RPCS]
    return signals
