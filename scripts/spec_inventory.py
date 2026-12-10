#!/usr/bin/env python3
"""Compare every Node-RED spec with the pytest suite, without scripts/specs_diff.json.

Upstream side: `mocha --dry-run` on each `test/**/*_spec.js` of the Node-RED checkout.
PNeX Flow side: the describe/context/it markers of every collected pytest item.
A spec is ported when its full title (describe path + it, whitespace normalised) exists in pytest.

    uv run python scripts/spec_inventory.py [--json out.json]

Needs `node_modules` in 3rd-party/node-red (mocha). Set PNEX_FLOW_FILE_ENCODINGS_LEGACY=1 as CI does.
"""

import argparse
import collections
import json
import os
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NR = ROOT / "3rd-party" / "node-red"


def norm(s):
    return re.sub(r"\s+", " ", s).strip()


# pytest plugin side: loaded with `-p spec_inventory`, active only when SPEC_INVENTORY_OUT is set.
def pytest_collection_modifyitems(session, config, items):
    out = os.environ.get("SPEC_INVENTORY_OUT")
    if not out:
        return
    rows = []
    for item in items:
        its = [m.args[0] for m in item.iter_markers("it") if m.args]
        if not its:
            continue
        path = [m.args[0] for name in ("describe", "context") for m in reversed(list(item.iter_markers(name))) if m.args]
        skip = [m.kwargs.get("reason", m.args[0] if m.args else "") for m in item.iter_markers("skip")]
        rows.append({"full": norm(" ".join(path + [its[0]])), "skip": skip, "node": item.nodeid})
    Path(out).write_text(json.dumps(rows))


def upstream_tests():
    mocha = NR / "node_modules" / ".bin" / "mocha"
    specs = sorted(NR.glob("test/**/*_spec.js"))

    def run(spec):
        r = subprocess.run([str(mocha), "--dry-run", "--reporter", "json", str(spec)], cwd=NR, capture_output=True,
                           text=True, timeout=120)
        try:
            return spec, json.loads(r.stdout)["tests"]
        except (json.JSONDecodeError, KeyError):
            raise SystemExit(f"mocha dry-run failed for {spec}:\n{r.stderr[-2000:]}")

    with ThreadPoolExecutor(max_workers=os.cpu_count()) as pool:
        for spec, tests in pool.map(run, specs):
            for t in tests:
                yield spec.relative_to(NR).as_posix(), norm(t["fullTitle"])


def collected_tests():
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp) / "py.json"
        env = dict(os.environ, SPEC_INVENTORY_OUT=str(out), PYTHONPATH=str(ROOT / "scripts"))
        r = subprocess.run([sys.executable, "-m", "pytest", "tests", "--collect-only", "-q", "-p", "spec_inventory",
                            "-p", "no:skip"], cwd=ROOT, env=env, capture_output=True, text=True)
        if not out.exists():
            raise SystemExit(f"pytest collection failed:\n{r.stdout[-2000:]}{r.stderr[-2000:]}")
        return json.loads(out.read_text())


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--json", help="write the per-spec report (missing titles, skip reasons) to this file")
    args = ap.parse_args()

    py = collections.defaultdict(list)
    for row in collected_tests():
        py[row["full"]].append(row)

    per = collections.OrderedDict()
    used = set()
    for spec, full in upstream_tests():
        s = per.setdefault(spec, {"total": 0, "ported": 0, "skipped": 0, "missing": [], "skips": []})
        s["total"] += 1
        rows = py.get(full)
        if not rows:
            s["missing"].append(full)
            continue
        used.add(full)
        s["ported"] += 1
        if all(r["skip"] for r in rows):
            s["skipped"] += 1
            s["skips"].append([full, rows[0]["skip"][0]])

    tot = collections.Counter()
    for spec, s in per.items():
        tot.update(total=s["total"], ported=s["ported"], skipped=s["skipped"])
        print(f'{s["ported"]:4}/{s["total"]:<4} skip={s["skipped"]:<3} {spec}')
    print(f'TOTAL {tot["ported"]}/{tot["total"]} ported, {tot["skipped"]} of them skipped')
    extra = sorted(k for k in py if k not in used)
    print(f"pytest titles without an upstream spec: {len(extra)}")
    for e in extra:
        print(f"  + {e}")
    if args.json:
        Path(args.json).write_text(json.dumps({"specs": per, "extra": extra}, indent=1))


if __name__ == "__main__":
    main()
