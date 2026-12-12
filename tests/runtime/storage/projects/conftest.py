import json
import os
import sys
import textwrap

import pytest


@pytest.fixture
def fake_program(tmp_path):
    """A program that records its arguments and its working directory in `calls.jsonl`, then
    prints the next output of `outputs` (a test double of `git` or `ssh-keygen`)."""

    def make(outputs=('',), name='fake'):
        state = tmp_path / f'{name}-state'
        state.mkdir()
        (state / 'outputs.json').write_text(json.dumps(list(outputs)))
        script = tmp_path / name
        script.write_text(textwrap.dedent(f'''\
            #!{sys.executable}
            import json, os, sys
            state = {str(state)!r}
            with open(os.path.join(state, 'calls.jsonl'), 'a') as f:
                f.write(json.dumps({{"args": sys.argv[1:], "cwd": os.getcwd()}}) + "\\n")
            outputs = json.load(open(os.path.join(state, 'outputs.json')))
            calls = sum(1 for _ in open(os.path.join(state, 'calls.jsonl')))
            sys.stdout.write(outputs[min(calls, len(outputs)) - 1])
            '''))
        script.chmod(0o755)

        def calls():
            path = state / 'calls.jsonl'
            return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []

        return str(script), calls

    return make
