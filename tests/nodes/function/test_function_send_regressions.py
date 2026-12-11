"""`node.send` with values that are not messages, as upstream `sendResults` (10-function.js).

Upstream specs check this rule for returned values only. These regression tests check `node.send`.
"""

import pytest

from tests import *
from tests.nodes.function.test_function_node import _run_function_and_get_logs


@pytest.mark.asyncio
@pytest.mark.parametrize("value", ['"x"', "42", "true", "[[1]]", "new Uint8Array([1])"])
async def test_send_of_a_non_message_is_a_node_error(value):
    logs = await _run_function_and_get_logs({"type": "function", "func": f"node.send({value});"})
    errors = [log for log in logs if log["level"] == "ERROR"]
    assert [log["msg"] for log in errors] == ["function.error.non-message-returned"]


@pytest.mark.asyncio
@pytest.mark.parametrize("value", ["null", "undefined", "[null, undefined]", "[[null]]", "[0]"])
async def test_send_of_nothing_is_silent(value):
    logs = await _run_function_and_get_logs({"type": "function", "func": f"node.send({value});"})
    assert [log for log in logs if log["level"] == "ERROR"] == []
