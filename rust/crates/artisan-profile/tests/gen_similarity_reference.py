#!/usr/bin/env python3
"""Reference results for artisan-profile's curve_similarity, from Artisan's own code.

Usage: python3 -I gen_similarity_reference.py <repo root> <out.json>

ApplicationWindow.curveSimilarity is taken from main.py by ast and run unchanged on a stub
`self`. The roast is src/test/data/profile1.alog. The background is a copy of it changed by each
case (time shift, temperature offset and wave, -1 dropouts, a cut, its DROP index); the roast
can get dropouts and another DROP index too. The Rust test (tests/similarity_reference.rs) makes
the same changes. Python 3 with numpy.
"""
import ast
import json
import math
import os
import sys
import types

import numpy

ROOT, OUT = sys.argv[1], sys.argv[2]
MAIN = os.path.join(ROOT, 'src', 'artisanlib', 'main.py')
PROFILE = os.path.join(ROOT, 'src', 'test', 'data', 'profile1.alog')


def extract(path, cls, name):
    tree = ast.parse(open(path, encoding='utf-8').read())
    for node in tree.body:
        if isinstance(node, ast.ClassDef) and node.name == cls:
            for item in node.body:
                if isinstance(item, ast.FunctionDef) and item.name == name:
                    item.decorator_list = []
                    item.returns = None
                    return ast.unparse(item)
    raise SystemExit(f'{cls}.{name} not found')


class _Log:
    def exception(self, *a, **k):
        print('LOGGED EXCEPTION', a, file=sys.stderr)


class QApplication:
    @staticmethod
    def translate(_c, text, *a, **k):
        return text


ns = {'numpy': numpy, 'sys': sys, '_log': _Log(), 'QApplication': QApplication}
exec(extract(MAIN, 'ApplicationWindow', 'curveSimilarity'), ns)
curveSimilarity = ns['curveSimilarity']

profile = ast.literal_eval(open(PROFILE, encoding='utf-8').read())
TIMEX = [float(x) for x in profile['timex']]
TEMP1 = [float(x) for x in profile['temp1']]
TEMP2 = [float(x) for x in profile['temp2']]
TI = list(profile['timeindex'])
DROP = TI[6]


def wave(i, offset, amp):
    return offset + amp * math.sin(i * 0.1)


def build(case):
    bt_limit = case.get('bt_limit', 150.0)
    drop = case.get('drop', DROP)
    drop_b = case.get('drop_b', DROP)
    t1 = TEMP1[:]
    t2 = TEMP2[:]
    for i in case.get('fg_dropouts', []):
        t1[i] = -1.0
        t2[i] = -1.0
    shift = case.get('shift', 0.0)
    off = case.get('offset', 0.0)
    amp = case.get('amp', 0.0)
    tb = [t + shift for t in TIMEX]
    t1b = [v + wave(i, off, amp) for i, v in enumerate(TEMP1)]
    t2b = [v + wave(i, -off, amp * 0.5) for i, v in enumerate(TEMP2)]
    for i in case.get('bg_dropouts', []):
        t1b[i] = -1.0
        t2b[i] = -1.0
    if 'cut' in case:
        a, b = case['cut']
        tb, t1b, t2b = tb[a:b], t1b[a:b], t2b[a:b]
    qmc = types.SimpleNamespace(
        backgroundprofile=object(),
        timeindex=[TI[0], 0, 0, 0, 0, 0, drop, 0],
        timeindexB=[0, 0, 0, 0, 0, 0, drop_b, 0],
        temp1=t1, temp2=t2, timex=TIMEX[:],
        temp1B=t1b, temp2B=t2b, timeB=tb,
        phases=[150, bt_limit, 200, 230],
        adderror=lambda *a, **k: print('ADDERROR', a, file=sys.stderr),
    )
    return types.SimpleNamespace(qmc=qmc)


def num(v):
    if v is None:
        return None
    if v is numpy.ma.masked:
        return 'masked'
    return float(v)


CASES = [
    {'name': 'same'},
    {'name': 'offset', 'offset': 3.0},
    {'name': 'wave', 'offset': 1.5, 'amp': 4.0},
    {'name': 'shift_late', 'shift': 37.5, 'offset': 2.0, 'amp': 1.0},
    {'name': 'shift_early', 'shift': -61.25, 'amp': 2.0},
    {'name': 'other_drop_b', 'drop_b': DROP - 40, 'amp': 3.0},
    {'name': 'bt_limit_low', 'bt_limit': 100.0, 'amp': 2.5},
    {'name': 'bt_limit_high', 'bt_limit': 300.0, 'amp': 2.5},
    {'name': 'bt_limit_exact', 'bt_limit': TEMP2[DROP - 120], 'amp': 1.0},
    {'name': 'fg_dropouts', 'fg_dropouts': [DROP - 3, DROP - 50, DROP - 51, DROP - 200], 'amp': 2.0},
    {'name': 'bg_dropouts', 'bg_dropouts': [DROP - 2, DROP - 70, DROP - 300, 0, 1], 'offset': 1.0},
    {'name': 'bg_cut', 'cut': [DROP - 250, DROP + 5], 'drop_b': 250, 'amp': 2.0},
    {'name': 'bg_cut_short', 'cut': [DROP - 30, DROP + 1], 'drop_b': 25, 'offset': -2.0},
    {'name': 'early_drop', 'drop': 900, 'drop_b': 950, 'amp': 1.0},
    {'name': 'drop_one', 'drop': 1},
    {'name': 'drop_at_min', 'drop': 836},
    {'name': 'drop_b_out_of_range', 'drop_b': len(TIMEX) + 3},
    {'name': 'drop_unset', 'drop': 0},
]

out = {'drop': DROP, 'cases': []}
for case in CASES:
    et, bt = curveSimilarity(build(case))
    out['cases'].append({**case, 'expect': {'et': num(et), 'bt': num(bt)}})

with open(OUT, 'w', encoding='utf-8') as f:
    json.dump(out, f, indent=1)
print(json.dumps([(c['name'], c['expect']) for c in out['cases']]))
