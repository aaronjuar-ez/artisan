#!/usr/bin/env python3
"""Generates reference fixtures for the artisan-events crate.

The real method bodies are loaded from Artisan's Python sources with `ast`
(decorators stripped, no PyQt import) and executed against small stub objects
for the Qt/UI parts. numpy is the real library, so linspace/digitize semantics
are the genuine ones.

Usage:  python3 -I gen_reference.py > reference.json
"""
import ast
import codecs
import json
import math
import re
import sys

import numpy

ARTISAN_SRC = '/home/user/artisan/src/artisanlib'
MAIN_PY = f'{ARTISAN_SRC}/main.py'
CANVAS_PY = f'{ARTISAN_SRC}/canvas.py'


def extract_class(path, class_name, method_names):
    """Returns a class object holding the named methods of `class_name` from `path`."""
    tree = ast.parse(open(path, encoding='utf-8').read(), filename=path)
    owner = next(n for n in tree.body if isinstance(n, ast.ClassDef) and n.name == class_name)
    funcs = []
    for node in owner.body:
        if isinstance(node, ast.FunctionDef) and node.name in method_names:
            node.decorator_list = []
            funcs.append(node)
    found = {f.name for f in funcs}
    missing = set(method_names) - found
    if missing:
        raise SystemExit(f'missing methods in {path}: {sorted(missing)}')
    module = ast.Module(body=[ast.ClassDef(name='Ext', bases=[], keywords=[], body=funcs, decorator_list=[])],
                        type_ignores=[])
    ast.fix_missing_locations(module)
    namespace = {'numpy': numpy, 're': re, 'math': math, 'float2float': float2float}
    exec(compile(module, path, 'exec'), namespace)  # noqa: S102 - trusted local source
    return namespace['Ext']


def float2float(f, n=1):
    # verbatim from artisanlib/util.py
    n = max(n, 0)
    f = float(f)
    if n == 0:
        if math.isnan(f):
            return 0
        return int(round(f))
    res = float(f'%.{n}f' % f)
    if math.isnan(res):
        return 0.0
    return res


class Sem:
    def acquire(self, n=1):
        pass

    def release(self, n=1):
        pass

    def available(self):
        return 1


class Emitter:
    def __init__(self, fn):
        self.fn = fn

    def emit(self, *args):
        self.fn(*args)


class Spin:
    def value(self):
        return 0

    def setValue(self, v):
        pass


MainExt = extract_class(MAIN_PY, 'ApplicationWindow',
                        {'lastEventValue', 'orderEvents', 'clusterEvents', 'clusterEventsType',
                         'computeLinespace', 'digitize', 'calcEventValue', 'process_active_quantifiers',
                         'quantifier2tempandtime', 'calcSliderSendValue'})
CanvasExt = extract_class(CANVAS_PY, 'tgraphcanvas', {'setEvent', 'popEvent', 'deleteEvents', 'addEvent'})


class QmcStub(CanvasExt):
    def __init__(self):
        self.flagstart = True
        self.flagon = False
        self.timex = []
        self.temp1 = []
        self.temp2 = []
        self.extratimex = []
        self.extratemp1 = []
        self.extratemp2 = []
        self.specialevents = []
        self.specialeventstype = []
        self.specialeventsStrings = []
        self.specialeventsvalue = []
        self.delay = 1000
        self.profileDataSemaphore = Sem()
        self.l_event_flags_dict = {}
        self.l_event_flags_pos_dict = {}


