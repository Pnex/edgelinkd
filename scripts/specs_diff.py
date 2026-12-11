#!/bin/python3

import re
import argparse
import ast
import difflib
import os
import json
import shutil
import subprocess
import sys
import tempfile
import platform
from pathlib import Path
from datetime import datetime, timezone

from colorama import init as colorama_init
from colorama import Fore
from colorama import Style


_SCRIPT_PATH = os.path.abspath(__file__)
_SCRIPT_DIR = os.path.dirname(_SCRIPT_PATH)
TESTS_DIR = os.path.join(_SCRIPT_DIR, '..', "tests")

JS_IT_PATTERN = re.compile(r"""^\s*it\s*\(\s*(['"].*?['"]+)\s*,\s*""")
PY_IT_PATTERN = re.compile(r"""\@.*it\s*\(\s*(['"].*?['"]+)\s*\)\s*""")

# The markers below are Unicode; a console with a legacy code page (GBK, cp1252, ...) cannot
# encode them and would abort the run half way through. Fall back to ASCII when that happens.
try:
    '✓×'.encode(sys.stdout.encoding or 'utf-8')
    CHECK, CROSS = '✓', '×'
except (UnicodeEncodeError, LookupError):
    CHECK, CROSS = 'ok', 'x'


def load_json(json_path):
    with open(json_path, 'r', encoding='utf-8') as fp:
        return json.load(fp)


def extract_it_strings_js(red_dir, file_path) -> list[str]:
    specs = []
    # `mocha` is invoked from inside the Node-RED checkout, so resolve both paths first: a
    # relative checkout path (as documented in CLAUDE.md) would otherwise be looked up relative
    # to the checkout itself and match no test file at all.
    red_dir = os.path.abspath(red_dir)
    file_path = os.path.abspath(file_path)
    # Use delete=False to avoid permission issues on Windows, and close the handle before the
    # subprocess runs: Windows will not let mocha open a file this process still holds.
    with tempfile.NamedTemporaryFile(mode='w+', delete=False, suffix='.json') as report_file:
        report_file_path = report_file.name
        report_file.close()

    original_cwd = os.getcwd()
    os.chdir(red_dir)
    try:
        # Pass argv directly. On Windows, ``shell=True`` with a list only executes the
        # first item (``mocha``) and drops the test path/options, leaving an empty report.
        local_mocha = os.path.join(red_dir, "node_modules", ".bin", "mocha.cmd" if platform.system() == "Windows" else "mocha")
        mocha = local_mocha if os.path.exists(local_mocha) else "mocha"
        # Specs may live in a sibling node-red-nodes submodule rather than below NR_PATH.
        # Let Node resolve their shared test dependencies from the pinned Node-RED install.
        env = os.environ.copy()
        node_path = os.path.join(red_dir, "node_modules")
        env["NODE_PATH"] = os.pathsep.join(filter(None, [node_path, env.get("NODE_PATH", "")]))
        result = subprocess.run([
            mocha,
            os.path.relpath(file_path, red_dir), "--dry-run", "--reporter=json", "--exit",
            "--reporter-options", f"output={report_file_path}"
        ], cwd=red_dir, capture_output=True, text=True, env=env)

        # Read the report after mocha finishes
        if result.returncode != 0:
            raise RuntimeError(
                f"mocha failed for {file_path} (exit {result.returncode}):\n"
                f"{result.stdout}\n{result.stderr}"
            )
        if os.path.exists(report_file_path) and os.path.getsize(report_file_path) > 0:
            report = load_json(report_file_path)
        else:
            # Older Mocha JSON reporters write to stdout and ignore the output option.
            try:
                report = json.loads(result.stdout)
            except json.JSONDecodeError as error:
                raise RuntimeError(f"mocha produced no JSON report for {file_path}") from error
        for test in report['tests']:
            specs.append(test['fullTitle'].rstrip())
    finally:
        os.chdir(original_cwd)
        # Clean up the temporary file
        try:
            if os.path.exists(report_file_path):
                os.unlink(report_file_path)
        except OSError:
            pass  # Ignore cleanup errors

    return specs


