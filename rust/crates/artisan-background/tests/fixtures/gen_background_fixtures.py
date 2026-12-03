#!/usr/bin/env python3
"""Generates Python-reference fixtures for the artisan-background parity tests.

The reference values come from Artisan's own Python code. Methods are extracted
from artisanlib/canvas.py and artisanlib/pid_control.py by AST, and run on a fake
canvas with Qt, matplotlib and scipy stubbed. Only the numeric helpers from
artisanlib/util.py are imported (smooth_list, computeDeltas, fill_gaps).

Usage:
    python3 gen_background_fixtures.py ARTISAN_SRC PROFILE_ALOG OUT_JSON
"""

import ast
import functools
import json
import logging
import math
import random
import re
import sys
import types
import typing
from unittest.mock import MagicMock

import numpy

SRC, PROFILE, OUT = sys.argv[1], sys.argv[2], sys.argv[3]

for _m in ['PyQt6', 'PyQt6.QtCore', 'PyQt6.QtGui', 'PyQt6.QtWidgets', 'PyQt6.QtSvg', 'PyQt6.QtNetwork',
           'PyQt6.QtMultimedia', 'PyQt6.QtPrintSupport', 'PyQt6.QtSerialPort', 'PyQt6.QtBluetooth',
           'matplotlib', 'matplotlib.colors', 'matplotlib.pyplot', 'scipy', 'scipy.signal', 'scipy.interpolate']:
    sys.modules[_m] = MagicMock()
sys.path.insert(0, SRC)
import artisanlib.util as U  # noqa: E402

LOG = []
RNG = random.Random(20261201)


class Obj:
    pass


class QApplicationStub:
    @staticmethod
    def translate(ctx, text, *a):
        return text

    @staticmethod
    def beep():
        LOG.append(('beep',))


class TimeStub:
    @staticmethod
    def sleep(_s):
        pass


def base_namespace():
    ns = {
        'numpy': numpy, 'math': math, 'functools': functools, 'logging': logging, 'sys': sys,
        'libtime': TimeStub, 'QApplication': QApplicationStub,
        'stringfromseconds': lambda s, *a, **k: f'{float(s):.3f}',
        'timearray2index': U.timearray2index, 'fill_gaps': U.fill_gaps, 'smooth_list': U.smooth_list,
        'computeDeltas': U.computeDeltas,
        'events_internal_to_external_value': U.events_internal_to_external_value,
        '_log': logging.getLogger('background-fixtures'),
    }
    for name in ['Any', 'Sequence', 'Final', 'Literal', 'cast', 'TYPE_CHECKING', 'Callable']:
        ns[name] = getattr(typing, name)
    return ns


def extract(path, class_name, names, ns):
    """Compiles the named methods of class_name from path into ns and returns them."""
    src = open(path, encoding='utf-8').read()
    tree = ast.parse(src, filename=path)
    cls = next(n for n in tree.body if isinstance(n, ast.ClassDef) and n.name == class_name)
    found = {}
    for node in cls.body:
        if isinstance(node, ast.FunctionDef) and node.name in names:
            # drop the staticmethod decorator: the functions are attached as plain attributes
            node.decorator_list = [d for d in node.decorator_list
                                   if not (isinstance(d, ast.Name) and d.id == 'staticmethod')]
            exec(compile(ast.Module(body=[node], type_ignores=[]), path, 'exec'), ns)
            found[node.name] = ns[node.name]
    missing = set(names) - set(found)
    assert not missing, f'missing {missing} in {class_name}'
    return found


CANVAS = f'{SRC}/artisanlib/canvas.py'
PIDC = f'{SRC}/artisanlib/pid_control.py'
CANVAS_NAMES = ['timealign', 'movebackground', 'updateReplayedBackgroundEvents', 'playbackevent', 'playbackdrop',
                'updateProjection', 'backgroundBTat', 'backgroundSmoothedBTat', 'backgroundETat',
                'backgroundSmoothedETat', 'backgroundXTat', 'timetemparray2temp',
                'eventsInternal2ExternalValue', 'recomputeDeltas']
CANVAS_FNS = extract(CANVAS, 'tgraphcanvas', CANVAS_NAMES, base_namespace())
PID_FNS = extract(PIDC, 'PIDcontrol', ['smooth_sv', 'calcSV'], base_namespace())
FUJI_FNS = extract(PIDC, 'FujiPID', ['calcSV'], base_namespace())


def attach(obj, fns):
    for name, f in fns.items():
        if name in ('timetemparray2temp', 'eventsInternal2ExternalValue'):
            setattr(obj, name, f)  # staticmethods: no self
        else:
            setattr(obj, name, types.MethodType(f, obj))


