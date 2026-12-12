"""Ported specs for the runtime flows module (`flows/index.js`).

Upstream: `3rd-party/node-red/test/unit/@node-red/runtime/lib/flows/index_spec.js` (v5.0.9).
The upstream spec drives the module with stubbed storage, credentials and `Flow` objects.

Not ported, because PNeX Flow does not have the feature yet:
- the flow storage and credentials API of the module (`#setFlows` full deploy, `#load`, `#eachNode`,
  `#startFlows` "starts the loaded config", `#checkTypeInUse`, `#addFlow`): the web crate keeps the
  flows, and these specs need a test harness for it.
"""

import pytest

from tests import *


def _id(name):
    return red_id(f"flows_index_spec:{name}")


def _test(key, z):
    return {"id": _id(key), "z": _id(z), "type": "function", "wires": [], "func": "return msg;",
            "initialize": "node.log('started');", "finalize": "node.log('stopped');"}


def _count(logs, key, text):
    return sum(1 for log in logs if log["id"] == _id(key) and log["msg"] == text)


async def _partial_deployment(deployment_type):
    original = [_test("t1-1", "t1"), {"id": _id("t1"), "type": "tab"}]
    new = [*original, _test("t1-2", "t1"), {"id": _id("t2"), "type": "tab"}, _test("t2-1", "t2")]
    take_node_logs()
    await pnex_flow.redeploy_flows(original, new, 0.1, TEST_PNEX_FLOW_CONFIG, deployment_type)
    logs = take_node_logs()
    # t1 is updated: its node keeps running, and the new node starts. t2 starts.
    assert [_count(logs, k, "started") for k in ("t1-1", "t1-2", "t2-1")] == [1, 1, 1]
    assert [_count(logs, k, "stopped") for k in ("t1-1", "t1-2", "t2-1")] == [1, 1, 1]


@pytest.mark.describe('flows/index')
class TestFlowsIndex:

    @pytest.mark.describe('#setFlows')
    class TestSetFlows:

        @pytest.mark.asyncio
        @pytest.mark.it('updates existing flows with partial deployment - nodes')
        async def test_updates_existing_flows_with_partial_deployment_nodes(self):
            await _partial_deployment("nodes")

        @pytest.mark.asyncio
        @pytest.mark.it('updates existing flows with partial deployment - flows')
        async def test_updates_existing_flows_with_partial_deployment_flows(self):
            await _partial_deployment("flows")

    @pytest.mark.describe('#startFlows')
    class TestStartFlows:

        @pytest.mark.asyncio
        @pytest.mark.it('does not start if nodes missing')
        async def test_does_not_start_if_nodes_missing(self):
            flows = [_test("t1-1", "t1"), {"id": _id("t1-2"), "z": _id("t1"), "type": "missing", "wires": []},
                     {"id": _id("t1"), "type": "tab"}]
            take_node_logs()
            await pnex_flow.redeploy_flows(flows, flows, 0.05, TEST_PNEX_FLOW_CONFIG)
            assert _count(take_node_logs(), "t1-1", "started") == 0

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
