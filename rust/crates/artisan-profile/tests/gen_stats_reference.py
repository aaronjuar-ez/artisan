#!/usr/bin/env python3
"""Reference results for artisan-profile's roast statistics text, from Artisan's own code.

Usage: python3 -I gen_stats_reference.py <repo root> <out.json>

Two pieces of Artisan are run unchanged, taken from the source by ast:
- tgraphcanvas.writestatistics (phase bar: DRY/MAILLARD/FINISH/COOL times, shares and rates),
  with calcStatistics, ApplicationWindow.RoR, findDryEnd and findTP.
- tgraphcanvas.statsSummary (summary text box), cut off before the drawing code. Its input
  computedProfileInformation is replaced by a dict built from the `computed` dict stored in
  profile1.alog.

Qt, matplotlib and the rest of the app are replaced by small stubs. The stub Axes records every
text() call, so the output lists the labels Artisan would draw, in order.

Each case changes the stored profile or the settings, and the same change is made on the Rust
side (tests/stats_reference.rs). The output holds the inputs and the Python results. Python 3 only.
"""
import ast
import copy
import json
import math
import os
import sys
import types
from typing import Any, Callable, Sequence, Final, cast  # noqa: F401 (names used by the extracted code)

ROOT, OUT = sys.argv[1], sys.argv[2]
SRC = os.path.join(ROOT, 'src')
CANVAS = os.path.join(SRC, 'artisanlib', 'canvas.py')
MAIN = os.path.join(SRC, 'artisanlib', 'main.py')
UTIL = os.path.join(SRC, 'artisanlib', 'util.py')
PROFILE = os.path.join(SRC, 'test', 'data', 'profile1.alog')

HEADER = '''
import functools
import math
import sys
from typing import Any, Callable, Sequence, Final, cast

class _Log:
    def exception(self, *a, **k):
        print('LOGGED EXCEPTION', a, file=sys.stderr)
    def debug(self, *a, **k):
        pass
_log = _Log()

weight_units = ('g', 'Kg', 'lb', 'oz')

class QApplication:
    @staticmethod
    def translate(context, text, *a, **k):
        return text

class _Text:
    def set_in_layout(self, *a, **k):
        pass

class _Patch:
    def __init__(self, *a, **k):
        pass

class _Patches:
    Rectangle = _Patch

class _Ax:
    """Stands in for the matplotlib Axes; records every text() call."""
    def __init__(self):
        self.texts = []
        self.patches = []
    def text(self, x, y, s, **kwargs):
        self.texts.append({'x': x, 'y': y, 's': s})
        return _Text()
    def add_patch(self, p):
        self.patches.append(p)

patches = _Patches()

def right_to_left(locale):
    return False

class _Numpy:
    @staticmethod
    def isnan(x):
        return x != x
numpy = _Numpy()
'''

STATS_CANVAS = ['writestatistics', 'calcStatistics', 'statsSummary']
STATS_AW = ['RoR', 'findDryEnd', 'findTP']
UTIL_FUNCTIONS = ['stringfromseconds', 'is_proper_temp', 'findTPint']


def func_node(tree, name, cls=None):
    """The FunctionDef called `name`, from the class `cls` (any class if None) or the module."""
    if cls is None:
        return next(n for n in tree.body if isinstance(n, ast.FunctionDef) and n.name == name)
    for n in tree.body:
        if isinstance(n, ast.ClassDef) and (cls is None or n.name == cls):
            for m in n.body:
                if isinstance(m, ast.FunctionDef) and m.name == name:
                    return m
    raise KeyError(name)


def method_node(tree, name):
    """The first method called `name` in any class of the module."""
    for n in tree.body:
        if isinstance(n, ast.ClassDef):
            for m in n.body:
                if isinstance(m, ast.FunctionDef) and m.name == name:
                    return m
    raise KeyError(name)


def cut_statsummary(node):
    """Stop statsSummary after the summary text is built (before drawing). It returns `statstr`.

    The drawing code after `if txt: return statstr` needs a figure. The cut keeps the text
    building, including the line trimming that only the txt=False path applies. The `if txt`
    sits inside a try block, so every statement list of the function is searched.
    """
    for sub in ast.walk(node):
        for field in ('body', 'orelse', 'finalbody'):
            stmts = getattr(sub, field, None)
            if not isinstance(stmts, list):
                continue
            for i, stmt in enumerate(stmts):
                if isinstance(stmt, ast.If) and isinstance(stmt.test, ast.Name) and stmt.test.id == 'txt':
                    stmts[:] = stmts[:i] + [ast.parse('return statstr').body[0]]
                    return node
    raise RuntimeError('statsSummary cut point not found')


canvas_tree = ast.parse(open(CANVAS, encoding='utf-8').read(), CANVAS)
main_tree = ast.parse(open(MAIN, encoding='utf-8').read(), MAIN)
util_tree = ast.parse(open(UTIL, encoding='utf-8').read(), UTIL)

