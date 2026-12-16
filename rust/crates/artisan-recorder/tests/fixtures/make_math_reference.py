#!/usr/bin/env python3
"""Reference series for artisan-recorder's symbolic math, from Artisan's own Python code.

Usage: python3 -I make_math_reference.py <repo root> <out.json> [scenario-name ...]
(MATH_REF_TB=1 prints the traceback of every exception Artisan logs.)

The sampling path is taken from src/artisanlib/canvas.py by ast: sample_processing() and the
helpers it calls (input filter, decay average, RoR, eval_math_expression and its helpers).
Nothing else from canvas.py runs. Qt is replaced by stubs, and every other self attribute
is set here, so the auto-event, alarm, PID and plotting branches stay off.
"""
import ast
import importlib.util
import json
import math
import os
import sys
import types
import warnings
from bisect import bisect_right
from typing import Any, Callable, Sequence, cast  # noqa: F401 (used by the extracted code)

import numpy

ROOT, OUT = sys.argv[1], sys.argv[2]
ONLY = set(sys.argv[3:])
SRC = os.path.join(ROOT, 'src')
CANVAS = os.path.join(SRC, 'artisanlib', 'canvas.py')
UTIL = os.path.join(SRC, 'artisanlib', 'util.py')
REGISTRY = os.path.join(SRC, 'artisanlib', 'device_registry.py')
PROFILE = os.path.join(SRC, 'test', 'data', 'profile1.json')

METHODS = [
    'sample_processing', 'inputFilter', 'decay_average', 'compute_ror', 'compute_ror_simple',
    'dummy_or_special_device', 'eval_math_expression', 'eval_math_expression_RT',
    'shiftValueEvalsign', 'shiftValueEvalsignBackground', 'time2index', 'backgroundtime2index',
]

# Stub header: Qt, logging and the device registry are not part of the sampling logic.
HEADER = '''
class _Log:
    def exception(self, *a, **k):
        print('LOGGED EXCEPTION', a, file=sys.stderr)
    def debug(self, *a, **k):
        pass
_log = _Log()

# roast properties (weight and units): not part of the sampling path, the lookups only need to exist
weight_units = ['g', 'kg', 'lb', 'oz']
def convertWeight(value, from_unit, to_unit):
    return value

class QApplication:
    @staticmethod
    def translate(context, text, *a, **k):
        return text

class _NotUsed:
    def __call__(self, *a, **k):
        raise RuntimeError('not expected on the sampling path')
'''


def class_def(tree, name):
    for node in tree.body:
        if isinstance(node, ast.ClassDef) and node.name == name:
            return node
    raise SystemExit(f'class {name} not found')


def extract(path):
    with open(path, encoding='utf-8') as f:
        return ast.parse(f.read(), path)


def build_source():
    """Source text of the extracted code: a Harness class with the sampling methods, and the
    util.timearray2index function. Built with ast.unparse, so the code is Artisan's own."""
    canvas = extract(CANVAS)
    cls = class_def(canvas, 'tgraphcanvas')
    by_name = {n.name: n for n in cls.body if isinstance(n, ast.FunctionDef)}
    methods = []
    for name in METHODS:
        if name not in by_name:
            raise SystemExit(f'method {name} missing in canvas.py')
        methods.append(ast.unparse(by_name[name]))
    base = None
    for stmt in by_name['__init__'].body:
        if isinstance(stmt, ast.AnnAssign) and isinstance(stmt.target, ast.Attribute) \
                and stmt.target.attr == 'mathdictionary_base':
            # the annotation is dropped; the assignment stays a plain statement
            base = ast.unparse(ast.Assign(targets=[stmt.target], value=stmt.value, lineno=1, col_offset=0,
                                          end_lineno=1, end_col_offset=0, type_comment=None))
    if base is None:
        raise SystemExit('mathdictionary_base not found in __init__')
    methods.append('def init_math(self):\n' + '\n'.join('    ' + ln for ln in base.splitlines()))
    util = extract(UTIL)
    tarr = [n for n in util.body if isinstance(n, ast.FunctionDef) and n.name == 'timearray2index']
    if len(tarr) != 1:
        raise SystemExit('timearray2index not found in util.py')
    body = '\n\n'.join(methods)
    indented = '\n'.join(('    ' + ln if ln else ln) for ln in body.splitlines())
    return 'class Harness:\n' + indented + '\n\n' + ast.unparse(tarr[0]) + '\n'


class Stub:
    """Any attribute that the sampling path reads but the scenario does not set. It is falsy
    and equal to nothing, so the branches that use it stay off."""
    def __getattr__(self, name):
        return Stub()
    def __call__(self, *a, **k):
        return Stub()
    def __bool__(self):
        return False
    def __eq__(self, other):
        return False
    def __ne__(self, other):
        return True
    __hash__ = object.__hash__


