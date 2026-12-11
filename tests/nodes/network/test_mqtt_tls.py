"""MQTT over TLS: `usetls` with a `tls-config` node, as `10-mqtt.js` applies `addTLSOptions`.

Upstream has no spec for a TLS connection, so these are regression tests, not ported specs.
The broker uses the certificate of the upstream HTTP request specs (X.509 v1, CN=localhost).
"""

import os

import pytest

from tests import *
from tests.resources.mqtt_broker import mqtt_broker

_SSL = os.path.join(os.path.dirname(__file__), "..", "..", "..", "3rd-party", "node-red", "test", "resources", "ssl")
_CERT = os.path.abspath(os.path.join(_SSL, "server.crt"))
_KEY = os.path.abspath(os.path.join(_SSL, "server.key"))


async def _roundtrip(broker_extra, tls_node=None):
    async with mqtt_broker(port=0, tls=(_CERT, _KEY)) as (_, port):
        tab, broker, tls = red_id("tls.tab"), red_id("tls.broker"), red_id("tls.config")
        out, incoming, collector = red_id("tls.out"), red_id("tls.in"), red_id("tls.collector")
        flows = [
            {"id": broker, "type": "mqtt-broker", "broker": "localhost", "port": port, **broker_extra},
            {"id": tab, "type": "tab"},
            {"id": out, "z": tab, "type": "mqtt out", "broker": broker, "topic": "tls/t", "wires": [[]]},
            {"id": incoming, "z": tab, "type": "mqtt in", "broker": broker, "topic": "tls/t",
             "datatype": "utf8", "wires": [[collector]]},
            {"id": collector, "z": tab, "type": "test-once"},
        ]
        if tls_node is not None:
            flows.append({"id": tls, "type": "tls-config", **tls_node})
            flows[0]["tls"] = tls
        # The sentinel goes straight to the collector: the harness waits for a first message.
        return await run_flow_for_seconds_scheduled(
            flows,
            [{"nid": out, "msg": {"payload": "secret", "topic": "tls/t"}, "delay_ms": 500},
             {"nid": collector, "msg": {"payload": "sentinel"}, "delay_ms": 1200}],
            1.5,
        )


@pytest.mark.asyncio
async def test_usetls_with_tls_config_verifies_the_broker_with_its_ca():
    msgs = await _roundtrip({"usetls": True}, {"ca": _CERT, "verifyservercert": True})
    assert [m["payload"] for m in msgs] == ["secret", "sentinel"]


@pytest.mark.asyncio
async def test_verifyservercert_refuses_an_unknown_broker_certificate():
    msgs = await _roundtrip({"usetls": True, "verifyservercert": True})
    assert [m["payload"] for m in msgs] == ["sentinel"]


@pytest.mark.asyncio
async def test_usetls_without_verifyservercert_accepts_the_certificate_as_upstream():
    msgs = await _roundtrip({"usetls": True})
    assert [m["payload"] for m in msgs] == ["secret", "sentinel"]
