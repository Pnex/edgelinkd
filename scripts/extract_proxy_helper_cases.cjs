// Regenerate with: node scripts/extract_proxy_helper_cases.cjs
// Runs Node-RED's proxyHelper_spec.js with a recording describe()/it(), and writes each case
// (describe path, it title, env, input, options, expected) to tests/resources/proxy_helper_cases.json.
// The spec builds its it() calls in a helper that mutates a shared env, so recording them is
// safer than a hand translation.
const fs = require('fs');
const path = require('path');
const Module = require('module');
const root = path.resolve(__dirname, '..');
const nr = path.join(root, '3rd-party/node-red');
const spec = path.join(nr, 'test/nodes/core/network/lib/proxyHelper_spec.js');

const cases = [];
const stack = [];
let pending = null;
// The spec's testProxyUrl() calls getProxyForUrl(input, options) inside it(): record its arguments.
const fakeHelper = {
    getProxyForUrl(input, options) {
        pending = { input: input === undefined ? { $undefined: true } : input, options: JSON.parse(JSON.stringify(options)) };
        return '\u0000not-computed';
    },
    parseUrl() { throw new Error('not used by the spec'); },
};
const origLoad = Module._load;
Module._load = function (request, parent, isMain) {
    if (request === 'nr-test-utils') {
        return { require: (p) => { if (p.endsWith('proxyHelper')) return fakeHelper; throw new Error(p); } };
    }
    return origLoad.apply(this, arguments);
};
global.describe = (title, fn) => { stack.push(title); fn(); stack.pop(); };
global.it = (title, fn) => {
    pending = null;
    let expected;
    const assert = require('assert');
    const orig = assert.strictEqual;
    assert.strictEqual = (exp) => { expected = exp; throw new Error('recorded'); };
    try { fn(); } catch (e) { if (e.message !== 'recorded') throw e; }
    assert.strictEqual = orig;
    if (!pending) throw new Error('no getProxyForUrl call in ' + title);
    const env = pending.options.env;
    delete pending.options.env;
    cases.push({ describe: [...stack], it: title, env, input: pending.input, options: pending.options, expected });
};
require(spec);
const out = path.join(root, 'tests/resources/proxy_helper_cases.json');
fs.writeFileSync(out, JSON.stringify({ source: 'test/nodes/core/network/lib/proxyHelper_spec.js', cases }, null, 1) + '\n');
console.log(`${cases.length} cases written to ${path.relative(root, out)}`);
