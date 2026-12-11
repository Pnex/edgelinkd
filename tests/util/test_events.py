"""The `@node-red/util/events` spec (`test/unit/@node-red/util/lib/events_spec.js`).

Upstream only checks that the module loads. Its PNeX Flow equivalent is the runtime event bus of
the `pnex_flow` extension, which the harness loads.
"""

import pytest

from tests import *


@pytest.mark.describe('@node-red/util/events')
class TestEvents:

    @pytest.mark.it('can be required without errors')
    def test_0001(self):
        assert pnex_flow is not None

    @pytest.mark.skip(reason="disabled upstream (it.skip): a placeholder with no test body")
    @pytest.mark.it('more tests needed')
    def test_0002(self):
        pass