class Window(MainExt):
    """Stand-in for ApplicationWindow carrying only the attributes the methods touch."""

    def __init__(self, qmc):
        self.qmc = qmc
        self.eNumberSpinBox = Spin()
        self.pidcontrol = type('P', (), {'svSlider': None, 'svSync': 0, 'svMode': 0})()
        self.eventslidermin = [0, 0, 0, 0]
        self.eventslidermax = [100, 100, 100, 100]
        self.eventslidercoarse = [0, 0, 0, 0]
        self.eventquantifiermin = [0, 0, 0, 0]
        self.eventquantifiermax = [100, 100, 100, 100]
        self.eventquantifiercoarse = [0, 0, 0, 0]
        self.eventquantifieractive = [0, 0, 0, 0]
        self.eventquantifiersource = [0, 0, 0, 0]
        self.eventquantifierSV = [0, 0, 0, 0]
        self.eventquantifieraction = [0, 0, 0, 0]
        self.eventsliderBernoulli = [0, 0, 0, 0]
        self.eventsliderfactors = [1.0, 1.0, 1.0, 1.0]
        self.eventslideroffsets = [0.0, 0.0, 0.0, 0.0]
        self.eventquantifierlinspaces = [None] * 4
        self.eventquantifierthresholdfine = .5
        self.eventquantifierthresholdmed = .5
        self.eventquantifierthresholdcoarse = .5
        self.lastdigitizedvalue = [None] * 4
        self.lastdigitizedtemp = [None] * 4
        self.extraeventsactionslastvalue = [None] * 4
        self.block_quantification_sampling_ticks = [0] * 4
        self.sampling_ticks_to_block_quantifiction = 4
        self.establishQuantifiedEventSignal = Emitter(self._on_quantified)
        self.quantified_log = []
        self.sample_index = 0

    def _on_quantified(self, event_type, event_value):
        # mirrors establishQuantifiedEventSlot without the GUI parts (moveslider, fireslideraction)
        self.quantified_log.append([self.sample_index, event_type, event_value])
        if self.qmc.flagstart:
            evalue = float2float((event_value + 10.0) / 10.0)
            self.qmc.addEvent(self.sample_index, event_type, 'Q', evalue)

    def changeEventNumber(self, _=0):
        pass  # UI only: minieditor selection

    def compute_linespaces(self):
        for n in range(4):
            self.eventquantifierlinspaces[n] = self.computeLinespace(n)


def lcg(seed):
    state = seed & 0xFFFFFFFF
    while True:
        state = (1664525 * state + 1013904223) & 0xFFFFFFFF
        yield state / 2**32


def run_or_error(fn):
    try:
        return fn()
    except Exception as e:  # record the failure mode instead of aborting the generator
        return {'error': type(e).__name__}


out = {}

# ---------------------------------------------------------------- linspace / digitize
slider_ranges = [(0, 100), (0, 95), (10, 100), (3, 47), (0, 1000), (-20, 30), (5, 5)]
quant_ranges = [(0, 100), (20, 80), (0, 10), (0, 1), (35, 60), (-5, 5)]
coarses = [0, 1, 2]
linspace_cases = []
digitize_cases = []
for (smin, smax) in slider_ranges:
    for (qmin, qmax) in quant_ranges:
        for coarse in coarses:
            w = Window(QmcStub())
            w.eventslidermin[0], w.eventslidermax[0] = smin, smax
            w.eventquantifiermin[0], w.eventquantifiermax[0] = qmin, qmax
            w.eventquantifiercoarse[0] = coarse
            case = {'slider_min': smin, 'slider_max': smax, 'q_min': qmin, 'q_max': qmax, 'coarse': coarse}
            ls = run_or_error(lambda: w.computeLinespace(0))
            if isinstance(ls, dict):
                case['linspace'] = ls
                linspace_cases.append(case)
                continue
            values = [float(x) for x in ls]
            case['linspace'] = values
            linspace_cases.append(case)
            # digitize probes: a grid, every bin edge, and midpoints between edges
            probes = [-7.25 + 2.37 * k for k in range(0, 60)]
            probes += values
            probes += [(a + b) / 2 for a, b in zip(values, values[1:])] if len(values) > 1 else []
            probes += [qmin - 1e-9, qmax + 1e-9, qmax, qmin]
            res = []
            for p in probes:
                res.append([float(p), run_or_error(lambda p=p: w.digitize(p, ls, coarse, 0))])
            digitize_cases.append({'slider_min': smin, 'slider_max': smax, 'q_min': qmin, 'q_max': qmax,
                                   'coarse': coarse, 'pairs': res})
out['linspace'] = linspace_cases
out['digitize'] = digitize_cases

# ---------------------------------------------------------------- process_active_quantifiers
def curve(seed, n, base, amp):
    g = lcg(seed)
    vals = []
    for k in range(n):
        noise = next(g) - 0.5
        v = base + 0.9 * k + amp * math.sin(k / 7.0) + 3.0 * noise
        if k % 23 == 5:
            v = -1.0  # error value
        vals.append(round(v, 2))
    return vals