def clean(x):
    # NaN is written as the string "NaN"; null is reserved for Python None
    if isinstance(x, float) and math.isnan(x):
        return 'NaN'
    if isinstance(x, dict):
        return {k: clean(v) for k, v in x.items()}
    if isinstance(x, (list, tuple, numpy.ndarray)):
        return [clean(v) for v in x]
    if isinstance(x, numpy.floating):
        return clean(float(x))
    if isinstance(x, numpy.integer):
        return int(x)
    return x


# ---------------------------------------------------------------- aw / canvas fakes

class Aw(Obj):
    def __init__(self):
        self.messagelabel = Obj()
        self._label = ''
        self.messagelabel.text = lambda: self._label
        self.fujipid = Obj()
        self.fujipid.replay = lambda s: LOG.append(('fuji', s))
        self.qmc = None

    def sendmessage(self, msg, style=None):
        LOG.append(('message', msg, style))
        self._label = msg

    def clearMessageLine(self, style=None):
        LOG.append(('clear',))
        self._label = ''

    def moveslider(self, k, v):
        LOG.append(('moveslider', k, v))

    def sliderReleased(self, k, force=False):
        LOG.append(('release', k))

    def fireslideraction_internal(self, k, v):
        LOG.append(('fire', k, v))


def make_canvas(d, bg):
    """A fake tgraphcanvas holding the background arrays from bg (a dict of python lists)."""
    q = Obj()
    q.aw = Aw()
    q.aw.qmc = q
    q.timeB = list(bg['timeB'])
    q.temp1B = list(bg['temp1B'])
    q.temp2B = list(bg['temp2B'])
    q.stemp1B = list(bg['stemp1B'])
    q.stemp2B = list(bg['stemp2B'])
    q.extratimexB = [list(x) for x in bg['extratimexB']]
    q.temp1BX = [list(x) for x in bg['temp1BX']]
    q.temp2BX = [list(x) for x in bg['temp2BX']]
    q.stemp1BX = [list(x) for x in bg['stemp1BX']]
    q.stemp2BX = [list(x) for x in bg['stemp2BX']]
    q.timeindexB = list(bg['timeindexB'])
    q.backgroundprofile_moved_x = 0
    q.backgroundprofile_moved_y = 0
    q.background = True
    q.backgroundShowFullflag = False
    q.backgroundPlaybackEvents = False
    q.replayedBackgroundEvents = set()
    q.beepedBackgroundEvents = set()
    q.Betypesf = lambda t: 'B'
    q.etypesf = lambda t: 'E'
    q.eventsvalues = lambda v: 'v'
    q.timeclock = Obj()
    q.timeclock.elapsedMilli = lambda: 0.0
    q.swapETBT = False
    q.device = 0
    q.ramp_lookahead = 0
    q.detectBackgroundEventTime = 20
    q.DeltaETfunction = ''
    q.DeltaBTfunction = ''
    q.eval_math_expression_RT = None
    q.deltaETfilter = 7
    q.deltaBTfilter = 7
    q.deltaETspan = 20
    q.deltaBTspan = 20
    q.deltaETsamples = 20
    q.deltaBTsamples = 20
    q.polyfitRoRcalc = False
    q.median_filter_factor_RoR = 3
    q.filterDropOuts = True
    q.flagon = False
    q.RoRlimitFlag = True
    q.RoRlimitm = -10
    q.RoRlimit = 45
    q.maxRoRlimit = 170
    q.adderror = lambda *a, **k: LOG.append(('error',))
    q.redraw_keep_view = lambda *a, **k: None
    q.updateBackground = lambda *a, **k: None
    q.moveBackgroundAnnoPositionsX = lambda *a, **k: None  # UI annotations, not ported
    q.moveBackgroundAnnoPositionsY = lambda *a, **k: None
    attach(q, CANVAS_FNS)
    return q


def set_fg(q, fg):
    q.timex = list(fg['timex'])
    q.timeindex = list(fg['timeindex'])
    q.temp1 = list(fg['temp1'])
    q.temp2 = list(fg['temp2'])
    q.ctemp1 = list(fg['ctemp1'])
    q.ctemp2 = list(fg['ctemp2'])
    q.flagstart = fg['flagstart']
    q.specialevents = list(fg.get('specialevents', []))
    q.specialeventstype = list(fg.get('specialeventstype', []))
    q.specialeventsvalue = list(fg.get('specialeventsvalue', []))


# ---------------------------------------------------------------- background build (loadbackground replica)

