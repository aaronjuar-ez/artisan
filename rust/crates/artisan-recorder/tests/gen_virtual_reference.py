#!/usr/bin/env python3
"""Reference results for artisan-recorder's offline virtual-device recompute, from Artisan's own code.

Usage: python3 -I gen_virtual_reference.py <repo root> <out.json>

The recompute is ApplicationWindow.calcVirtualdevices(update=True) in src/artisanlib/main.py. It
and the formula evaluator it calls (tgraphcanvas.eval_math_expression with its helpers and
util.timearray2index / util.convertWeight) are taken from the source by ast, and run unchanged.
Qt, logging and the rest of the app are replaced by small stubs.

Each scenario is a set of extra devices (codes, formulas and stored-curve overrides) run on
src/test/data/profile1.alog. The output JSON holds the scenario inputs and the Python results, so the
Rust test (tests/virtual_reference.rs) can rebuild the same profile and compare.

Python 3 only, no numpy.
"""
import ast
import copy
import json
import os
import sys
from typing import Any, Callable, Sequence, Final, cast  # noqa: F401 (names used by the extracted code)

ROOT, OUT = sys.argv[1], sys.argv[2]
SRC = os.path.join(ROOT, 'src')
CANVAS = os.path.join(SRC, 'artisanlib', 'canvas.py')
MAIN = os.path.join(SRC, 'artisanlib', 'main.py')
UTIL = os.path.join(SRC, 'artisanlib', 'util.py')
PROFILE = os.path.join(SRC, 'test', 'data', 'profile1.alog')

# Methods of tgraphcanvas that eval_math_expression reaches on the offline path (no realtime name).
CANVAS_METHODS = [
    'eval_math_expression', 'eval_math_expression_RT', 'shiftValueEvalsign', 'shiftValueEvalsignBackground',
    'time2index', 'backgroundtime2index',
]
UTIL_FUNCTIONS = ['timearray2index', 'convertWeight']

# Settings the Rust side is given (VirtualDeviceSettings). Kept in the fixture.
SETTINGS = {'phases': [90, 148, 193, 207], 'auto_dry': False}

HEADER = '''
import logging
import math
import sys
from bisect import bisect_right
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

class _Signal:
    def emit(self, *a, **k):
        pass
'''


class _Signal:
    """Stands in for the Qt signal the recompute emits when data changed."""
    def emit(self, *a, **k):
        pass


def class_node(tree, name):
    return next(n for n in tree.body if isinstance(n, ast.ClassDef) and n.name == name)


def func_sources(path, names, cls=None):
    """ast.unparse of the named functions (the methods of `cls`, or module functions)."""
    tree = ast.parse(open(path, encoding='utf-8').read(), path)
    body = class_node(tree, cls).body if cls else tree.body
    found = {n.name: n for n in body if isinstance(n, ast.FunctionDef) and n.name in names}
    missing = set(names) - set(found)
    if missing:
        raise SystemExit(f'{path}: not found: {sorted(missing)}')
    return [ast.unparse(found[k]) for k in names], tree


def indent(src, n):
    return '\n'.join((' ' * n + ln) if ln.strip() else ln for ln in src.splitlines())


def build_source():
    canvas_methods, ctree = func_sources(CANVAS, CANVAS_METHODS, cls='tgraphcanvas')
    util_funcs, _ = func_sources(UTIL, UTIL_FUNCTIONS)
    main_methods, _ = func_sources(MAIN, ['calcVirtualdevices'], cls='ApplicationWindow')
    # the mathdictionary of constants is assigned in tgraphcanvas.__init__
    init = next(n for n in class_node(ctree, 'tgraphcanvas').body
                if isinstance(n, ast.FunctionDef) and n.name == '__init__')
    base = None
    for stmt in init.body:
        if isinstance(stmt, ast.AnnAssign) and isinstance(stmt.target, ast.Attribute) \
                and stmt.target.attr == 'mathdictionary_base':
            # the annotation is dropped; the assignment stays a plain statement
            base = ast.unparse(ast.Assign(targets=[stmt.target], value=stmt.value, lineno=1, col_offset=0,
                                          end_lineno=1, end_col_offset=0, type_comment=None))
    if base is None:
        raise SystemExit('mathdictionary_base not found in tgraphcanvas.__init__')
    init_math = 'def init_math(self):\n' + indent(base, 4)
    canvas_body = '\n\n'.join(canvas_methods + [init_math])
    app_body = '\n\n'.join(main_methods)
    return (HEADER + '\n\nclass Canvas:\n' + indent(canvas_body, 4) + '\n\n'
            + '\n'.join(util_funcs) + '\n\nclass App:\n' + indent(app_body, 4) + '\n')


