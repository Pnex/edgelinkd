"""The server of the runtime library specs: a `local` library with entries, and example flows of a
module and of a scoped module in the static directory (`nodes/<module>/examples`)."""

import json
import os

import pytest

from tests.editor_api import RedServer

EXAMPLES = 'target/ui_static/nodes/@scope/test-module/examples'


@pytest.fixture(scope='module')
def server(tmp_path_factory):
    files = {
        'lib/flows/abc.json': json.dumps([{"id": "local-flow"}]),
        'lib/functions/abc': '// name: local function\nreturn msg;',
    }
    static = {
        'nodes/test-module/examples/abc.json': 'Example flow result',
        'nodes/@scope/test-module/examples/abc.json': 'Example scope flow result',
    }
    with RedServer(tmp_path_factory.mktemp('library'), files=files, static_files=static) as srv:
        # An example whose file cannot be read.
        os.symlink('missing-target.json', srv.cwd / EXAMPLES / 'throw.json')
        yield srv