def build_background(path):
    """Loads the background like Artisan's loadbackground and returns python arrays."""
    import ast as _ast
    d = _ast.literal_eval(open(path, encoding='utf-8').read())
    tb = list(d['timex'])
    t1 = list(d['temp1'])
    t2 = list(d['temp2'])
    n = min(len(tb), len(t1), len(t2))
    tb, t1, t2 = tb[:n], t1[:n], t2[:n]
    tbx = [list(x[:n]) for x in d.get('extratimex', [])]
    t1x = [list(x[:n]) for x in d.get('extratemp1', [])]
    t2x = [list(x[:n]) for x in d.get('extratemp2', [])]
    ne = min(len(tbx), len(t1x), len(t2x))
    tbx, t1x, t2x = tbx[:ne], t1x[:ne], t2x[:ne]
    for c in range(ne):
        if len(tbx[c]) != n:
            tbx[c] = tb[:]
        t1x[c] = t1x[c] + [-1] * (n - len(t1x[c]))
        t2x[c] = t2x[c] + [-1] * (n - len(t2x[c]))
    ti = [max(-1, min(v, n - 1)) if i == 0 else max(0, min(v, n - 1)) for i, v in enumerate(d['timeindex'])]
    ti = ti + [0] * (8 - len(ti))

    # settings of canvas.py defaults
    curvefilter, median, optimal, filt, fill = 3, 5, False, True, True
    decay = not optimal
    tb_lin = numpy.linspace(tb[0], tb[-1], len(tb))
    t1f = U.fill_gaps(t1) if fill else t1
    t2f = U.fill_gaps(t2) if fill else t2
    stemp1 = U.smooth_list(tb, t1f, window_len=curvefilter, decay_smoothing=decay, a_lin=tb_lin,
                           medfilt_factor=median, filter_dropouts=filt)
    stemp2 = U.smooth_list(tb, t2f, window_len=curvefilter, decay_smoothing=decay, a_lin=tb_lin,
                           medfilt_factor=median, filter_dropouts=filt)
    stemp1x, stemp2x = [], []
    for c in range(ne):
        tx = tbx[c]
        tx_lin = numpy.linspace(tx[0], tx[-1], len(tx))
        a = U.fill_gaps(t1x[c]) if fill else t1x[c]
        b = U.fill_gaps(t2x[c]) if fill else t2x[c]
        stemp1x.append(U.smooth_list(tx, a, window_len=curvefilter, decay_smoothing=decay, a_lin=tx_lin,
                                     medfilt_factor=median, filter_dropouts=filt))
        stemp2x.append(U.smooth_list(tx, b, window_len=curvefilter, decay_smoothing=decay, a_lin=tx_lin,
                                     medfilt_factor=median, filter_dropouts=filt))
    bg = dict(timeB=tb, temp1B=t1, temp2B=t2, stemp1B=list(stemp1), stemp2B=list(stemp2),
              extratimexB=tbx, temp1BX=t1x, temp2BX=t2x, stemp1BX=stemp1x, stemp2BX=stemp2x,
              timeindexB=ti, specialevents=d['specialevents'], specialeventstype=d['specialeventstype'],
              specialeventsvalue=d['specialeventsvalue'], samplinginterval=d.get('samplinginterval'))
    # deltas through the real recomputeDeltas
    q = make_canvas(d, bg)
    rstart = min(ti[0] + 10, len(tb) - 1) if ti[0] > -1 else -1
    d1, d2 = q.recomputeDeltas(tb, rstart, ti[6], stemp1, stemp2, optimalSmoothing=optimal,
                               timex_lin=tb_lin, deltaETsamples=20, deltaBTsamples=20)
    bg['delta1B'] = d1
    bg['delta2B'] = d2
    return bg


# ---------------------------------------------------------------- case generators

def lookup_cases(bg):
    cases = []
    tb = bg['timeB']
    for _ in range(120):
        s = round(RNG.uniform(tb[0] - 5, tb[-1] + 5), 3)
        if RNG.random() < 0.1:
            s = tb[RNG.randrange(len(tb))]  # exact sample times
        cases.append({'seconds': s, 'relative': RNG.random() < 0.5})
    return cases


