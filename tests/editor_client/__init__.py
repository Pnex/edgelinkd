"""The editor client specs (`test/unit/@node-red/editor-client`).

PNeX Flow serves the upstream editor client unchanged: `red/red.js` is the concatenation of the
upstream `src/js` files. Upstream runs these specs with mocha in Node.js, on the `src/js` modules.
Here each pytest test checks that the module is in the `red/red.js` that the server serves, then
runs the upstream spec with the mocha of `3rd-party/node-red` (`task setup`) and reads the result
of its `it()`. The editor client is browser code, so Node.js is the test host, as upstream.
"""

import functools
import json
import subprocess

from tests.editor_api import REPO_ROOT

NODE_RED = REPO_ROOT / '3rd-party' / 'node-red'
SRC = NODE_RED / 'packages' / 'node_modules' / '@node-red' / 'editor-client' / 'src' / 'js'
SERVED = REPO_ROOT / 'target' / 'ui_static' / 'red' / 'red.js'


@functools.cache
def _mocha(spec: str) -> dict[str, dict]:
    mocha = NODE_RED / 'node_modules' / '.bin' / 'mocha'
    assert mocha.exists(), "mocha is missing: run `task setup` (npm install in 3rd-party/node-red)"
    run = subprocess.run([str(mocha), '--reporter', 'json', spec], cwd=NODE_RED, capture_output=True, text=True,
                         timeout=60)
    report = json.loads(run.stdout)
    return {t['fullTitle']: t['err'] for t in report['tests']}


def run_upstream_it(request, spec: str, module: str):
    """Run the `it()` of the current pytest test from the upstream `spec`, which loads `module`."""
    assert (SRC / module).read_text() in SERVED.read_text(), f"{module} is not in the served red/red.js"
    describes = [m.args[0] for m in reversed(list(request.node.iter_markers('describe')))]
    title = ' '.join(describes + [request.node.get_closest_marker('it').args[0]])
    results = _mocha(spec)
    assert title in results, f"no upstream test '{title}' in {spec}"
    assert results[title] == {}, results[title]
