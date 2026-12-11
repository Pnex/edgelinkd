"""Ported specs for the runtime flows module (`flows/index.js`).

Upstream: `3rd-party/node-red/test/unit/@node-red/runtime/lib/flows/index_spec.js` (v5.0.9).
The upstream spec drives the module with stubbed storage, credentials and `Flow` objects.

Not ported, because PNeX Flow does not have the feature yet:
- the flow storage and credentials API of the module (`#setFlows` full deploy, `#load`, `#eachNode`,
  `#startFlows` "starts the loaded config", `#checkTypeInUse`, `#addFlow`): the web crate keeps the
  flows, and these specs need a test harness for it;
- the partial deploy (`updates existing flows with partial deployment - nodes` and `- flows`): a deploy
  always stops and starts all the flows;
- the wait for missing node types (`does not start if nodes missing`): an unknown type starts as the
  `unknown` node.
"""

import pytest

from tests import *


@pytest.mark.describe('flows/index')
class TestFlowsIndex:

    @pytest.mark.describe('#startFlows')
    class TestStartFlows:

        @pytest.mark.skip(reason="node types registered at run time (`type-registered`): node types are Rust and "
                                 "register at build time (D5), PNeX Flow has no loader for JavaScript node modules")
        @pytest.mark.it('starts when missing nodes registered')
        def test_starts_when_missing_nodes_registered(self):
            pass

        @pytest.mark.skip(reason="external modules of the `function` node (`libs`): they need the Node.js package "
                                 "ecosystem, out of scope on embedded hardware (D1)")
        @pytest.mark.it('does not start if external modules missing')
        def test_does_not_start_if_external_modules_missing(self):
            pass