def random_fg(n):
    timex = [i * 1.0 for i in range(n)]
    base = 120.0
    t1, t2 = [], []
    a, b = base, base - 5
    for _ in range(n):
        a += RNG.uniform(-0.6, 1.2)
        b += RNG.uniform(-0.4, 1.0)
        t1.append(round(a, 3))
        t2.append(round(b, 3))
    charge = RNG.choice([-1, RNG.randrange(0, max(1, n // 3))])
    ti = [charge, 0, 0, 0, 0, 0, 0, 0]
    if charge > -1 and RNG.random() < 0.5:
        ti[6] = RNG.randrange(charge + 1, n) if charge + 1 < n else 0
    return dict(timex=timex, timeindex=ti, temp1=t1, temp2=t2, ctemp1=list(t1), ctemp2=list(t2),
                flagstart=RNG.random() < 0.8)


def align_cases(bg):
    cases = []
    for _ in range(60):
        n = RNG.randint(50, 200)
        fg = random_fg(n)
        fg['timeindex'][0] = RNG.choice([-1, RNG.randrange(0, n)])
        fg['timeindex'][6] = RNG.choice([0, RNG.randrange(1, n)]) if fg['timeindex'][0] > -1 else 0
        for k in (1, 2, 3, 4, 5):
            fg['timeindex'][k] = RNG.choice([0, RNG.randrange(1, n)])
        bti = list(bg['timeindexB'])
        bti[0] = RNG.choice([-1, bti[0], RNG.randrange(0, len(bg['timeB']))])
        for k in (1, 2, 3, 4, 5, 6):
            bti[k] = RNG.choice([0, RNG.randrange(1, len(bg['timeB']))])
        cases.append(dict(fg=fg, bti=bti, align_event=RNG.randint(0, 7),
                          show_full=RNG.random() < 0.5))
    return cases


def move_cases():
    out = []
    for _ in range(40):
        out.append(dict(direction=RNG.choice(['up', 'down', 'left', 'right']), step=RNG.randint(-30, 30)))
    return out


def playback_cases(bg):
    cases = []
    lt = len(bg['timeB'])
    for _ in range(150):
        n = RNG.randint(60, 150)
        fg = random_fg(n)
        fg['timeindex'][6] = 0
        k = RNG.randint(0, 6)
        fg['specialevents'] = sorted(RNG.randrange(n) for _ in range(k))
        fg['specialeventstype'] = [RNG.randint(0, 3) for _ in range(k)]
        fg['specialeventsvalue'] = [round(RNG.uniform(-3, 14), 3) for _ in range(k)]
        tp = RNG.choice([None, RNG.randrange(n)])
        m = RNG.randint(0, 8)
        idxs = sorted(RNG.randrange(400) for _ in range(m))
        bti = list(bg['timeindexB'])
        bti[6] = RNG.choice([0, bti[6]])
        events = []
        for j, ix in enumerate(idxs):
            et = RNG.choice([0, 1, 2, 3, 3, 3, 4])
            val = round(RNG.choice([RNG.uniform(-3, 14), RNG.uniform(-1, 1)]), 3)
            text = f'ev{j}' + ('::SV' if RNG.random() < 0.2 else '')
            events.append(dict(index=ix, etype=et, value=val, text=text))
        replayed = [j for j in range(m) if RNG.random() < 0.2]
        beeped = [j for j in range(m) if RNG.random() < 0.2]
        cfg = dict(replay_type=RNG.randint(0, 4), playback_enabled=RNG.random() < 0.8,
                   playback=[RNG.random() < 0.7 for _ in range(4)],
                   ramp=[RNG.random() < 0.6 for _ in range(4)],
                   aid=[RNG.random() < 0.6 for _ in range(4)],
                   reproduce=RNG.random() < 0.7, reproduce_beep=RNG.random() < 0.5,
                   detect=RNG.choice([20, 5, 30]), lookahead=RNG.choice([0, 1, 2, 5]),
                   fuji=RNG.random() < 0.5, auto_charge=RNG.random() < 0.5,
                   delay=RNG.choice([1000, 2000]))
        now = round(RNG.uniform(-5, 400), 3)
        cases.append(dict(fg=fg, tp=tp, bti=bti, events=events, replayed=replayed, beeped=beeped,
                          cfg=cfg, now=now, label_showing=RNG.random() < 0.5))
    return cases


def run_playback(bg, case):
    q = make_canvas(None, bg)
    fg = case['fg']
    set_fg(q, fg)
    q.TPalarmtimeindex = case['tp']
    q.timeindexB = list(case['bti'])
    q.backgroundEvents = [e['index'] for e in case['events']]
    q.backgroundEtypes = [e['etype'] for e in case['events']]
    q.backgroundEvalues = [e['value'] for e in case['events']]
    q.backgroundEStrings = [e['text'] for e in case['events']]
    c = case['cfg']
    q.replayType = c['replay_type']
    q.backgroundPlaybackEvents = c['playback_enabled']
    q.specialeventplayback = c['playback']
    q.specialeventplaybackramp = c['ramp']
    q.specialeventplaybackaid = c['aid']
    q.backgroundReproduce = c['reproduce']
    q.backgroundReproduceBeep = c['reproduce_beep']
    q.detectBackgroundEventTime = c['detect']
    q.ramp_lookahead = c['lookahead']
    q.device = 0 if c['fuji'] else 1
    q.autoChargeFlag = c['auto_charge']
    q.delay = c['delay']
    q.timeclock.elapsedMilli = lambda: case['now']
    q.replayedBackgroundEvents = set(case['replayed'])
    q.beepedBackgroundEvents = set(case['beeped'])
    q.aw.fujipid.replay = lambda s: LOG.append(('fuji', s))
    q.aw._label = '> shown' if case['label_showing'] else ''
    del LOG[:]
    q.playbackevent()
    entries = list(LOG)
    actions = []
    i = 0
    while i < len(entries):
        e = entries[i]
        if e[0] == 'beep':
            actions.append({'kind': 'beep'})
        elif e[0] == 'message':
            ev = int(re.search(r'ev(\d+)', e[1]).group(1))
            timed = float(re.search(r'<b>([-\d.]+)</b>', e[1]).group(1))
            actions.append({'kind': 'message', 'event': ev, 'timed': timed,
                            'transparent': 'transparent' in e[2]})
        elif e[0] == 'fuji':
            actions.append({'kind': 'pid', 'event': int(re.search(r'ev(\d+)', e[1]).group(1))})
        elif e[0] == 'moveslider':
            nxt = entries[i + 1]
            if nxt[0] == 'release':
                actions.append({'kind': 'slider', 'slider': e[1], 'value': int(e[2])})
                i += 1
            elif nxt[0] == 'fire':
                actions.append({'kind': 'ramp', 'slider': e[1], 'value': float(nxt[2])})
                i += 1
        elif e[0] == 'clear':
            actions.append({'kind': 'clear'})
        elif e[0] == 'error':
            actions.append({'kind': 'error'})
        i += 1
    return dict(actions=actions, replayed=sorted(q.replayedBackgroundEvents),
                beeped=sorted(q.beepedBackgroundEvents))


DROP_RNG = random.Random(20261202)  # separate stream: the other sections stay as they were
DROP_CATEGORIES = ['time', 'bt', 'et', 'off', 'no_bg_drop', 'no_charge', 'drop_set', 'auto_drop_done',
                   'not_recording', 'early', 'tp_missing']


def drop_cases(bg):
    """Cases for playbackdrop, grouped by category (the category is the generator's intent).

    `now` is the time of the newest sample (timeclock.elapsed in Python). The foreground timex is
    one sample per second. The background DROP index is drawn from the profile, and the foreground
    temperatures start near the background's at that index, so the BT and ET checks go both ways.
    """
    R = DROP_RNG
    lt = len(bg['timeB'])
    cases = []
    for cat in DROP_CATEGORIES:
        for _ in range(24):
            charge = R.randint(0, 30)
            if cat == 'early':
                n = R.randint(charge + 2, charge + 240)  # not more than 4 min after CHARGE
            else:
                n = R.randint(charge + 245, charge + 400)
            bti = list(bg['timeindexB'])
            bti_drop = R.randint(1, min(lt - 1, 600))
            if cat == 'no_bg_drop':
                bti_drop = 0
            bti[6] = bti_drop
            # the background's values at its DROP: the foreground starts close to them
            ref_bt = bg['stemp2B'][bti_drop] if bti_drop > 0 else 120.0
            ref_et = bg['stemp1B'][bti_drop] if bti_drop > 0 else 120.0
            timex = [float(i) for i in range(n)]
            t1, t2 = [], []
            a, b = ref_et + R.uniform(-8, 8), ref_bt + R.uniform(-8, 8)
            for _ in range(n):
                a += R.uniform(-0.6, 1.2) * 0.2
                b += R.uniform(-0.4, 1.0) * 0.2
                t1.append(round(a, 3))
                t2.append(round(b, 3))
            # a None reading at the newest sample now and then
            if R.random() < 0.1:
                t1[-1] = None
            if R.random() < 0.1:
                t2[-1] = None
            ti = [charge, 0, 0, 0, 0, 0, 0, 0]
            if cat == 'no_charge':
                ti[0] = -1
            if cat == 'drop_set':
                ti[6] = R.randint(charge + 1, n - 1)
            if cat in ('bt', 'et', 'tp_missing'):
                tp = R.choice([None, 0, R.randrange(1, n), R.randrange(1, n), R.randrange(1, n)])
            else:
                tp = R.randrange(1, n)
            if cat == 'tp_missing':
                tp = R.choice([None, 0])
            auto = R.choice([-1, 5]) if cat == 'auto_drop_done' else 0
            on = cat != 'off'
            rt = {'time': 0, 'bt': 1, 'et': 2}.get(cat, R.choice([0, 1, 2]))
            if cat == 'tp_missing':
                rt = R.choice([1, 2])  # BT or ET: the turning point is what is missing
            # by time: the newest sample is around the background's DROP time
            now = round(bg['timeB'][bti_drop] + R.uniform(-30, 30), 3) if bti_drop > 0 else round(R.uniform(0, n), 3)
            if cat == 'time' and R.random() < 0.5:
                now = round(R.uniform(0, n + 60), 3)
            fg = dict(timex=timex, timeindex=ti, temp1=t1, temp2=t2, ctemp1=list(t1), ctemp2=list(t2),
                      flagstart=cat != 'not_recording', specialevents=[], specialeventstype=[],
                      specialeventsvalue=[])
            cases.append(dict(category=cat, fg=fg, tp=tp, bti=bti, events=[], now=now,
                              auto_drop_idx=auto, on=on, rt=rt))
    return cases


def run_playback_drop(bg, case):
    q = make_canvas(None, bg)
    fg = case['fg']
    set_fg(q, fg)
    q.TPalarmtimeindex = case['tp']
    q.timeindexB = list(case['bti'])
    q.autoDropIdx = case['auto_drop_idx']
    q.replayDropType = case['rt']
    q.backgroundPlaybackDROP = case['on']
    q.playbackdrop_min_roasttime = 4 * 60
    q.timeclock.elapsed = lambda: case['now'] * 1000.0
    q.markDropSignal = Obj()
    q.markDropSignal.emit = lambda noaction: LOG.append(('drop', noaction))
    del LOG[:]
    # the call site in sample_processing (canvas.py:5151-5155)
    if q.flagstart and q.backgroundPlaybackDROP and (q.timeindex[0] > -1 or q.timeindexB[0] < 0):
        q.playbackdrop()
    assert not any(e[0] == 'error' for e in LOG), 'playbackdrop raised for a generated case'
    triggered = any(e[0] == 'drop' for e in LOG)
    return dict(triggered=triggered, index=q.autoDropIdx if triggered else None)


def run_update_replayed(bg, case):
    q = make_canvas(None, bg)
    set_fg(q, case['fg'])
    q.timeindexB = list(case['bti'])
    q.backgroundEvents = [e['index'] for e in case['events']]
    q.backgroundEtypes = [e['etype'] for e in case['events']]
    q.backgroundEvalues = [e['value'] for e in case['events']]
    q.backgroundEStrings = [e['text'] for e in case['events']]
    c = case['cfg']
    q.delay = c['delay']
    q.autoChargeFlag = c['auto_charge']
    q.timeclock.elapsedMilli = lambda: case['now']
    q.updateReplayedBackgroundEvents()
    return dict(replayed=sorted(q.replayedBackgroundEvents))


def run_projection(case):
    q = make_canvas(None, BG_BASE)
    q.ax = Obj()
    q.ax.get_xlim = lambda: (0.0, case['xlim_right'])
    q.l_BTprojection = Obj()
    q.l_BTprojection.set_data = lambda *a: None
    q.l_ETprojection = Obj()
    q.l_ETprojection.set_data = lambda *a: None
    q.projectDeltaFlag = False
    q.l_DeltaBTprojection = None  # RoR projections not ported
    q.l_DeltaETprojection = None
    q.DeltaBTflag = False
    q.DeltaETflag = False
    q.timex = list(case['timex'])
    q.timeindex = list(case['timeindex'])
    q.ctemp1 = list(case['ctemp1'])
    q.ctemp2 = list(case['ctemp2'])
    q.unfiltereddelta1_pure = list(case['delta1'])
    q.unfiltereddelta2_pure = list(case['delta2'])
    q.projectionmode = case['mode']
    q.deltaBTsamples = case['dbt']
    q.deltaETsamples = case['det']
    q.delay = case['delay']
    q.BTcurve = case['bt_visible']
    q.ETcurve = case['et_visible']
    sentinel = ['SENTINEL']
    q.BTprojection_tx = sentinel
    q.BTprojection_temp = sentinel
    q.ETprojection_tx = sentinel
    q.ETprojection_temp = sentinel
    q.updateProjection()
    def curve(tx, tmp):
        if tx is sentinel:
            return None
        return dict(tx=clean(list(tx)), temp=clean(list(tmp)))
    return dict(bt=curve(q.BTprojection_tx, q.BTprojection_temp),
                et=curve(q.ETprojection_tx, q.ETprojection_temp),
                errors=sum(1 for e in LOG if e[0] == 'error'))


def projection_cases():
    out = []
    for _ in range(100):
        n = RNG.randint(300, 420)
        interval = RNG.choice([1.0, 2.0])
        timex = [i * interval for i in range(n)]
        charge = RNG.choice([-1, RNG.randrange(0, n // 2)])
        ti = [charge, 0, 0, 0, 0, 0, 0, 0]
        if charge > -1 and RNG.random() < 0.1:
            ti[6] = n - 1
        c1 = [round(150.0 + i * 0.05 * RNG.uniform(0.5, 1.5), 3) for i in range(n)]
        c2 = [round(140.0 + i * 0.05 * RNG.uniform(0.5, 1.5), 3) for i in range(n)]
        d1 = [RNG.choice([0.0, round(RNG.uniform(-2, 20), 3)]) for _ in range(n)]
        d2 = [RNG.choice([0.0, round(RNG.uniform(-2, 20), 3)]) for _ in range(n)]
        # keep the RoR mostly positive so projections are exercised
        d1 = [max(x, 0.5) if RNG.random() < 0.8 else x for x in d1]
        d2 = [max(x, 0.5) if RNG.random() < 0.8 else x for x in d2]
        xlim = timex[-1] + RNG.uniform(-10, 600)
        out.append(dict(timex=timex, timeindex=ti, ctemp1=c1, ctemp2=c2, delta1=d1, delta2=d2,
                        xlim_right=xlim, mode=RNG.choice([0, 1]), dbt=RNG.randint(1, 30),
                        det=RNG.randint(1, 30), delay=interval * 1000,
                        bt_visible=RNG.random() < 0.8, et_visible=RNG.random() < 0.8))
    return out


def follow_cases(bg):
    out = []
    for _ in range(60):
        fg_ti = [RNG.choice([-1, 100]), 0, 0, 0, 0, 0, RNG.choice([0, 0, 400]), 0]
        if fg_ti[0] == -1:
            fg_ti[6] = 0
        seq = []
        tx = RNG.uniform(-10, 100)
        for _ in range(RNG.randint(5, 25)):
            seq.append(tx)
            tx += RNG.uniform(0.5, 6)
        out.append(dict(fg_timeindex=fg_ti, pid_source=RNG.randint(1, 6),
                        lookahead=RNG.randint(0, 20), sv_min=RNG.choice([0, 20]),
                        sv_max=RNG.choice([250, 300]), sv_value=RNG.uniform(50, 200),
                        smoothing=RNG.choice([0, 1, 3, 5]), seq=seq,
                        bg_timeindex=list(bg['timeindexB']),
                        swap=RNG.random() < 0.5))
    return out


def run_follow_pid(bg, case):
    q = make_canvas(None, bg)
    set_fg_from_follow(q, case)
    pid = Obj()
    pid.aw = Obj()
    pid.aw.qmc = q
    pid.svMode = 2
    pid.pidSource = case['pid_source']
    pid.svLookahead = case['lookahead']
    pid.svSliderMin = case['sv_min']
    pid.svSliderMax = case['sv_max']
    pid.svValue = case['sv_value']
    pid.sv_smoothing_factor = case['smoothing']
    pid.sv_decay_weights = None
    pid.previous_svs = []
    pid.externalPIDControl = lambda: 0
    attach(pid, PID_FNS)
    res = []
    for tx in case['seq']:
        res.append(clean(pid.calcSV(tx)))
    return res


def run_follow_fuji(bg, case):
    q = make_canvas(None, bg)
    set_fg_from_follow(q, case)
    q.swapETBT = case['swap']
    fuji = Obj()
    fuji.aw = Obj()
    fuji.aw.qmc = q
    fuji.lookahead = case['lookahead']
    attach(fuji, FUJI_FNS)
    return [clean(fuji.calcSV(tx)) for tx in case['seq']]


def set_fg_from_follow(q, case):
    q.timeindex = list(case['fg_timeindex'])
    q.timeindexB = list(case['bg_timeindex'])
    q.timex = [0.0]


# ---------------------------------------------------------------- main

def main():
    global BG_BASE
    BG_BASE = build_background(PROFILE)
    bg = BG_BASE  # events are randomised per case; the curves come from the profile
    out = {}
    out['profile'] = dict(
        timeB_len=len(bg['timeB']),
        timeindexB=bg['timeindexB'],
        stemp1B=clean(bg['stemp1B']), stemp2B=clean(bg['stemp2B']),
        delta1B=clean(bg['delta1B']), delta2B=clean(bg['delta2B']),
        stemp1BX=clean(bg['stemp1BX']), stemp2BX=clean(bg['stemp2BX']),
        samplinginterval=bg['samplinginterval'],
    )

    # lookups
    lk = lookup_cases(bg)
    q = make_canvas(None, bg)
    res = []
    n_extra = len(bg['extratimexB'])

    def sentinel(time, temp, s, rel):
        # classify python's -1 "no value" return (out of range or missing reading)
        off = bg['timeB'][bg['timeindexB'][0]] if (bg['timeindexB'][0] > -1 and rel) else 0
        t = s + off
        if t > time[-1] or t < time[0]:
            return True
        i = next(k for k, x in enumerate(time) if x >= t)
        return temp[i] is None or math.isnan(temp[i])

    def val(v, time, temp, s, rel):
        if v == -1 and sentinel(time, temp, s, rel):
            return None
        return clean(v)

    for c in lk:
        s, rel = c['seconds'], c['relative']
        res.append(dict(seconds=s, relative=rel,
                        bt=val(q.backgroundBTat(s, rel), bg['timeB'], bg['temp2B'], s, rel),
                        sbt=val(q.backgroundSmoothedBTat(s, rel), bg['timeB'], bg['stemp2B'], s, rel),
                        et=val(q.backgroundETat(s, rel), bg['timeB'], bg['temp1B'], s, rel),
                        set=val(q.backgroundSmoothedETat(s, rel), bg['timeB'], bg['stemp1B'], s, rel),
                        xt=[None if n // 2 >= n_extra else val(q.backgroundXTat(n, s, rel, False), bg['timeB'], bg['temp1BX'][n // 2] if n % 2 == 0 else bg['temp2BX'][n // 2], s, rel) for n in range(6)],
                        sxt=[None if n // 2 >= n_extra else val(q.backgroundXTat(n, s, rel, True), bg['timeB'], bg['stemp1BX'][n // 2] if n % 2 == 0 else bg['stemp2BX'][n // 2], s, rel) for n in range(6)]))
    out['lookups'] = res

    # align
    al = []
    for c in align_cases(bg):
        qa = make_canvas(None, bg)
        set_fg(qa, c['fg'])
        qa.timeindexB = list(c['bti'])
        qa.alignEvent = c['align_event']
        qa.backgroundShowFullflag = c['show_full']
        before = qa.timeB[0] if qa.timeB else 0.0
        qa.timealign(redraw=False)
        shift = qa.timeB[0] - before
        al.append(dict(fg=c['fg'], bti=c['bti'], align_event=c['align_event'], show_full=c['show_full'],
                       shift=clean(shift), time_sum=clean(sum(qa.timeB))))
    out['align'] = al

    # moves
    mv = []
    for c in move_cases():
        qm = make_canvas(None, bg)
        qm.movebackground(c['direction'], c['step'])
        def tot(arrs):
            return float(sum(sum(a) for a in arrs))
        mv.append(dict(direction=c['direction'], step=c['step'],
                       sums=dict(timeB=float(sum(qm.timeB)), temp1B=float(sum(qm.temp1B)),
                                 temp2B=float(sum(qm.temp2B)), stemp1B=float(sum(qm.stemp1B)),
                                 stemp2B=float(sum(qm.stemp2B)),
                                 extratimexB=tot(qm.extratimexB), temp1BX=tot(qm.temp1BX),
                                 temp2BX=tot(qm.temp2BX), stemp1BX=tot(qm.stemp1BX),
                                 stemp2BX=tot(qm.stemp2BX)),
                       first=[qm.timeB[0], qm.temp2B[0]], last=[qm.timeB[-1], qm.temp2B[-1]],
                       moved_x=qm.backgroundprofile_moved_x, moved_y=qm.backgroundprofile_moved_y))
    out['moves'] = mv

    # playback
    pb = []
    for c in playback_cases(bg):
        pb.append(dict(case=c, expected=run_playback(bg, c)))
    out['playback'] = pb

    # replayed-state update
    up = []
    for c in playback_cases(bg)[:100]:
        up.append(dict(case=c, expected=run_update_replayed(bg, c)))
    out['update_replayed'] = up

    # projections
    pj = []
    for c in projection_cases():
        pj.append(dict(case=c, expected=run_projection(c)))
    out['projection'] = pj

    # follow
    fl_pid, fl_fuji = [], []
    for c in follow_cases(bg):
        fl_pid.append(dict(case=c, expected=run_follow_pid(bg, c)))
        fl_fuji.append(dict(case=c, expected=run_follow_fuji(bg, c)))
    out['follow_pid'] = fl_pid
    out['follow_fuji'] = fl_fuji

    # playbackdrop (the background DROP replay)
    out['playback_drop'] = [dict(case=c, expected=run_playback_drop(bg, c)) for c in drop_cases(bg)]

    with open(OUT, 'w', encoding='utf-8') as fh:
        json.dump(clean(out), fh)
    print('wrote', OUT, {k: len(v) if hasattr(v, '__len__') else v for k, v in out.items()})


if __name__ == '__main__':
    main()
