"""Ported specs for the editor websocket (`editor/comms.js`).

Upstream: `3rd-party/node-red/test/unit/@node-red/editor-api/lib/editor/comms_spec.js` (v5.0.9).
The upstream spec sends messages with a stubbed `runtime.comms`. Here a websocket client talks to
the real `/comms` of the server, and the runtime publishes real messages: an inject node, started
with `POST /inject/:id`, sends a message to a debug node, and the debug node publishes it on the
`debug` topic.
"""

import json
import threading
import time

import pytest
from websockets.sync.client import connect

from tests.editor_api import RedServer

pytestmark = pytest.mark.timeout(60)

FLOWS = [
    {"id": "f1", "type": "tab", "label": "Flow 1"},
    {"id": "i1", "type": "inject", "z": "f1", "props": [{"p": "payload"}], "payload": "foo", "payloadType": "str",
     "repeat": "", "crontab": "", "once": False, "topic": "", "x": 10, "y": 10, "wires": [["d1"]]},
    {"id": "d1", "type": "debug", "z": "f1", "active": True, "tosidebar": True, "console": False,
     "tostatus": False, "complete": "payload", "targetType": "msg", "x": 20, "y": 10, "wires": []},
]


def _inject(server):
    assert server.post('/inject/i1').status == 200


def _recv(ws, timeout=3):
    return ws.recv(timeout=timeout)


def _recv_topic(ws, topic, timeout=3):
    """The next message of `topic`, after the ones of other topics (heartbeats, retained)."""
    deadline = time.monotonic() + timeout
    while True:
        text = ws.recv(timeout=max(0.01, deadline - time.monotonic()))
        batch = json.loads(text)
        if isinstance(batch, list) and batch and batch[0]['topic'] == topic:
            return text, batch


def _check_debug(text, batch):
    assert len(batch) == 1
    assert batch[0]['topic'] == 'debug'
    assert batch[0]['data']['msg'] == 'foo'
    assert text.startswith('[{"topic":"debug","data":{')


@pytest.fixture(scope='module')
def server(tmp_path_factory):
    with RedServer(tmp_path_factory.mktemp('comms'), flows=FLOWS) as srv:
        yield srv


def _accepts_connections(tmp_path, root, url_path):
    with RedServer(tmp_path, settings={"httpAdminRoot": root}) as server:
        with connect(server.ws_url(url_path), open_timeout=3) as ws:
            ws.send('{"auth":"x"}')
            assert _recv(ws) == '{"auth":"ok"}'


@pytest.mark.describe('api/editor/comms')
class TestEditorComms:

    @pytest.mark.describe('with default keepalive')
    class TestDefaultKeepalive:

        @pytest.mark.it('accepts connection')
        def test_accepts_connection(self, server):
            with connect(server.ws_url(), open_timeout=3) as ws:
                # No message comes before the client asks for one.
                with pytest.raises(TimeoutError):
                    ws.recv(timeout=0.3)

        @pytest.mark.it('publishes message after subscription')
        def test_publishes_message_after_subscription(self, server):
            with connect(server.ws_url(), open_timeout=3) as ws:
                ws.send('{"subscribe":"debug"}')
                time.sleep(0.1)
                _inject(server)
                _check_debug(*_recv_topic(ws, 'debug'))

        @pytest.mark.it('malformed messages are ignored')
        def test_malformed_messages_are_ignored(self, server):
            with connect(server.ws_url(), open_timeout=3) as ws:
                ws.send('not json')
                ws.send('[]')
                ws.send('{"subscribe":"debug"}')
                time.sleep(0.1)
                _inject(server)
                _check_debug(*_recv_topic(ws, 'debug'))

        @pytest.mark.it('acknowledges an auth packet when adminAuth is not set')
        def test_acknowledges_an_auth_packet(self, server):
            # The editor can still hold a token from when adminAuth was enabled
            with connect(server.ws_url(), open_timeout=3) as ws:
                ws.send('{"auth":"x"}')
                assert _recv(ws) == '{"auth":"ok"}'
                ws.send('{"subscribe":"debug"}')
                time.sleep(0.1)
                _inject(server)
                _check_debug(*_recv_topic(ws, 'debug'))

    @pytest.mark.describe('disabled editor')
    class TestDisabledEditor:

        @pytest.mark.it('rejects websocket connections')
        def test_rejects_websocket_connections(self, tmp_path):
            with RedServer(tmp_path, settings={"disableEditor": True}) as server:
                with pytest.raises(Exception):
                    connect(server.ws_url(), open_timeout=3).close()

    @pytest.mark.describe('non-default httpAdminRoot set: /adminPath')
    class TestAdminPath:

        @pytest.mark.it('accepts connections')
        def test_accepts_connections(self, tmp_path):
            _accepts_connections(tmp_path, '/adminPath', '/adminPath/comms')

    @pytest.mark.describe('non-default httpAdminRoot set: /adminPath/')
    class TestAdminPathSlash:

        @pytest.mark.it('accepts connections')
        def test_accepts_connections(self, tmp_path):
            _accepts_connections(tmp_path, '/adminPath/', '/adminPath/comms')

    @pytest.mark.describe('non-default httpAdminRoot set: adminPath')
    class TestAdminPathNoSlash:

        @pytest.mark.it('accepts connections')
        def test_accepts_connections(self, tmp_path):
            _accepts_connections(tmp_path, 'adminPath', '/adminPath/comms')

    @pytest.mark.describe('keep alives')
    class TestKeepAlives:

        @pytest.fixture(scope='class')
        def keepalive(self, tmp_path_factory):
            with RedServer(tmp_path_factory.mktemp('keepalive'), settings={"webSocketKeepAliveTime": 100},
                           flows=FLOWS) as srv:
                yield srv

        @pytest.mark.it('are sent')
        def test_are_sent(self, keepalive):
            with connect(keepalive.ws_url(), open_timeout=3) as ws:
                for _ in range(3):
                    msg = json.loads(_recv(ws))[0]
                    assert msg['topic'] == 'hb'
                    assert isinstance(msg['data'], (int, float))

        @pytest.mark.it('are not sent if other messages are sent')
        def test_are_not_sent_if_other_messages_are_sent(self, keepalive):
            with connect(keepalive.ws_url(), open_timeout=3) as ws:
                ws.send('{"subscribe":"debug"}')
                stop = threading.Event()

                def inject_every_50ms():
                    while not stop.wait(0.05):
                        _inject(keepalive)

                thread = threading.Thread(target=inject_every_50ms)
                thread.start()
                try:
                    count = 0
                    heartbeats = 0
                    while count < 5:
                        msg = json.loads(_recv(ws))[0]
                        # It is possible a heartbeat message may arrive - so ignore them
                        if msg['topic'] == 'hb':
                            heartbeats += 1
                            continue
                        assert msg['topic'] == 'debug'
                        assert msg['data']['msg'] == 'foo'
                        count += 1
                    assert heartbeats <= 1
                finally:
                    stop.set()
                    thread.join()