def load_profile():
    # .alog files are Python literals (Artisan writes them with repr)
    with open(PROFILE, encoding='utf-8') as f:
        return ast.literal_eval(f.read())


def make_canvas(p, errors):
    """A Canvas holding the state that the offline recompute reads, set from the profile the way
    setProfile does. Everything else the formulas could touch is absent, so a read of it fails."""
    c = Canvas()
    c.init_math()
    c.errors = errors
    c.adderror = lambda msg, *a, **k: errors.append(msg)
    c.fileDirtySignal = _Signal()
    c.mode = p['mode']
    c.timex = list(p['timex'])
    c.temp1 = list(p['temp1'])
    c.temp2 = list(p['temp2'])
    c.delta1 = []
    c.delta2 = []
    c.timeindex = list(p['timeindex'])
    c.phases = list(SETTINGS['phases'])
    c.autoDRYflag = SETTINGS['auto_dry']
    c.flagon = False
    c.flagstart = False
    c.background = False
    c.backgroundprofile = None
    c.timeB = []
    c.abs_timeB = []
    c.timeindexB = [-1, 0, 0, 0, 0, 0, 0, 0]
    c.temp1B = []
    c.temp2B = []
    c.delta1B = []
    c.delta2B = []
    c.ambientTemp = p['ambientTemp']
    c.ambient_humidity = p['ambient_humidity']
    c.ambient_pressure = p['ambient_pressure']
    c.weight = tuple(p['weight'])
    c.moisture_greens = p['moisture_greens']
    c.AUCvalue = 0.0
    c.AUCbaseFlag = False
    c.AUCbase = 0.0
    c.AUCbegin = 0
    c.TPalarmtimeindex = None
    c.AUCtargetFlag = False
    c.AUCtarget = 0.0
    c.AUCbackground = 0.0
    c.ylimit = 100.0
    c.ylimit_min = 0.0
    c.zlimit = 100.0
    c.zlimit_min = 0.0
    c.plotterstack = [0.0] * 10
    c.plotterequationresults = [[] for _ in range(10)]
    c.specialevents = []
    c.specialeventstype = []
    c.specialeventsvalue = []
    c.RTtemp1 = c.RTtemp2 = 0.0
    c.RTextratemp1 = c.RTextratemp2 = []
    c.rateofchange1 = c.rateofchange2 = 0.0
    c.on_timex = []
    c.on_temp1 = []
    c.on_temp2 = []
    c.on_delta1 = []
    c.on_delta2 = []
    c.on_extratimex = []
    c.on_extratemp1 = []
    c.on_extratemp2 = []
    c.extradevices = list(p['extradevices'])
    c.extramathexpression1 = list(p['extramathexpression1'])
    c.extramathexpression2 = list(p['extramathexpression2'])
    c.extratimex = [list(x) for x in p['extratimex']]
    c.extratemp1 = [list(x) for x in p['extratemp1']]
    c.extratemp2 = [list(x) for x in p['extratemp2']]
    return c