def extract_it_strings_py(file_path) -> list[dict]:
    specs = []
    skipped_tests = _skipped_test_keys(file_path)
    # Use delete=False to avoid permission issues on Windows, and close the handle before pytest
    # runs: Windows will not let it open a file this process still holds.
    with tempfile.NamedTemporaryFile(mode='w+', delete=False, suffix='.json') as report_file:
        report_file_path = report_file.name
        report_file.close()

    # Run collection in a fresh process. Calling pytest.main() repeatedly in this process is
    # unsafe: pytest and pytest-json-report retain plugin state between invocations, and this
    # script collects many files (often after the CI job has already run pytest once). That can
    # leave an empty report file even though collection failed.
    result = subprocess.run(
        [
            sys.executable,
            "-m",
            "pytest",
            "-q",
            "--co",
            "--disable-warnings",
            "-p",
            "no:skip",
            "--json-report",
            f"--json-report-file={report_file_path}",
            file_path,
        ],
        cwd=os.path.abspath(os.path.join(_SCRIPT_DIR, "..")),
        capture_output=True,
        text=True,
    )

    try:
        # Read the report after pytest finishes
        if result.returncode != 0:
            raise RuntimeError(
                f"pytest collection failed for {file_path} (exit {result.returncode}):\n"
                f"{result.stdout}\n{result.stderr}"
            )
        if os.path.exists(report_file_path) and os.path.getsize(report_file_path) > 0:
            report = load_json(report_file_path)
            for coll in report['collectors']:
                for result in coll['result']:
                    if "title" in result:
                        node_parts = result.get("nodeid", "").split("::")
                        function_name = node_parts[-1].split("[", 1)[0]
                        if len(node_parts) >= 3:
                            test_key = f"{node_parts[-2]}::{function_name}"
                        else:
                            test_key = function_name
                        specs.append({
                            "title": result['fullTitle'].rstrip(),
                            "skipped": test_key in skipped_tests,
                        })
        else:
            raise RuntimeError(
                f"pytest produced no JSON report for {file_path}:\n"
                f"{result.stdout}\n{result.stderr}"
            )
    finally:
        # Clean up the temporary file
        try:
            if os.path.exists(report_file_path):
                os.unlink(report_file_path)
        except OSError:
            pass  # Ignore cleanup errors

    return specs


def read_json() -> list[list]:
    json_path = os.path.join(_SCRIPT_DIR, 'specs_diff.json')
    with open(json_path, 'r', encoding='utf-8') as file:
        json_text = file.read()
        return json.loads(json_text)


def print_sep(text=''):
    terminal_size = shutil.get_terminal_size()
    filled_text = text.ljust(terminal_size.columns, '-')
    print(filled_text)

def print_subtitle(text=''):
    terminal_size = shutil.get_terminal_size()
    filled_text = text.ljust(terminal_size.columns, '.')
    print(filled_text)


STATUS_INFO = {
    "covered": {
        "symbol": " ",
        "label": "Covered",
        "markdown": ":white_check_mark:",
        "color": "#43a047",
    },
    "missing": {
        "symbol": "-",
        "label": "Missing from PNeX Flow",
        "markdown": ":x:",
        "color": "#e53935",
    },
    "extra": {
        "symbol": "+",
        "label": "Extra in PNeX Flow",
        "markdown": ":large_blue_circle:",
        "color": "#1e88e5",
    },
    "skipped": {
        "symbol": "~",
        "label": "Skipped",
        "markdown": ":grey_question:",
        "color": "#9e9e9e",
    },
}


def _has_skip_decorator(decorators):
    for decorator in decorators:
        target = decorator.func if isinstance(decorator, ast.Call) else decorator
        if isinstance(target, ast.Attribute) and target.attr in ("skip", "skipif"):
            return True
    return False


def _contains_runtime_skip(node):
    return any(
        isinstance(call, ast.Call)
        and isinstance(call.func, ast.Attribute)
        and isinstance(call.func.value, ast.Name)
        and call.func.value.id == "pytest"
        and call.func.attr == "skip"
        for call in ast.walk(node)
    )


def _skipped_test_keys(file_path):
    """Find test methods skipped by a marker or an explicit ``pytest.skip()`` call."""
    with open(file_path, "r", encoding="utf-8") as source:
        tree = ast.parse(source.read(), filename=file_path)
    skipped = set()
    for class_node in (node for node in tree.body if isinstance(node, ast.ClassDef)):
        class_skipped = _has_skip_decorator(class_node.decorator_list)
        for child in class_node.body:
            if isinstance(child, (ast.FunctionDef, ast.AsyncFunctionDef)) and (
                class_skipped or _has_skip_decorator(child.decorator_list) or _contains_runtime_skip(child)
            ):
                skipped.add(f"{class_node.name}::{child.name}")
    for node in tree.body:
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)) and (
            _has_skip_decorator(node.decorator_list) or _contains_runtime_skip(node)
        ):
            skipped.add(node.name)
    return skipped