quant_scenarios = [
    # (name, ch0 cfg, ch1 cfg)
    ('pv_fine_src0', dict(qmin=0, qmax=100, coarse=0, smin=0, smax=100, sv=0, source=0, block=0),
     dict(qmin=20, qmax=80, coarse=0, smin=0, smax=100, sv=0, source=1, block=0)),
    ('pv_coarse10', dict(qmin=0, qmax=100, coarse=1, smin=0, smax=100, sv=0, source=0, block=0),
     dict(qmin=0, qmax=100, coarse=1, smin=0, smax=100, sv=0, source=1, block=2)),
    ('sv_coarse5', dict(qmin=0, qmax=100, coarse=2, smin=0, smax=100, sv=1, source=0, block=0),
     dict(qmin=10, qmax=90, coarse=2, smin=0, smax=95, sv=1, source=1, block=0)),
    ('pv_block_initial', dict(qmin=0, qmax=100, coarse=0, smin=10, smax=100, sv=0, source=0, block=3),
     dict(qmin=0, qmax=50, coarse=0, smin=10, smax=60, sv=0, source=1, block=5)),
    ('sv_mixed', dict(qmin=35, qmax=60, coarse=0, smin=0, smax=47, sv=1, source=0, block=0),
     dict(qmin=-5, qmax=5, coarse=2, smin=-20, smax=30, sv=1, source=1, block=0)),
]
quant_cases = []
for name, c0, c1 in quant_scenarios:
    w = Window(QmcStub())
    chans = [c0, c1]
    for ch, c in enumerate(chans):
        w.eventquantifieractive[ch] = 1
        w.eventquantifiersource[ch] = c['source']
        w.eventquantifierSV[ch] = c['sv']
        w.eventquantifiermin[ch] = c['qmin']
        w.eventquantifiermax[ch] = c['qmax']
        w.eventquantifiercoarse[ch] = c['coarse']
        w.eventslidermin[ch] = c['smin']
        w.eventslidermax[ch] = c['smax']
        w.block_quantification_sampling_ticks[ch] = c['block']
    w.compute_linespaces()
    t1 = curve(11, 160, 60.0, 15.0)
    t2 = curve(29, 160, 70.0, 12.0)
    for k in range(160):
        w.sample_index = k
        w.qmc.timex.append(float(k))
        w.qmc.temp1.append(t1[k])
        w.qmc.temp2.append(t2[k])
        w.process_active_quantifiers()
    quant_cases.append({
        'name': name,
        'channels': chans,
        'temp1': t1,
        'temp2': t2,
        'emitted': w.quantified_log,
        'last_digitized_value': w.lastdigitizedvalue,
        'last_digitized_temp': w.lastdigitizedtemp,
        'last_action_value': w.extraeventsactionslastvalue,
        'final_events': [[t, e, v] for t, e, v in zip(w.qmc.specialevents, w.qmc.specialeventstype,
                                                       w.qmc.specialeventsvalue)],
    })
out['quantifier_runs'] = quant_cases

# ---------------------------------------------------------------- clusterEvents
def make_events(seed, n):
    g = lcg(seed)
    events = []
    for j in range(n):
        t = int(next(g) * 300) - (3 if next(g) < 0.05 else 0)
        etype = int(next(g) * 5)  # 0..4 (4 = none)
        value = [2.0, 3.1, 5.5, 11.0, 0.0][int(next(g) * 5)]
        events.append([t, etype, value, f's{j}'])
    return events


def load_events(w, events):
    qmc = w.qmc
    qmc.specialevents = [e[0] for e in events]
    qmc.specialeventstype = [e[1] for e in events]
    qmc.specialeventsvalue = [e[2] for e in events]
    qmc.specialeventsStrings = [e[3] for e in events]


def dump_events(w):
    qmc = w.qmc
    return [[t, e, v, s] for t, e, v, s in zip(qmc.specialevents, qmc.specialeventstype,
                                                qmc.specialeventsvalue, qmc.specialeventsStrings)]


