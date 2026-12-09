"""Prism Atlas CLI.

    python3 tools/atlas/atlas.py build [--skip-probe]   probe + model -> tools/atlas/web/public/data/
    python3 tools/atlas/atlas.py check                  invariants and golden facts over the built data
    python3 tools/atlas/atlas.py serve [--port 4317]    serve tools/atlas/web/dist on 127.0.0.1
"""
import argparse
import functools
import hashlib
import http.server
import json
import os
import subprocess
import sys
from collections import Counter
from pathlib import Path

import check
from model import build_model
from probe_data import probe_complete, run_probe

ATLAS = Path(__file__).resolve().parent
REPO = ATLAS.parents[1]
DATA, DIST = ATLAS / "web/public/data", ATLAS / "web/dist"
# HTTPS: the checkout's SSH origin can't fetch here. Best effort; freshness reads origin/main.
FETCH = ["git", "fetch", "--quiet", "https://github.com/juspay/hyperswitch-prism.git", "main:refs/remotes/origin/main"]


def _git(*args) -> bytes:
    return subprocess.run(["git", *args], cwd=REPO, capture_output=True, check=True).stdout


def probe_key() -> str:
    """HEAD, plus a hash of `git diff HEAD` when tracked files changed, so local edits get a fresh probe run.
    ponytail: untracked files don't change the key; with --skip-probe a new untracked file reuses the old run."""
    diff = _git("diff", "HEAD")
    return _git("rev-parse", "HEAD").decode().strip() + ("-" + hashlib.sha1(diff).hexdigest()[:12] if diff else "")


def fetch() -> bool:
    """Refresh origin/main, best effort. Never prompts for credentials (an SSO or VPN prompt would hang the build);
    on failure, warns with git's own reason and returns False, so the map says freshness unknown (I3)."""
    try:
        subprocess.run(FETCH, cwd=REPO, capture_output=True, check=True, timeout=60,
                       env={**os.environ, "GIT_TERMINAL_PROMPT": "0"})
        return True
    except (subprocess.SubprocessError, OSError) as e:
        why = (getattr(e, "stderr", None) or b"").decode(errors="replace").strip() or e.__class__.__name__
        print(f"warning: could not fetch origin/main ({why}); freshness unknown", file=sys.stderr)
        return False


def build(skip_probe: bool) -> None:
    fetched = fetch()
    probe_dir = ATLAS / ".cache/probe" / probe_key()
    if skip_probe and probe_complete(probe_dir):
        print(f"probe: reusing {probe_dir.relative_to(REPO)}")
    else:
        print(f"probe: running field-probe into {probe_dir.relative_to(REPO)} …", flush=True)
        probe_dir.mkdir(parents=True, exist_ok=True)
        run_probe(REPO, probe_dir)
    atlas, details = build_model(REPO, probe_dir, fetched)
    conns = DATA / "connectors"
    conns.mkdir(parents=True, exist_ok=True)
    for stale in conns.glob("*.json"):  # a connector removed from source must not linger
        stale.unlink()
    for cid, detail in details.items():
        (conns / f"{cid}.json").write_text(json.dumps(detail, separators=(",", ":")), encoding="utf-8")
    (DATA / "atlas.json").write_text(json.dumps(atlas, separators=(",", ":")), encoding="utf-8")
    summary(atlas)


def summary(a: dict) -> None:
    kinds = Counter(c["kind"] for c in a["connectors"])
    metro = sum(s["phase"] != "other" for s in a["stations"])
    b = a["build"]
    fresh = ("freshness unknown (origin/main not fetched)" if b["behind"] is None
             else f"{b['behind']} behind, {b['ahead']} ahead of origin/main")
    print(f"atlas: {b['short']} on {b['branch']}{' (dirty)' if b['dirty'] else ''}, {fresh}")
    print(f"  connectors {len(a['connectors'])} ({kinds['payment']} payment, {kinds['authenticator']} authenticator)")
    print(f"  stations {len(a['stations'])} ({metro} metro, {len(a['stations']) - metro} other)")
    print(f"  payment types {len(a['payment_types'])} named, {len(a['discovered'])} discovered")
    by_kind = {}
    for w in a["warnings"]:
        by_kind.setdefault(w["kind"], []).append(w)
    print(f"  warnings {len(a['warnings'])}")
    for kind, ws in sorted(by_kind.items()):
        print(f"    {kind} {len(ws)}")
        for w in ws[:3]:
            where = " ".join(x for x in (w["connector"], w["station"]) if x)
            print(f"      {where + ': ' if where else ''}{w['detail']}")
    print(f"wrote {(DATA / 'atlas.json').relative_to(REPO)} and {len(a['connectors'])} files in "
          f"{(DATA / 'connectors').relative_to(REPO)}/")


def serve(port: int) -> None:
    if not (DIST / "index.html").is_file():
        sys.exit(f"no {DIST.relative_to(REPO)}/index.html: run `npm --prefix tools/atlas/web run build` first")
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(DIST))
    with http.server.ThreadingHTTPServer(("127.0.0.1", port), handler) as httpd:
        print(f"Prism Atlas: http://127.0.0.1:{port}/", flush=True)
        try:
            httpd.serve_forever()
        except KeyboardInterrupt:
            pass


def main() -> int:
    p = argparse.ArgumentParser(prog="atlas.py", description="Prism Atlas: build, check and serve the payment map.")
    sub = p.add_subparsers(dest="cmd", required=True)
    sub.add_parser("build", help="run the probe and write web/public/data").add_argument(
        "--skip-probe", action="store_true", help="reuse this tree's cached probe run when there is one")
    sub.add_parser("check", help="invariants and golden facts over the built data")
    sub.add_parser("serve", help="serve web/dist on 127.0.0.1").add_argument("--port", type=int, default=4317)
    args = p.parse_args()
    if args.cmd == "build":
        build(args.skip_probe)
    elif args.cmd == "check":
        return check.main()
    else:
        serve(args.port)
    return 0


if __name__ == "__main__":
    sys.exit(main())
