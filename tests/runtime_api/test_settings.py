"""Ported specs for the settings part of the runtime API (`api/settings.js`).

Upstream: `3rd-party/node-red/test/unit/@node-red/runtime/lib/api/settings_spec.js` (v5.0.9).
The upstream spec gives `getRuntimeSettings` and the user settings functions stubbed runtime
parts. Here the real server answers `GET /settings`, `GET` and `POST /settings/user`, with the
`[web]` table as the settings file, `.config.users.json` as the stored user settings and the users
of `adminAuth` as the users of the requests. The node settings of the spec (`testNodeSetting`)
are the ones that the core nodes register: `functionExternalModules`, `functionTimeout` and
`tlsConfigDisableLocalFiles`.
"""

import json
import re

import pytest

from tests.editor_api import PASSWORD_HASH, RedServer, bearer, credentials, login

pytestmark = pytest.mark.timeout(60)

SETTINGS = {"foo": 123, "httpNodeRoot": "testHttpNodeRoot", "paletteCategories": ["red", "blue", "green"]}
NICK = {"username": "nick", "password": PASSWORD_HASH, "permissions": "*", "image": "http://example.com",
        "private": "secret"}
USERS = {"_": {"abc": 123}, "nick": {"abc": 456}}


def _users_file(users=USERS):
    return {'.config.users.json': json.dumps(users)}


def _stored(server):
    return json.loads((server.user_dir / '.config.users.json').read_text())


def _token(server, username='nick'):
    res = login(server, username)
    assert res.status == 200, res.text
    return res.json()['access_token']


@pytest.mark.describe('runtime-api/settings')
class TestRuntimeApiSettings:

    @pytest.mark.describe('getRuntimeSettings')
    class TestGetRuntimeSettings:

        @pytest.mark.it('gets the runtime settings')
        def test_gets_the_runtime_settings(self, tmp_path):
            with RedServer(tmp_path, settings=SETTINGS) as server:
                result = server.get('/settings').json()
            assert result['httpNodeRoot'] == '/testHttpNodeRoot/'
            assert re.match(r'^\d+\.\d+\.\d+', result['version'])
            assert result['paletteCategories'] == ["red", "blue", "green"]
            assert [lib['id'] for lib in result['libraries']] == ['local', 'examples']
            # The settings that the nodes register (`exportNodeSettings`).
            assert result['functionExternalModules'] is False
            assert result['functionTimeout'] == 0
            assert result['tlsConfigDisableLocalFiles'] is False
            assert 'debugMaxLength' not in result
            assert 'foo' not in result
            assert result['flowEncryptionType'] == 'system'
            assert 'user' not in result
            assert result['externalModules'] == {"palette": {"allowInstall": False, "allowUpload": False}}

        @pytest.mark.it('gets the filtered user settings')
        def test_gets_the_filtered_user_settings(self, tmp_path):
            with RedServer(tmp_path, settings={**SETTINGS, "adminAuth": credentials(NICK)}) as server:
                result = server.get('/settings', bearer(_token(server))).json()
            assert result['user']['username'] == 'nick'
            assert result['user']['permissions'] == '*'
            assert result['user']['image'] == 'http://example.com'
            assert 'private' not in result['user']

        @pytest.mark.it('gets the filtered settings when editor disabled ')
        def test_gets_the_filtered_settings_when_editor_disabled(self, tmp_path):
            settings = {**SETTINGS, "disableEditor": True, "adminAuth": credentials(NICK)}
            with RedServer(tmp_path, settings=settings) as server:
                result = server.get('/settings', bearer(_token(server))).json()
            assert result['user']['username'] == 'nick'
            assert result['user']['permissions'] == '*'
            assert result['user']['image'] == 'http://example.com'
            assert 'private' not in result['user']
            # Filtered out when disableEditor is true
            for name in ('paletteCategories', 'functionTimeout', 'foo', 'flowEncryptionType', 'project', 'git'):
                assert name not in result

    @pytest.mark.describe('getUserSettings')
    class TestGetUserSettings:

        @pytest.mark.it('returns default user settings')
        def test_returns_default_user_settings(self, tmp_path):
            with RedServer(tmp_path, files=_users_file()) as server:
                assert server.get('/settings/user').json() == {"abc": 123}

        @pytest.mark.it('returns default user settings for anonymous')
        def test_returns_default_user_settings_for_anonymous(self, tmp_path):
            auth = credentials(NICK, default={"permissions": "*"})
            with RedServer(tmp_path, settings={"adminAuth": auth}, files=_users_file()) as server:
                assert server.get('/settings/user').json() == {"abc": 123}

        @pytest.mark.it('returns user settings')
        def test_returns_user_settings(self, tmp_path):
            with RedServer(tmp_path, settings={"adminAuth": credentials(NICK)}, files=_users_file()) as server:
                assert server.get('/settings/user', bearer(_token(server))).json() == {"abc": 456}

    @pytest.mark.describe('updateUserSettings')
    class TestUpdateUserSettings:

        @pytest.mark.it('sets default user settings')
        def test_sets_default_user_settings(self, tmp_path):
            with RedServer(tmp_path, files=_users_file()) as server:
                assert server.post('/settings/user', {"abc": 789}).status == 204
                assert _stored(server)['_']['abc'] == 789

        @pytest.mark.it('merges user settings')
        def test_merges_user_settings(self, tmp_path):
            with RedServer(tmp_path, files=_users_file()) as server:
                assert server.post('/settings/user', {"def": 789}).status == 204
                assert _stored(server)['_'] == {"abc": 123, "def": 789}

        @pytest.mark.it('sets default user settings for anonymous user')
        def test_sets_default_user_settings_for_anonymous_user(self, tmp_path):
            auth = credentials(NICK, default={"permissions": "*"})
            with RedServer(tmp_path, settings={"adminAuth": auth}, files=_users_file()) as server:
                assert server.post('/settings/user', {"def": 789}).status == 204
                assert _stored(server)['_'] == {"abc": 123, "def": 789}

        @pytest.mark.it('sets named user settings')
        def test_sets_named_user_settings(self, tmp_path):
            with RedServer(tmp_path, settings={"adminAuth": credentials(NICK)}, files=_users_file()) as server:
                assert server.post('/settings/user', {"def": 789}, bearer(_token(server))).status == 204
                assert _stored(server)['nick'] == {"abc": 456, "def": 789}
                assert _stored(server)['_'] == {"abc": 123}

        @pytest.mark.it('rejects with suitable error')
        def test_rejects_with_suitable_error(self, tmp_path):
            with RedServer(tmp_path, files=_users_file()) as server:
                # The storage cannot write the file: its temporary file is a directory.
                (server.user_dir / '.config.users.json.$$$').mkdir()
                res = server.post('/settings/user', {"def": 789})
                assert res.status == 400
                assert _stored(server) == USERS

        @pytest.mark.it('rejects with suitable error - thrown')
        def test_rejects_with_suitable_error_thrown(self, tmp_path):
            # The global settings cannot be read: the settings are not available.
            files = {**_users_file(), '.config.runtime.json': '[ not json'}
            with RedServer(tmp_path, files=files) as server:
                res = server.post('/settings/user', {"def": 789})
                assert res.status == 400
                assert res.json()['message'] == 'Settings not available'
                assert _stored(server) == USERS