class Semaphore:
    def tryAcquire(self, *a):
        return True
    def acquire(self, *a):
        return True
    def release(self, *a):
        return None
    def available(self, *a):
        return 1


def load_registry():
    pkg = types.ModuleType('artisanlib')
    pkg.__path__ = []
    util_stub = types.ModuleType('artisanlib.util')
    util_stub.deltaLabelUTF8 = lambda *a, **k: ''
    sys.modules['artisanlib'] = pkg
    sys.modules['artisanlib.util'] = util_stub
    spec = importlib.util.spec_from_file_location('artisanlib.device_registry', REGISTRY)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def new_canvas(scn, reg, n_extra_devices):
    G = {
        'math': math, 'sys': sys, 'warnings': warnings, 'numpy': numpy,
        'bisect_right': bisect_right, 'Any': Any, 'Callable': Callable,
        'Sequence': Sequence, 'cast': cast,
        'is_binary_device': reg.is_binary_device, 'is_special_device': reg.is_special_device,
    }
    exec(HEADER, G)
    code = compile(build_source(), CANVAS, 'exec')
    G['Stub'] = Stub
    exec(code, G)
    # attributes the scenario does not set (Qt signals, plotting handles, ...) are falsy stubs
    G['Harness'].__getattr__ = lambda self, name: Stub()
    c = G['Harness']()
    c.init_math()
    s = scn['settings']
    # --- sampling configuration (the defaults of the Rust RecorderSettings::new(C, 1.0)) ---
    c.mode = 'C'
    c.delay = 1000
    c.curvefilter = 3
    c.interpolatemax = 3
    c.deltaETfilter = 7
    c.deltaBTfilter = 7
    c.deltaETsamples = 20
    c.deltaBTsamples = 20
    c.polyfitRoRcalc = False
    c.RoRlimitFlag = True
    c.RoRlimit = 45
    c.RoRlimitm = -10
    c.maxRoRlimit = 170
    c.minmaxLimits = s['min_max']
    c.dropSpikes = s['drop_spikes']
    c.dropDuplicates = s['drop_duplicates']
    c.dropDuplicatesLimit = 0.54
    c.filterDropOut_tmin = 0.0
    c.filterDropOut_tmax = 700.0
    c.filterDropOut_spikeRoR_period = 3
    c.filterDropOut_spikeRoR_dRoR_limit = 4.2
    c.autoChargeFlag = False
    c.autoDropFlag = False
    c.autoDRYflag = False
    c.autoFCsFlag = False
    c.fixmaxtime = True
    c.locktimex = True
    c.ETcurve = False
    c.BTcurve = False
    c.DeltaETflag = False
    c.DeltaBTflag = False
    c.ETprojectFlag = False
    c.BTprojectFlag = False
    c.Controlbuttonflag = False
    c.AUCguideFlag = False
    c.flagon = True
    c.flagstart = True
    c.device = 0
    c.l_temp1 = c.l_temp2 = c.l_delta1 = c.l_delta2 = None
    c.ax = Stub()
    c.startofx = 0.0
    c.endofx = 600.0
    c.timeindex = [-1, 0, 0, 0, 0, 0, 0, 0]
    c.TPalarmtimeindex = None
    c.afterTP = False
    c.TP_max_roasttime = 120
    c.autoChargeIdx = 0
    c.autoDropIdx = 0
    c.temp_decay_weights = None
    c.decay_weights = None
    c.phases = [0, 150, 150, 200, 230]
    c.plotterstack = [0.0] * 10
    c.plotterequationresults = [[] for _ in range(10)]
    c.specialevents = []
    c.specialeventstype = []
    c.specialeventsvalue = []
    c.eventsInternal2ExternalValue = G['_NotUsed']()
    c.adderror = lambda *a, **k: None
    c.AUCvalue = 0.0
    c.AUCbaseFlag = False
    c.AUCbase = 0.0
    c.AUCtargetFlag = False
    c.AUCtarget = 0.0
    c.AUCbackground = 0.0
    c.AUCbegin = 0
    c.AUCtarget = 0.0
    c.autoDRYflag = False
    c.ambient_temp = None
    c.ambient_humidity = None
    c.ambient_pressure = None
    c.backgroundprofile = None
    c.background = False
    c.timeB = []
    c.abs_timeB = []
    c.timeindexB = [-1, 0, 0, 0, 0, 0, 0, 0]
    c.temp1B = []
    c.temp2B = []
    c.delta1B = []
    c.delta2B = []
    c.temp1BX = []
    c.temp2BX = []
    c.extratimexB = []
    c.xtcurveidx = 0
    c.weight = (0.0, 0, 'g')
    c.moisture_greens = 0.0
    c.ylimit = 100.0
    c.ylimit_min = 0.0
    c.zlimit = 100.0
    c.zlimit_min = 0.0
    c.channel_tare_values = []
    c.profileDataSemaphore = Semaphore()
    c.alarmSemaphore = Semaphore()
    c.alarmflag = []
    c.alarmguard = []
    c.alarmnegguard = []
    c.alarmtime = []
    c.alarmoffset = []
    c.alarmsource = []
    c.alarmcond = []
    c.alarmstate = []
    c.alarmtemperature = []
    c.alarmaction = []
    c.alarmbeep = []
    c.alarmstrings = []
    c.extratemp1lines = []
    c.extratemp2lines = []
    c.extradevices = list(scn['extra_device_ids'])
    c.aw = Stub()
    c.aw.extraser = [None] * n_extra_devices
    c.aw.simulator = None
    c.aw.extraCurveVisibility1 = [False] * n_extra_devices
    c.aw.extraCurveVisibility2 = [False] * n_extra_devices
    c.aw.channel_tare_values = []
    c.pid = Stub()
    # --- sampled arrays (empty, as after clearMeasurements) ---
    for name in ['timex', 'temp1', 'temp2', 'delta1', 'delta2', 'ctimex1', 'ctemp1', 'ctimex2', 'ctemp2',
                 'tstemp1', 'tstemp2', 'unfiltereddelta1', 'unfiltereddelta2',
                 'unfiltereddelta1_pure', 'unfiltereddelta2_pure', 'stemp1', 'stemp2']:
        setattr(c, name, [])
    for name in ['on_timex', 'on_temp1', 'on_temp2', 'on_delta1', 'on_delta2', 'on_ctimex1', 'on_ctemp1',
                 'on_ctimex2', 'on_ctemp2', 'on_tstemp1', 'on_tstemp2', 'on_unfiltereddelta1',
                 'on_unfiltereddelta2']:
        setattr(c, name, [])
    c.extratimex = [[] for _ in range(n_extra_devices)]
    c.extratemp1 = [[] for _ in range(n_extra_devices)]
    c.extratemp2 = [[] for _ in range(n_extra_devices)]
    c.extractimex1 = [[] for _ in range(n_extra_devices)]
    c.extractemp1 = [[] for _ in range(n_extra_devices)]
    c.extractimex2 = [[] for _ in range(n_extra_devices)]
    c.extractemp2 = [[] for _ in range(n_extra_devices)]
    c.on_extratimex = [[] for _ in range(n_extra_devices)]
    c.on_extratemp1 = [[] for _ in range(n_extra_devices)]
    c.on_extratemp2 = [[] for _ in range(n_extra_devices)]
    c.on_extractimex1 = [[] for _ in range(n_extra_devices)]
    c.on_extractemp1 = [[] for _ in range(n_extra_devices)]
    c.on_extractimex2 = [[] for _ in range(n_extra_devices)]
    c.on_extractemp2 = [[] for _ in range(n_extra_devices)]
    c.RTtemp1 = c.RTtemp2 = 0.0
    c.RTextratemp1 = c.RTextratemp2 = c.RTextratx = []
    c.rateofchange1 = 0.0
    c.rateofchange2 = 0.0
    # the formulas (Python attribute names)
    c.ETfunction = s['et_function']
    c.BTfunction = s['bt_function']
    c.DeltaETfunction = s['delta_et_function']
    c.DeltaBTfunction = s['delta_bt_function']
    c.extramathexpression1 = [d['expression1'] for d in scn['extra_devices']]
    c.extramathexpression2 = [d['expression2'] for d in scn['extra_devices']]
    return c


