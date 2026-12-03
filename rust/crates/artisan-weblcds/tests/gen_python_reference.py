#!/usr/bin/env python3
"""Reference payloads for artisan-weblcds, from Artisan's own updateWebLCDs.

Usage: python3 -I gen_python_reference.py <repo root> <out.json>

Canvas.updateWebLCDs (src/artisanlib/canvas.py) is taken from the source by ast and run unchanged.
Its only dependencies are the self attributes it reads (flagon, flagstart and the server's
send_msg) and the _log logger, so Qt is not needed. Each case is a set of arguments and the JSON
text the function sends. The Rust test (tests/web_lcd_reference.rs) rebuilds the same arguments
and compares the output.

Python 3 only.
"""
import ast
import json
import logging
import os
import sys
import types
from typing import Any, Final, cast  # noqa: F401 (names used by the extracted code)

ROOT, OUT = sys.argv[1], sys.argv[2]
CANVAS: Final[str] = os.path.join(ROOT, 'src', 'artisanlib', 'canvas.py')


def load_method(path: str, class_name: str, method: str) -> ast.Module:
    with open(path, encoding='utf-8') as f:
        tree = ast.parse(f.read(), filename=path)
    for node in tree.body:
        if isinstance(node, ast.ClassDef) and node.name == class_name:
            for item in node.body:
                if isinstance(item, ast.FunctionDef) and item.name == method:
                    module = ast.Module(body=[item], type_ignores=[])
                    return ast.fix_missing_locations(module)
    raise SystemExit(f'{method} not found in {class_name} of {path}')


class Server:
    """Stands in for WebLCDs: records what send_msg receives."""

    def __init__(self) -> None:
        self.sent: list[str] = []

    def send_msg(self, message: str) -> None:
        self.sent.append(message)


namespace: dict[str, Any] = {'_log': logging.getLogger('gen_python_reference')}
exec(compile(load_method(CANVAS, 'tgraphcanvas', 'updateWebLCDs'), CANVAS, 'exec'), namespace)  # noqa: S102
update_web_lcds = namespace['updateWebLCDs']


def run_case(flagon: bool, flagstart: bool, **args: Any) -> str:
    server = Server()
    canvas = types.SimpleNamespace(
        flagon=flagon,
        flagstart=flagstart,
        aw=types.SimpleNamespace(weblcds_server=server),
    )
    update_web_lcds(canvas, **args)
    assert len(server.sent) == 1, server.sent
    return server.sent[0]


# Each case: a name, the two recording flags (flagon, flagstart) and the keyword arguments.
CASES: list[dict[str, Any]] = [
    {'name': 'empty call sends an empty data object', 'flagon': False, 'flagstart': False, 'args': {}},
    {'name': 'recording reading sends bt, et and time', 'flagon': True, 'flagstart': True,
     'args': {'bt': '123.4', 'et': '150.2', 'time': '05:12'}},
    {'name': 'monitoring only drops the timer from a reading', 'flagon': True, 'flagstart': False,
     'args': {'bt': '123.4', 'et': '150.2', 'time': '05:12'}},
    {'name': 'monitoring only keeps a timer-only push', 'flagon': True, 'flagstart': False,
     'args': {'time': '00:00'}},
    {'name': 'monitoring only with only et drops the timer', 'flagon': True, 'flagstart': False,
     'args': {'et': '-.-', 'time': '01:00'}},
    {'name': 'idle reading keeps the timer (flagon false)', 'flagon': False, 'flagstart': False,
     'args': {'bt': '99.0', 'et': '98.0', 'time': '00:10'}},
    {'name': 'partial reading with only bt', 'flagon': True, 'flagstart': True,
     'args': {'bt': '  9.0'}},
    {'name': 'dashes are sent verbatim', 'flagon': True, 'flagstart': True,
     'args': {'bt': '-.-', 'et': '-.-'}},
    {'name': 'alert text only', 'flagon': False, 'flagstart': False,
     'args': {'alertText': 'Roast done'}},
    {'name': 'alert with title and timeout', 'flagon': True, 'flagstart': False,
     'args': {'alertText': 'Charge now', 'alertTitle': 'Alarm', 'alertTimeout': 10}},
    {'name': 'empty title is omitted', 'flagon': True, 'flagstart': True,
     'args': {'alertText': 'Charge now', 'alertTitle': '', 'alertTimeout': 10}},
    {'name': 'zero timeout is omitted', 'flagon': True, 'flagstart': True,
     'args': {'alertText': 'Roast done', 'alertTimeout': 0}},
    {'name': 'negative timeout is sent', 'flagon': True, 'flagstart': True,
     'args': {'alertText': 'Roast done', 'alertTimeout': -5}},
    {'name': 'empty alert text is still sent', 'flagon': True, 'flagstart': True,
     'args': {'alertText': ''}},
    {'name': 'non-ASCII alert text is escaped', 'flagon': True, 'flagstart': True,
     'args': {'alertText': 'Ambient 23°C – “ready”', 'alertTimeout': 10}},
    {'name': 'astral character uses a surrogate pair', 'flagon': True, 'flagstart': True,
     'args': {'alertText': '\U0001f525'}},
    {'name': 'alert with a monitoring reading drops the timer', 'flagon': True, 'flagstart': False,
     'args': {'bt': '150.0', 'time': '02:00', 'alertText': 'Check', 'alertTimeout': 10}},
]

cases = []
for case in CASES:
    cases.append({
        'name': case['name'],
        'flagon': case['flagon'],
        'flagstart': case['flagstart'],
        'args': case['args'],
        'expected': run_case(case['flagon'], case['flagstart'], **case['args']),
    })

with open(OUT, 'w', encoding='utf-8') as f:
    json.dump({'source': 'src/artisanlib/canvas.py tgraphcanvas.updateWebLCDs', 'cases': cases},
              f, indent=2, ensure_ascii=True)
    f.write('\n')
print(f'wrote {len(cases)} cases to {OUT}')
