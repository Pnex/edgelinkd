"""Ported specs of `@node-red/registry` (`test/unit/@node-red/registry/lib/*_spec.js`)."""

import copy
from pathlib import Path

RESOURCES = (Path(__file__).resolve().parents[2] / '3rd-party' / 'node-red' / 'test' / 'unit' / '@node-red'
             / 'registry' / 'lib' / 'resources')


class Storage:
    """The `settings` stub of the specs: a storage that keeps what it saves, and counts the saves."""

    def __init__(self, settings=None):
        self.settings = copy.deepcopy(settings) if settings is not None else {}
        self.saved = []

    def get_settings(self):
        return copy.deepcopy(self.settings)

    def save_settings(self, settings):
        self.saved.append(copy.deepcopy(settings))
        self.settings = copy.deepcopy(settings)


def stub_settings(pnex_flow, available, initial_config):
    """Upstream `stubSettings(s, available, initialConfig)`: `(settings, storage)`."""
    settings = pnex_flow.RuntimeSettings({})
    storage = Storage({"nodes": initial_config} if initial_config is not None else {})
    if available:
        settings.load(storage)
    return settings, storage


# The reasons of the skipped specs: each one names the Node.js-bound feature.
NPM = ("installing, updating or removing a module with npm is out of scope: PNeX Flow has no Node.js and links "
       "its node modules at build time (D5), so `POST /nodes` answers `not_supported` "
       "(docs/architecture/palette.md)")
REQUIRE = ("loading a node module at run time needs the Node.js module loader (`require` of the JavaScript files "
           "of a node set): PNeX Flow node types are Rust, linked at build time (D5)")
SCAN = ("scanning directories and `node_modules` for the JavaScript files and the npm packages of nodes needs the "
        "Node.js module loader: PNeX Flow node types are Rust, linked at build time (D5)")
EXTERNAL = ("the function node `libs` (npm modules loaded with `require` or `import`) need npm and the Node.js "
            "module loader: a function node with `libs` fails with `NotSupported` "
            "\"Function node not allowed to load external modules\"")
PLUGINS = ("Node-RED plugins are Node.js modules (`RED.plugins.registerPlugin` with JavaScript definitions): "
           "PNeX Flow has no plugin loader, `GET /plugins` gives an empty list")
PLACEHOLDER = "disabled upstream (it.skip): a placeholder with no test body"