def readings_for(k, tx, dev):
    if dev['readings'] == 'virtual':
        # comm.virtual() returns (tx, 1., 1.)
        return 1.0, 1.0
    return 50.0 + 0.02 * k, 80.0 - 0.01 * k


def rounded(xs):
    # 10 decimals: at most 5e-11 away from the Python value, well inside the 1e-9 the test checks
    return [None if x is None else round(x, 10) for x in xs]


def run(scn, profile, reg):
    devs = scn['extra_devices']
    c = new_canvas(scn, reg, len(devs))
    timex, temp1, temp2 = profile['timex'], profile['temp1'], profile['temp2']
    for k, tx in enumerate(timex):
        r = [readings_for(k, tx, d) for d in devs]
        c.sample_processing(True,
                            [temp1[k]] + [a for a, _ in r],
                            [temp2[k]] + [b for _, b in r],
                            [tx] + [tx] * len(devs))
    return {
        'et': rounded(c.temp1), 'bt': rounded(c.temp2),
        'delta_et': rounded(c.delta1), 'delta_bt': rounded(c.delta2),
        'extra1': [rounded(x) for x in c.extratemp1], 'extra2': [rounded(x) for x in c.extratemp2],
    }


SCENARIOS = [
    {
        'name': 'baseline',
        'settings': {'et_function': '', 'bt_function': '', 'delta_et_function': '',
                     'delta_bt_function': '', 'min_max': False, 'drop_spikes': False,
                     'drop_duplicates': False},
        'extra_devices': [],
    },
    {
        'name': 'et_offset_and_virtual_y1_minus_y2',
        'settings': {'et_function': 'Y1 + 0.5', 'bt_function': '', 'delta_et_function': '',
                     'delta_bt_function': '', 'min_max': False, 'drop_spikes': False,
                     'drop_duplicates': False},
        'extra_devices': [{'device': 25, 'readings': 'virtual', 'expression1': 'Y1-Y2', 'expression2': ''}],
    },
    {
        'name': 'bt_smoothing_y2_shift_and_delta_bt',
        'settings': {'et_function': '', 'bt_function': '((Y2 + Y2[-1]) / 2)', 'delta_et_function': '',
                     'delta_bt_function': 'R2 * 0.9 + 0.1', 'min_max': False, 'drop_spikes': False,
                     'drop_duplicates': False},
        'extra_devices': [],
    },
    {
        'name': 'bad_formulas_and_ramp_device',
        'settings': {'et_function': 'Y1 +', 'bt_function': 'bogus + Y2', 'delta_et_function': '',
                     'delta_bt_function': '', 'min_max': False, 'drop_spikes': False,
                     'drop_duplicates': False},
        'extra_devices': [
            {'device': 58, 'readings': 'ramp', 'expression1': 'Y3 * 2 - 1', 'expression2': 'Y4[-1]'},
            {'device': 25, 'readings': 'virtual', 'expression1': 'Y5 - Y6', 'expression2': 'Y6 + 0'},
        ],
    },
    {
        'name': 'chained_formulas_with_drop_duplicates',
        'settings': {'et_function': '(Y1 - 0.2)', 'bt_function': 'Y2 * 1.0 + 0',
                     'delta_et_function': 'R1 * 0.5', 'delta_bt_function': 'R2 - R1',
                     'min_max': False, 'drop_spikes': False, 'drop_duplicates': True},
        'extra_devices': [
            {'device': 58, 'readings': 'ramp', 'expression1': 'Y1 + Y3', 'expression2': ''},
        ],
    },
    {
        # the virtual device skips the input filter; the ramp device with the same flags does not
        'name': 'virtual_skips_input_filter_ramp_does_not',
        'settings': {'et_function': '', 'bt_function': '', 'delta_et_function': '',
                     'delta_bt_function': '', 'min_max': False, 'drop_spikes': False,
                     'drop_duplicates': True},
        'extra_devices': [
            {'device': 25, 'readings': 'virtual', 'expression1': 'Y1-Y2', 'expression2': ''},
            {'device': 58, 'readings': 'ramp', 'expression1': '', 'expression2': ''},
        ],
    },
]