cluster_cases = []
cluster_inputs = [
    (1, 0, 1000), (2, 1, 1000), (3, 2, 500), (4, 3, 2000), (5, 0, 3000),
    (6, 1, 1500), (7, 2, 1000), (8, 3, 1000), (9, 0, 750), (10, 1, 250),
    (11, 2, 1000), (12, 3, 4000), (13, 0, 1000), (14, 1, 1000), (15, 2, 1000),
]
for seed, tp, delay in cluster_inputs:
    n = 6 + (seed * 7) % 30
    events = make_events(seed, n)
    # single type clustering
    w = Window(QmcStub())
    w.qmc.delay = delay
    load_events(w, events)
    w.clusterEventsType(tp)
    single = dump_events(w)
    # all types, as clusterEvents(False) does
    w2 = Window(QmcStub())
    w2.qmc.delay = delay
    load_events(w2, events)
    w2.eventquantifieractive = [1, 1, 1, 1]
    w2.clusterEvents(False)
    cluster_cases.append({'events': events, 'delay': delay, 'tp': tp,
                          'after_type': single, 'after_all': dump_events(w2)})
# deterministic hand-picked edge case: first event of a type never marks the previous kept one
cluster_cases.append({'events': [[10, 0, 2.0, 'a'], [11, 0, 3.0, 'b'], [12, 0, 3.0, 'c'], [14, 0, 5.0, 'd'],
                                 [40, 1, 2.0, 'e'], [41, 0, 4.0, 'f'], [90, 0, 4.0, 'g']],
                      'delay': 1000, 'tp': 0,
                      'after_type': None, 'after_all': None})
w = Window(QmcStub())
w.qmc.delay = 1000
ev = cluster_cases[-1]['events']
load_events(w, ev)
w.clusterEventsType(0)
cluster_cases[-1]['after_type'] = dump_events(w)
w = Window(QmcStub())
w.qmc.delay = 1000
load_events(w, ev)
w.eventquantifieractive = [1, 1, 1, 1]
w.clusterEvents(False)
cluster_cases[-1]['after_all'] = dump_events(w)
out['cluster'] = cluster_cases

# ---------------------------------------------------------------- calcEventValue
calc_cases = []
for (factor, offset, bern, smin, smax, value) in [
        (1.0, 0.0, 0, 0, 100, 37.5), (-0.5, 10.0, 0, 0, 100, 20.0), (2.0, -3.0, 1, 10, 100, 55.0),
        (0.25, 1.5, 1, 0, 100, 100.0), (1.0, 0.0, 1, 0, 100, 0.0), (3.0, 0.0, 1, 5, 5, 5.0),
        (1.0, 0.0, 1, 10, 110, 30.0), (0.1, 0.0, 0, 0, 0, 12.0)]:
    w = Window(QmcStub())
    w.eventsliderfactors[0] = factor
    w.eventslideroffsets[0] = offset
    w.eventsliderBernoulli[0] = bern
    w.eventslidermin[0] = smin
    w.eventslidermax[0] = smax
    r = run_or_error(lambda: w.calcEventValue(0, value))
    calc_cases.append({'factor': factor, 'offset': offset, 'bernoulli': bern, 'min': smin, 'max': smax,
                       'value': value, 'result': r})
out['calc_event_value'] = calc_cases

# ---------------------------------------------------------------- string escapes and rounding
def enc(s):
    return codecs.unicode_escape_encode(str(s))[0].decode('utf8')


def dec(s):
    return codecs.unicode_escape_decode(s)[0]


strings = ['Air', 'Drum', '--', 'Ärger', 'a\\b', 'tab\there', 'new\nline', 'cr\rret', 'emoji \U0001F525',
           '\x7f', '– dash', 'quote"\'', '\x01ctl', 'mixed ü\\n\t', '', '\U00010000']
out['escape_encode'] = [[s, enc(s)] for s in strings]
out['escape_decode'] = [[e, dec(e)] for e in [enc(s) for s in strings] + [
    '\\u00e4x', '\\xe4', '\\101A', '\\d', 'plain', '\\\\', '\\U0001F525', '\\a\\b\\f\\v', '\\u2013']]
out['float2float'] = [[f, n, float2float(f, n)] for f in
                      [0.25, 0.35, 0.45, 2.5, 0.05, -0.25, 1.0005, 10.45, 0.15, 99.95, -0.04, 3.0, 1e-7,
                       12.345678, 0.5, 1.5, -2.5]
                      for n in [0, 1, 2]]

json.dump(out, sys.stdout, indent=1, sort_keys=True)
sys.stdout.write('\n')