def run_scenario(base_profile, scn):
    p = copy.deepcopy(base_profile)
    p['extradevices'] = list(scn['extradevices'])
    p['extramathexpression1'] = list(scn['expression1'])
    p['extramathexpression2'] = list(scn['expression2'])
    for i in scn.get('dropouts_at', []):
        # a -1 dropout in both temperature channels at sample i
        p['temp1'][i] = -1.0
        p['temp2'][i] = -1.0
    for i in scn.get('empty_timex', []):
        # a device whose stored time array is empty (its curves are empty too)
        p['extratimex'][i] = []
        p['extratemp1'][i] = []
        p['extratemp2'][i] = []
    errors = []
    c = make_canvas(p, errors)
    app = App()
    app.qmc = c
    changed = app.calcVirtualdevices(update=True)
    aborted = any('calcVirtualdevices' in m for m in errors)
    devices = []
    for j, code in enumerate(c.extradevices):
        if code not in (25, 50):
            continue
        if not (j < len(c.extratimex) and j < len(c.extratemp1) and j < len(c.extratemp2)):
            continue
        devices.append({
            'index': j,
            'timex_is_profile': list(c.extratimex[j]) == list(c.timex),
            'temp1': rounded(c.extratemp1[j]),
            'temp2': rounded(c.extratemp2[j]),
        })
    return {
        'expect': {
            # Python returns False when the handler catches an exception
            'changed': bool(changed),
            'aborted': aborted,
            'devices': devices,
        },
    }


def rounded(xs):
    # 10 decimals: at most 5e-11 from the Python value, well inside the 1e-9 the Rust test checks
    return [None if x is None else round(float(x), 10) for x in xs]


def scenarios(p):
    """Inputs. The formulas use shifted names (Y2[-1], Y3[+2]), event names (Y1{CHARGE}, DROP),
    t, the device chain (a device sees earlier devices' new curves and later devices' stored
    ones), a self reference (-1 propagates), a syntax error, a division by zero at one sample,
    a missing time array, a missing formula entry, weight and moisture names, and a dummy device."""
    stored_codes = list(p['extradevices'])
    stored_e1 = list(p['extramathexpression1'])
    stored_e2 = list(p['extramathexpression2'])
    return [
        {
            'name': 'profile_formulas_recomputed',
            'extradevices': stored_codes,
            'expression1': stored_e1,
            'expression2': stored_e2,
        },
        {
            'name': 'shifts_and_chain_with_dummy_device',
            'extradevices': [25, 25, 50],
            'expression1': ['Y1 - Y2[-1]', 'Y3 * 0.5 + Y4[+2] - Y1[-3]', 'Y5 + Y4'],
            'expression2': ['Y2 + Y2[+2] * 0 + t / 100', 'Y6 - Y5 + 0.25', ''],
        },
        {
            'name': 'event_names_t_and_failures',
            'extradevices': [25, 25],
            'expression1': ['Y2 - Y2{CHARGE} + 0*DROP', 'Y1 +'],
            'expression2': ['1 / (t - 40)', 'Y99 * 2'],
        },
        {
            'name': 'later_and_self_visibility',
            'extradevices': [25, 25, 25],
            'expression1': ['Y5 * 0 + 1', 'Y3 + 1', 'Y3 + Y7 + Y4'],
            'expression2': ['', '', 'Y6 + Y3'],
        },
        {
            # devices 2, 3 and 5 have an empty stored time array. 2 and 5 get a formula, 3 has none and
            # keeps -1 curves on the profile time.
            'name': 'empty_stored_curves',
            'extradevices': [25, 58, 25, 25, 22, 25],
            'expression1': ['Y1 - 1', 'Y3', 'Y1 * 0 + 2', '', 'Y7', 'Y1'],
            'expression2': ['', '', '', '', '', ''],
            'empty_timex': [2, 3, 5],
        },
        {
            # device 6 has no stored time array, so Python's IndexError stops the loop there. Formulas are
            # blank: with an 7-device list and 6-entry curve lists, eval_math_expression itself would fail.
            'name': 'abort_at_missing_timex',
            'extradevices': [25, 58, 25, 25, 22, 25, 25],
            'expression1': ['', '', '', '', '', '', ''],
            'expression2': ['', '', '', '', '', '', ''],
        },
        {
            # the formula list has no entry for device 3: the loop stops after devices 0 to 2
            'name': 'abort_at_missing_formula_entry',
            'extradevices': [25, 25, 58, 25],
            'expression1': ['Y1 - Y2', 'Y3 * 2'],
            'expression2': ['', ''],
        },
        {
            'name': 'weight_moisture_ambient_and_limits',
            'extradevices': [25],
            'expression1': ['WEIGHTin / 1000 + MOISTUREin / 100 + TEMPunit + aTMP'],
            'expression2': ['k * Y2 + o'],
        },
        {
            # ET dropouts at samples 500 and 900. Y1 is left out of the -1 propagation check, so
            # 'Y1 * 2 + 100' gives 98 at a dropout instead of -1 (Python bug, mirrored). Y2 propagates.
            'name': 'et_dropout_not_propagated',
            'extradevices': [25],
            'expression1': ['Y1 * 2 + 100'],
            'expression2': ['Y2 * 2 + 100'],
            'dropouts_at': [500, 900],
        },
        {
            # R2 reads the delta array, which is empty offline
            'name': 'ror_reads_empty_delta',
            'extradevices': [25],
            'expression1': ['R2 + 0*Y2'],
            'expression2': ['Y2 / 2'],
        },
        {
            # only the first device is a dummy; code 22 is not computed
            'name': 'dummy_device_then_plain_device',
            'extradevices': [50, 22],
            'expression1': ['Y1 / 2', ''],
            'expression2': ['Y2 - 100', ''],
        },
    ]