ns: dict[str, Any] = {}
exec(HEADER, ns)
for name in UTIL_FUNCTIONS:
    exec(ast.unparse(func_node(util_tree, name)), ns)
for name in STATS_CANVAS:
    node = func_node(canvas_tree, name, 'tgraphcanvas')
    if name == 'statsSummary':
        node = cut_statsummary(node)
    exec(ast.unparse(node), ns)
for name in STATS_AW:
    exec(ast.unparse(method_node(main_tree, name)), ns)

class FakeAW:
    """ApplicationWindow stand-in: the statistics methods that reach `self.aw` and `self.qmc`."""
    arabicReshape = staticmethod(lambda s: s)

    def __init__(self, canvas):
        self.qmc = canvas
        self.percent_decimals = 1
        self.bbp_begin = 'CHARGE'
        self.summarystatstypes: list[int] = []


class FakeCanvas:
    """tgraphcanvas stand-in holding the profile state the statistics read."""
    def __init__(self, profile):
        self.timex = list(profile['timex'])
        self.temp1 = list(profile['temp1'])
        self.temp2 = list(profile['temp2'])
        self.timeindex = list(profile['timeindex'])
        self.mode = profile['mode']
        self.phases = list(profile.get('phases', [90, 148, 193, 207]))
        self.greens_temp = profile.get('greens_temp', 0) or 0
        self.BTcurve = True
        self.ETcurve = True
        self.statisticsflags = [1, 1, 0, 1, 0, 0, 1]
        self.statisticstimes = [0, 0, 0, 0, 0]
        self.LCDdecimalplaces = 1
        self.statsmaxchrperline = 30
        self.locale_str = 'en'
        self.legendloc = 0
        self.ylimit = 250.0
        self.ylimit_min = 0.0
        self.palette = {'rect1': '#1', 'rect2': '#2', 'rect3': '#3', 'rect4': '#4', 'text': '#t'}
        self.ax = _Ax()
        self.written_characteristics = 0
        self.errors: list[str] = []
        self.aw = FakeAW(self)

    def writecharacteristics(self, TP_index=None, LP=None):
        self.written_characteristics += 1

    def adderror(self, *a, **k):
        self.errors.append(str(a))


for name in STATS_CANVAS:
    setattr(FakeCanvas, name, ns[name])
for name in STATS_AW:
    setattr(FakeAW, name, ns[name])
# statsSummary calls self.__dijkstra_to_ascii. The extracted code is not in a class body, so the
# name is not mangled and the stub must use the plain name.
setattr(FakeCanvas, '__dijkstra_to_ascii', lambda self, s: s)

_Ax = ns['_Ax']  # the stub Axes, defined in HEADER

BASE = ast.literal_eval(open(PROFILE, encoding='utf-8').read())


def run_bar(case):
    p = copy.deepcopy(BASE)
    if 'mode' in case:
        p['mode'] = case['mode']
    c = FakeCanvas(p)
    c.timeindex = list(p['timeindex'])
    for k, v in case.get('timeindex', {}).items():
        c.timeindex[int(k)] = v
    c.statisticsflags = list(case['flags'])
    if 'greens_temp' in case:
        c.greens_temp = case['greens_temp']
    c.LCDdecimalplaces = case['lcd_decimals']
    c.aw.percent_decimals = case['percent_decimals']
    tp = c.aw.findTP()
    # Record what RoR returns; writestatistics calls it through self.aw.
    ror_calls = []
    ror_orig = c.aw.RoR
    def ror_rec(TP_index, dryEndIndex):
        r = ror_orig(TP_index, dryEndIndex)
        ror_calls.append([float(x) for x in r])
        return r
    c.aw.RoR = ror_rec
    c.writestatistics(tp)
    # Classify the two rows by their y. The stub Axes gets y from the same formula as writestatistics.
    ydist = c.ylimit - c.ylimit_min
    height = c.ylimit - 0.08 * ydist
    bar = ydist / 70
    if c.mode == 'C':
        upper = height + bar + 4
        lower = height - 3.5 * bar
    else:
        upper = height + bar + 10
        lower = height - 2.5 * bar
    labels = []
    for t in c.ax.texts:
        if math.isclose(t['y'], upper, rel_tol=0, abs_tol=1e-9):
            row = 'times'
        elif math.isclose(t['y'], lower, rel_tol=0, abs_tol=1e-9):
            row = 'rates'
        else:
            raise RuntimeError(f"unexpected y {t['y']}")
        labels.append({'row': row, 'x': float(t['x']), 'text': t['s']})
    return {
        'tp_index': tp,
        'times': [float(x) for x in c.statisticstimes],
        'ror': ror_calls[-1] if ror_calls else None,
        'labels': labels,
        'errors': len(c.errors),
    }