def compare_specs(js_specs, py_specs):
    """Return one status record for every upstream or ported ``it()`` test.

    ``difflib.Differ`` emits ``?`` helper lines for character-level hints. Those lines are
    useful in a terminal diff, but they are not tests and made the old Markdown report lose
    information. SequenceMatcher gives us a stable, test-level comparison instead.
    """
    py_records = [
        spec if isinstance(spec, dict) else {"title": spec, "skipped": False}
        for spec in py_specs
    ]
    py_titles = [spec["title"] for spec in py_records]
    records = []
    matcher = difflib.SequenceMatcher(a=js_specs, b=py_titles, autojunk=False)
    for tag, js_start, js_end, py_start, py_end in matcher.get_opcodes():
        if tag == "equal":
            records.extend(
                {
                    "status": "skipped" if py_records[index]["skipped"] else "covered",
                    "title": title,
                }
                for index, title in zip(range(py_start, py_end), js_specs[js_start:js_end])
            )
        elif tag in ("delete", "replace"):
            records.extend({"status": "missing", "title": title} for title in js_specs[js_start:js_end])
        if tag in ("insert", "replace"):
            records.extend(
                {
                    "status": "skipped" if spec["skipped"] else "extra",
                    "title": spec["title"],
                }
                for spec in py_records[py_start:py_end]
            )
    return records


def report_totals(report):
    totals = {"covered": 0, "missing": 0, "extra": 0, "skipped": 0}
    for category in report:
        for node in category["nodes"]:
            for test in node["specs"]:
                totals[test["status"]] += 1
    totals["js"] = totals["covered"] + totals["skipped"] + totals["missing"]
    totals["python"] = totals["covered"] + totals["skipped"] + totals["extra"]
    return totals


def _markdown_escape(text):
    return text.replace("|", "\\|").replace("\n", " ")


def generate_markdown_table(rows):
    headers = ["Status", "Spec Test"]
    table = "| " + " | ".join(headers) + " |\n"
    table += "| " + " | ".join(["---"] * len(headers)) + " |\n"
    for row in rows:
        status = row["status"]
        marker = STATUS_INFO[status]["markdown"]
        title = _markdown_escape(row["title"])
        if status == "covered":
            title = f"~~{title}~~"
        elif status == "missing":
            title = f"**{title}**"
        table += f"| {marker} | {title} |\n"
    return table


def category_summary_table(report):
    """One row per category: upstream `it()` tests, covered, skipped (out of scope), missing."""
    table = "| Category | Upstream tests | Covered | Out of scope | Missing |\n| --- | ---: | ---: | ---: | ---: |\n"
    for category in report:
        totals = report_totals([category])
        table += (f"| {category['category']} | {totals['js']} | {totals['covered']} | "
                  f"{totals['skipped']} | {totals['missing']} |\n")
    return table


def write_report(markdown_path, report, totals):
    if markdown_path:
        markdown_file = Path(markdown_path)
        markdown_file.parent.mkdir(parents=True, exist_ok=True)
        with markdown_file.open("w", encoding="utf-8") as md_file:
            md_file.write("# Node-RED Spec Tests Diff\n")
            md_file.write(
                "This file is automatically generated by `scripts/specs_diff.py`. "
                "The report compares PNeX Flow's ported tests with the pinned Node-RED tests.\n\n"
            )
            md_file.write(
                f"**Coverage:** {totals['covered']} covered, {totals['skipped']} skipped, "
                f"{totals['missing']} missing, {totals['extra']} extra "
                f"({totals['covered']}/{totals['js']} upstream tests executed).\n\n"
            )
            md_file.write(category_summary_table(report) + "\n")
            first_section = True
            for category in report:
                if not first_section:
                    md_file.write("\n")
                first_section = False
                md_file.write(f"## {category['category']}\n")
                for node in category["nodes"]:
                    md_file.write(f"### {node['node']}\n")
                    md_file.write(generate_markdown_table(node["specs"]))


def _git_value(args, default=None):
    """Read repository metadata without making report generation depend on Git."""
    try:
        return subprocess.check_output(["git", *args], text=True, stderr=subprocess.DEVNULL).strip() or default
    except (OSError, subprocess.CalledProcessError):
        return default


