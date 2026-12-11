"""`${NAME}` in a node configuration: upstream `mapEnvVarProperties`, applied by `createNode`.

The upstream specs (`flows/util_spec.js`) test the JavaScript function with stubs. These
regression tests check the same behaviour through a flow.
"""

import pytest

from tests import *


def _flow(change_value, tab_env=None, group_env=None):
    tab = {"id": "0", "type": "tab", "env": tab_env or []}
    change = {"id": "1", "z": "0", "type": "change", "name": "my-change",
              "rules": [{"t": "set", "p": "payload", "pt": "msg", "to": change_value, "tot": "str"}],
              "wires": [["2"]]}
    flows = [tab, change, {"id": "2", "z": "0", "type": "test-once"}]
    if group_env is not None:
        flows.append({"id": "9", "z": "0", "type": "group", "nodes": ["1"], "env": group_env})
        change["g"] = "9"
    return flows


async def _payload(flows):
    return (await run_flow_with_msgs_ntimes(flows, [{"payload": "x"}], 1))[0]["payload"]


@pytest.mark.asyncio
async def test_a_flow_env_var_replaces_the_property():
    assert await _payload(_flow("${FOO}", tab_env=[{"name": "FOO", "value": "bar", "type": "str"}])) == "bar"


@pytest.mark.asyncio
async def test_the_old_form_is_replaced_too():
    assert await _payload(_flow("$(FOO)", tab_env=[{"name": "FOO", "value": "bar", "type": "str"}])) == "bar"


@pytest.mark.asyncio
async def test_a_group_env_var_wins_over_the_flow():
    flows = _flow("${FOO}", tab_env=[{"name": "FOO", "value": "tab", "type": "str"}],
                  group_env=[{"name": "FOO", "value": "group", "type": "str"}])
    assert await _payload(flows) == "group"


@pytest.mark.asyncio
async def test_node_name_and_unknown_names():
    assert await _payload(_flow("${NR_NODE_NAME}")) == "my-change"
    assert await _payload(_flow("${NOT_SET}")) == "${NOT_SET}"


@pytest.mark.asyncio
async def test_part_of_a_string_is_not_replaced():
    assert await _payload(_flow("a ${FOO}", tab_env=[{"name": "FOO", "value": "bar", "type": "str"}])) == "a ${FOO}"