def bar_cases():
    """Cases: flags, settings and profile edits. Index overrides are resolved here so Rust gets ints."""
    dropdown = BASE['timeindex'][6]
    cool = min(len(BASE['timex']) - 1, dropdown + 30)
    default_flags = [1, 1, 0, 1, 0, 0, 1]
    base = {'flags': default_flags, 'percent_decimals': 1, 'lcd_decimals': 1}
    specs = [
        ('default', {}),
        ('ror_and_delta', {'flags': [1, 1, 0, 1, 1, 0, 1]}),
        ('ror_only', {'flags': [1, 1, 0, 1, 1, 0, 0]}),
        ('no_labels_ror_and_delta', {'flags': [0, 1, 0, 1, 1, 0, 1]}),
        ('everything_off', {'flags': [0, 0, 0, 0, 0, 0, 0]}),
        ('dry_end_auto', {'timeindex': {'1': 0}}),
        ('no_charge', {'timeindex': {'0': -1}}),
        ('no_fcs', {'timeindex': {'2': 0}}),
        ('no_drop', {'timeindex': {'6': 0}}),
        ('cool_present', {'timeindex': {'7': cool}}),
        ('mid_under_one_percent', {'timeindex': {'2': BASE['timeindex'][1] + 1}}),
        ('fahrenheit_mode', {'mode': 'F'}),
        ('zero_decimals', {'percent_decimals': 0, 'lcd_decimals': 0}),
        ('no_charge_with_greens_temp', {'flags': [1, 1, 0, 1, 1, 0, 1], 'timeindex': {'0': -1},
                                        'greens_temp': 20.0}),
        ('ror_delta_fahrenheit_no_charge', {'flags': [1, 1, 0, 1, 1, 0, 1], 'mode': 'F',
                                            'timeindex': {'0': -1}}),
    ]
    out = []
    for name, over in specs:
        case = dict(base)
        case.update({k: v for k, v in over.items()})
        case['name'] = name
        case['timeindex'] = over.get('timeindex', {})
        if 'mode' in over:
            case['mode'] = over['mode']
        if 'greens_temp' in over:
            case['greens_temp'] = over['greens_temp']
        out.append(case)
    return out


def summary_cp(drop=()):
    """The `cp` (computedProfileInformation) values, from the stored computed dict.

    AUCbase is an int here: main.py stores float2float(AUCbase, 0), which returns an int. The
    stored file holds 148.0 from an older writer.
    """
    stored = BASE['computed']
    cp = {k: stored[k] for k in stored}
    cp['AUCbase'] = int(round(stored['AUCbase']))
    for k in drop:
        cp.pop(k, None)
    return cp


def run_summary(case):
    p = copy.deepcopy(BASE)
    c = FakeCanvas(p)
    c.mode = case['mode']
    c.statsmaxchrperline = case['max_chars']
    c.aw.summarystatstypes = list(case['types'])
    cp = summary_cp(case.get('drop', []))
    c.aw.computedProfileInformation = lambda: cp
    c.ax = _Ax()  # summary needs an axes to exist; it is not drawn
    text = c.statsSummary(txt=False)
    return {'text': text, 'errors': len(c.errors)}


def summary_cases():
    specs = [
        ('auc_and_phases', {'types': [0, 16, 28, 29, 30], 'max_chars': 30, 'mode': 'C'}),
        ('narrow_wrap', {'types': [16, 28, 29, 30], 'max_chars': 14, 'mode': 'C'}),
        ('fahrenheit_labels', {'types': [16, 28, 29, 30], 'max_chars': 30, 'mode': 'F'}),
        ('no_drying_delta', {'types': [16, 28, 29, 30], 'max_chars': 30, 'mode': 'C',
                             'drop': ['dry_phase_delta_temp']}),
        ('no_auc', {'types': [28, 29, 30], 'max_chars': 30, 'mode': 'C', 'drop': ['AUC', 'AUCbase']}),
        ('blank_lines', {'types': [0, 0], 'max_chars': 30, 'mode': 'C'}),
        ('reordered', {'types': [30, 0, 28, 29, 16], 'max_chars': 30, 'mode': 'C'}),
        ('no_totaltime', {'types': [28, 29, 30], 'max_chars': 30, 'mode': 'C', 'drop': ['totaltime']}),
    ]
    out = []
    for name, over in specs:
        case = {'name': name, 'drop': [], **over}
        out.append(case)
    return out


bars = []
for case in bar_cases():
    res = run_bar(case)
    bars.append({**case, **res})

summaries = []
for case in summary_cases():
    res = run_summary(case)
    summaries.append({**case, **res})

out = {
    'profile': 'src/test/data/profile1.alog',
    'base_timeindex': BASE['timeindex'],
    'bar_cases': bars,
    'summary_cases': summaries,
}
with open(OUT, 'w', encoding='utf-8') as f:
    json.dump(out, f, indent=1, ensure_ascii=False)
    f.write('\n')
print(f'wrote {len(bars)} bar cases and {len(summaries)} summary cases to {OUT}', file=sys.stderr)