def main():
    reg = load_registry()
    with open(PROFILE, encoding='utf-8') as f:
        p = json.load(f)
    profile = {'timex': p['timex'], 'temp1': p['temp1'], 'temp2': p['temp2']}
    out = {
        'generator': 'crates/artisan-recorder/tests/fixtures/make_math_reference.py',
        'note': 'values are rounded to 10 decimals; -1 is Artisan\'s dropout value; null is None',
        'profile': 'src/test/data/profile1.json',
        'python': sys.version.split()[0],
        'numpy': numpy.__version__,
        'scenarios': [],
    }
    for scn in SCENARIOS:
        if ONLY and scn['name'] not in ONLY:
            continue
        for d in scn['extra_devices']:
            if d['readings'] == 'ramp':  # real devices must not be binary or special (no device-specific filter skip)
                assert not reg.is_binary_device(d['device']) and not reg.is_special_device(d['device']), d
        scn = dict(scn, extra_device_ids=[d['device'] for d in scn['extra_devices']])
        series = run(scn, profile, reg)
        out['scenarios'].append({
            'name': scn['name'],
            'settings': scn['settings'],
            'extra_devices': scn['extra_devices'],
            'expect': series,
        })
        print(scn['name'], 'samples', len(series['et']), file=sys.stderr)
    # one scenario per line keeps the file reviewable and compact
    with open(OUT, 'w', encoding='utf-8') as f:
        head = {k: v for k, v in out.items() if k != 'scenarios'}
        f.write('{' + ','.join(json.dumps(k) + ':' + json.dumps(v) for k, v in head.items()) + ',\n"scenarios":[\n')
        for i, sc in enumerate(out['scenarios']):
            f.write(json.dumps(sc, separators=(',', ':')) + (',\n' if i + 1 < len(out['scenarios']) else '\n'))
        f.write(']}\n')


if __name__ == '__main__':
    main()