def main():
    base = load_profile()
    out = {
        'generator': 'crates/artisan-recorder/tests/gen_virtual_reference.py',
        'note': ('values are rounded to 10 decimals; -1 is the value of a failed formula; null is None. '
                 'Python: calcVirtualdevices(update=True) from src/artisanlib/main.py.'),
        'profile': 'src/test/data/profile1.alog',
        'python': sys.version.split()[0],
        'settings': SETTINGS,
        'scenarios': [],
    }
    for scn in scenarios(base):
        result = run_scenario(base, scn)
        out['scenarios'].append({
            'name': scn['name'],
            'extradevices': scn['extradevices'],
            'expression1': scn['expression1'],
            'expression2': scn['expression2'],
            'empty_timex': scn.get('empty_timex', []),
            'dropouts_at': scn.get('dropouts_at', []),
            **result,
        })
    # eval_math_expression_RT on the stored profile, as computeDeltas applies DeltaET/BTfunction
    rt_errors = []
    c = make_canvas(copy.deepcopy(base), rt_errors)
    out['rt_cases'] = []
    formulas = [
        ('R2 * 1.1', 'R2'), ('x + 1', 'R1'), ('R1 + t / 60', 'R1'), ('R2 if Y2 > 150 else 0', 'R2'),
        ('R2 + Y3', 'R2'), ('R1[-1]', 'R1'), ('abs(R2 - 5)', 'R2'), ('R2 * (2 if t > CHARGE else 1)', 'R2'),
        ('R2 + Y2[-2] - Y2', 'R2'), ('max(R1, 0)', 'R1'),
    ]
    n = len(c.timex)
    for formula, name in formulas:
        for i in (0, 50, n // 2, n - 1):
            for value in (7.5, -3.25, 12.0):
                r = c.eval_math_expression_RT(formula, c.timex[i], name, value)
                out['rt_cases'].append({'formula': formula, 'name': name, 't': c.timex[i], 'value': value,
                                        'expect': None if r is None else round(float(r), 10)})
    with open(OUT, 'w', encoding='utf-8') as f:
        json.dump(out, f, ensure_ascii=False, separators=(',', ':'))
        f.write('\n')
    print(f'wrote {OUT}: {len(out["scenarios"])} scenarios', file=sys.stderr)


if __name__ == '__main__':
    # Canvas and App are created from the extracted source below; the class names are fixed here.
    _src = build_source()
    _ns = {}
    exec(compile(_src, 'artisan_extracted', 'exec'), _ns)
    Canvas = _ns['Canvas']
    App = _ns['App']
    main()