def write_json_report(json_path, report, totals, nr_path, label=None, commit=None):
    """Write the stable, machine-readable report attached to each GitHub release."""
    path = Path(json_path)
    path.parent.mkdir(parents=True, exist_ok=True)
    package_path = Path(nr_path) / "package.json"
    node_red_version = None
    if package_path.exists():
        try:
            node_red_version = json.loads(package_path.read_text(encoding="utf-8")).get("version")
        except (OSError, json.JSONDecodeError):
            pass

    enriched = []
    for category in report:
        nodes = []
        for node in category["nodes"]:
            node_totals = {status: sum(test["status"] == status for test in node["specs"])
                           for status in STATUS_INFO}
            nodes.append({
                "node": node["node"],
                "python_spec_file": node.get("python_spec_file"),
                "node_red_spec_file": node.get("node_red_spec_file"),
                "totals": node_totals,
                "specs": node["specs"],
            })
        enriched.append({"category": category["category"], "nodes": nodes})

    payload = {
        "schema_version": 1,
        "generated_at": datetime.now(timezone.utc).isoformat().replace("+00:00", "Z"),
        "ref": label or _git_value(["branch", "--show-current"], "unknown"),
        "commit": commit or _git_value(["rev-parse", "HEAD"]),
        "node_red": {"version": node_red_version},
        "totals": {**totals, "coverage": totals["covered"] / totals["js"] if totals["js"] else 0},
        "categories": enriched,
    }
    path.write_text(json.dumps(payload, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(
        description="Compare Node-RED and PNeX Flow it() specs and optionally write a Markdown report.")
    parser.add_argument('NR_PATH', type=str,
                        help="Path to the directory of Node-RED")
    parser.add_argument('-o', "--output", type=str, default=None,
                        help="The output path to a Markdown file")
    parser.add_argument('--json-output', type=str, default=None,
                        help="Write a machine-readable JSON report to this path")
    parser.add_argument('--label', type=str, default=None,
                        help="Branch or release label to store in the JSON report")
    parser.add_argument('--commit', type=str, default=None,
                        help="Commit SHA to store in the JSON report")
    parser.add_argument('--no-fail', action='store_true',
                        help="Return success even when upstream tests are missing")
    args = parser.parse_args()

    colorama_init()

    categories = read_json()

    report = []
    for cat in categories:
        md_cat = {"category": cat["category"], "nodes": []}
        for triple in cat["nodes"]:
            md_node = {
                "node": triple[0],
                "python_spec_file": triple[1],
                "node_red_spec_file": triple[2],
                "specs": [],
            }
            py_path = os.path.join(os.path.normpath(os.path.join(TESTS_DIR, triple[1])))
            js_path = os.path.join(args.NR_PATH, triple[2])
            js_specs = extract_it_strings_js(args.NR_PATH, js_path)
            js_specs.sort()
            py_specs = extract_it_strings_py(py_path)
            py_specs.sort(key=lambda spec: spec["title"])

            md_node["specs"] = compare_specs(js_specs, py_specs)
            missing_count = sum(test["status"] == "missing" for test in md_node["specs"])
            skipped_count = sum(test["status"] == "skipped" for test in md_node["specs"])
            covered_count = len(js_specs) - missing_count - skipped_count
            if missing_count:
                node_color = Fore.RED
                node_status = CROSS
            elif skipped_count:
                node_color = Fore.YELLOW
                node_status = "~"
            else:
                node_color = Fore.GREEN
                node_status = CHECK
            if not missing_count and not skipped_count:
                print_subtitle(
                    f'''{node_color}* [{node_status}]{Style.RESET_ALL} "{triple[0]}" ({covered_count}/{len(js_specs)}) ''')
            else:
                print_subtitle(
                    f'''{node_color}* [{node_status}]{Style.RESET_ALL} "{triple[0]}" {node_color}({covered_count}/{len(js_specs)}){Style.RESET_ALL} ''')
            for test in md_node["specs"]:
                if test["status"] == "missing":
                    print(f'\t{Fore.RED}- It: {Style.RESET_ALL}{test["title"]}')
                elif test["status"] == "extra":
                    print(f'\t{Fore.BLUE}+ It: {Style.RESET_ALL}{test["title"]}')
                elif test["status"] == "skipped":
                    print(f'\t{Fore.YELLOW}~ It: {Style.RESET_ALL}{test["title"]}')
            md_cat["nodes"].append(md_node)
        report.append(md_cat)

    totals = report_totals(report)
    print_sep("")
    print("Total:")
    print(f"JS specs:\t{str(totals['js']).rjust(8)}")
    print(f"Python specs:\t{str(totals['python']).rjust(8)}")
    print(f"Covered:\t{str(totals['covered']).rjust(8)}")
    pc = "{:>{}.1%}".format(totals["covered"] / totals["js"], 8) if totals["js"] else "     n/a"
    print(f"Percent:\t{pc}")

    write_report(args.output, report, totals)
    if args.json_output:
        write_json_report(args.json_output, report, totals, args.NR_PATH, args.label, args.commit)

    if totals["missing"] and not args.no_fail:
        exit(-1)
    else:
        exit(0)
