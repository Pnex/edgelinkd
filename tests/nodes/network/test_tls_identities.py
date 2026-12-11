"""TLS client identities with a passphrase: `tls-config` with a PKCS#12 file or an encrypted key.

Upstream has no spec for them (its `pfx` spec sets no `certType`, so the file is not used).
These are regression tests, not ported specs. The fixtures are in `tests/resources/tls`.
"""

import asyncio
import os
import ssl

import pytest

from tests import *

_TLS = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", "resources", "tls"))
_SSL = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", "..", "3rd-party", "node-red", "test",
                                    "resources", "ssl"))


async def _client_cert_server():
    """An HTTPS server that requires a client certificate signed by the test CA."""
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(os.path.join(_SSL, "server.crt"), os.path.join(_SSL, "server.key"))
    context.load_verify_locations(os.path.join(_TLS, "ca.crt"))
    context.verify_mode = ssl.CERT_REQUIRED

    async def handle(reader, writer):
        try:
            await reader.readuntil(b"\r\n\r\n")
            cn = dict(x[0] for x in writer.get_extra_info("peercert")["subject"])["commonName"]
            body = f"hello {cn}".encode()
            writer.write(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: %d\r\n"
                         b"Connection: close\r\n\r\n%s" % (len(body), body))
            await writer.drain()
        except (ssl.SSLError, ConnectionError, asyncio.IncompleteReadError):
            pass
        finally:
            writer.close()

    return await asyncio.start_server(handle, "127.0.0.1", 0, ssl=context)


async def _request(tls_node):
    server = await _client_cert_server()
    port = server.sockets[0].getsockname()[1]
    try:
        flows = [
            {"id": "0", "type": "tab"},
            {"id": "1", "z": "0", "type": "http request", "method": "GET", "ret": "txt",
             "url": f"https://localhost:{port}/", "tls": "3", "wires": [["2"]]},
            {"id": "2", "z": "0", "type": "test-once"},
            {"id": "3", "type": "tls-config", "verifyservercert": False, **tls_node},
        ]
        return (await run_flow_with_msgs_ntimes(flows, [{"payload": "foo"}], 1))[0]
    finally:
        server.close()
        await server.wait_closed()


@pytest.mark.asyncio
async def test_pfx_with_a_passphrase_is_the_client_identity():
    msg = await _request({"certType": "pfx", "p12": os.path.join(_TLS, "client-secret.pfx"),
                          "credentials": {"passphrase": "secret"}})
    assert msg["statusCode"] == 200
    assert msg["payload"] == "hello client"


@pytest.mark.asyncio
@pytest.mark.parametrize("key", ["client-pkcs8-secret.key", "client-legacy-secret.key"])
async def test_encrypted_key_with_its_passphrase_is_the_client_identity(key):
    msg = await _request({"cert": os.path.join(_TLS, "client.crt"), "key": os.path.join(_TLS, key),
                          "credentials": {"passphrase": "secret"}})
    assert msg["statusCode"] == 200
    assert msg["payload"] == "hello client"


@pytest.mark.asyncio
async def test_pfx_with_a_wrong_passphrase_fails_the_request():
    msg = await _request({"certType": "pfx", "p12": os.path.join(_TLS, "client-secret.pfx"),
                          "credentials": {"passphrase": "wrong"}})
    assert "mac verify failure" in msg["payload"]
