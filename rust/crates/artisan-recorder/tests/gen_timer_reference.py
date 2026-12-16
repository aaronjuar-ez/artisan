#!/usr/bin/env python3
"""Reference results for artisan-recorder's CHARGE timer and TP mark, from Artisan's own code.

Usage: python3 -I gen_timer_reference.py <repo root> <out.json>

Five methods of tgraphcanvas in src/artisanlib/canvas.py are taken from the source by ast and run
unchanged:

  fireChargeTimer, markCharge   the CHARGE timer fire and the CHARGE toggle (canvas.py:13885, 14150)
  updateLCDtime                 the countdown shown on the LCD (canvas.py:5634)
  markTPTrigger, markTP         the external TP trigger and the TP mark (canvas.py:14307, 14314)

Qt, the app (self.aw), the sampling loop and the plotting are replaced by stubs. sample_processing
is not run: each scenario sets the state that the sampler would produce (readings, START, manual
CHARGE, STOP) and the Rust test replays the same operations through the Recorder API. Any exception
raised inside the extracted code is recorded and makes this script fail, because the code catches
its own exceptions.

Python 3 only, no numpy.
"""
import ast
import json
import math
import os
import sys

ROOT, OUT = sys.argv[1], sys.argv[2]
CANVAS = os.path.join(ROOT, 'src', 'artisanlib', 'canvas.py')

ERRORS = []
QT_TIMERS = []


class Any_:
    """Permissive stand-in for attributes of the app that the scenarios do not model."""

    def __getattr__(self, name):
        return Any_()

    def __call__(self, *a, **k):
        return Any_()

    def __getitem__(self, k):
        return Any_()

    def __iter__(self):
        return iter(())

    def __bool__(self):
        return False

    def __lt__(self, o):
        return False

    __le__ = __gt__ = __ge__ = __lt__

    def __eq__(self, o):
        return False

    def __ne__(self, o):
        return True

    def __hash__(self):
        return id(self)


class Signal:
    def __init__(self, name):
        self.name = name

    def emit(self, *a):
        pass


class Button:
    def __init__(self):
        self.flat = False

    def isFlat(self):
        return self.flat

    def setFlat(self, v):
        self.flat = bool(v)

    def startAnimation(self):
        pass

    def stopAnimation(self):
        pass


class AW:
    """Stub of the ApplicationWindow attributes that the extracted code reads."""

    def __init__(self, log):
        self.log = log
        self.buttonCHARGE = Button()
        self.sample_loop_running = True
        self.simulator = None
        self.kaleido = None
        self.eventslidervisibilities = [False] * 4
        self.setTimerColorSignal = Signal('setTimerColor')
        self.soundpopSignal = Signal('soundpop')
        self.arabicReshape = lambda s: s
        self.ntb = Any_()

    def sendmessage(self, m):
        self.log.append(('message', m))

    def eventactionx(self, *a):
        pass

    def onMarkMoveToNext(self, *a):
        pass

    def __getattr__(self, name):
        # the PID, sliders and the rest of the app are not modelled
        if name.startswith('__'):
            raise AttributeError(name)
        return Any_()

    openPropertiesSignal = Signal('openProperties')


class Clock:
    def __init__(self, t):
        self.t = t

    def elapsedMilli(self):
        return self.t


class QApplication:
    @staticmethod
    def translate(ctx, text, *a):
        return text


class QTimer:
    @staticmethod
    def singleShot(ms, fn):
        QT_TIMERS.append((ms, fn))


class _Log:
    def debug(self, *a):
        pass

    def info(self, *a):
        pass

    def exception(self, *a):
        ERRORS.append(repr(a))


def is_proper_temp(x):
    # util.is_proper_temp without numpy
    return x is not None and not (isinstance(x, float) and math.isnan(x)) and x not in [0, -1, float('-inf'), float('inf')]


def stringfromseconds(seconds, leadingzero=True):
    return '%02d:%02d' % divmod(int(math.floor(seconds + 0.5)), 60)


# Methods that the extracted code calls but that are not part of the scenarios.
STUBS = '''
def __dijkstra_to_ascii(self, s):
    return s

def annotate(self, *a, **k):
    self.log.append(('annotate', a[1]))
    return None

def findtextgap(self, d0, u0, a, b, d):
    return (0.0, 0.0)

def updateBackground(self):
    pass

def updateProjection(self):
    pass

def xaxistosm(self, *a, **k):
    pass

def timealign(self, *a, **k):
    pass

def EventRecordAction(self, *a, **k):
    pass

def setLCDtime(self, ts):
    self.lcd.append(ts)

def adderror(self, *a, **k):
    ERRORS.append(repr(a))
'''

WANT = ['fireChargeTimer', 'markCharge', 'updateLCDtime', 'markTPTrigger', 'markTP']


def build_class():
    tree = ast.parse(open(CANVAS, encoding='utf-8').read(), CANVAS)
    cls = next(n for n in tree.body if isinstance(n, ast.ClassDef) and n.name == 'tgraphcanvas')
    found = {}
    for n in cls.body:
        if isinstance(n, ast.FunctionDef) and n.name in WANT:
            n.decorator_list = []  # pyqtSlot decorators are Qt-only
            found[n.name] = n
    missing = set(WANT) - set(found)
    if missing:
        raise SystemExit(f'not found in canvas.py: {sorted(missing)}')
    stubs = [n for n in ast.parse(STUBS).body if isinstance(n, ast.FunctionDef)]
    module = ast.Module(
        body=[ast.ClassDef(name='tgraphcanvas', bases=[], keywords=[],
                           body=stubs + [found[k] for k in WANT], decorator_list=[])],
        type_ignores=[])
    ast.fix_missing_locations(module)
    ns = {
        'QApplication': QApplication, 'QTimer': QTimer, '_log': _Log(), 'sys': sys,
        'is_proper_temp': is_proper_temp, 'stringfromseconds': stringfromseconds,
        'ERRORS': ERRORS,
    }
    exec(compile(module, CANVAS, 'exec'), ns)
    return ns['tgraphcanvas'], {k: found[k].lineno for k in WANT}


TG, LINES = build_class()

NOT_SET = [-1, 0, 0, 0, 0, 0, 0, 0]


def new_canvas(log):
    c = TG()
    c.log = log
    c.lcd = []
    c.aw = AW(log)
    c.profileDataSemaphore = Any_()
    c.fileDirtySignal = Signal('fileDirty')
    c.markChargeSignal = Signal('markCharge')
    c.l_annotations = []
    c.l_annotations_dict = {}
    c.BTcurve = True
    c.ETcurve = False
    c.device = 0
    c.mode = 'C'
    c.LCDdecimalplaces = False
    c.ylimit = 100.0
    c.ylimit_min = 0.0
    c.ystep_up = c.ystep_down = 0
    c.buttonactions = [0]
    c.buttonactionstrings = ['']
    c.roastpropertiesAutoOpenFlag = False
    c.timeclock = Clock(0.0)
    c.chargeTimerFlag = False
    c.chargeTimerPeriod = 0
    c.markTPflag = True
    c.TPalarmtimeindex = None
    c.autoChargeIdx = 0
    c.flagstart = False
    c.flagon = True
    c.timex = []
    c.temp1 = []
    c.temp2 = []
    c.timeindex = list(NOT_SET)
    return c


def derived_event(before, after):
    if before == -1 and after > -1:
        return ['set', after]
    if before > -1 and after == -1:
        return ['undone']
    return None


def run_charge(scn):
    log = []
    c = new_canvas(log)
    out = []
    for st in scn['steps']:
        op = st['op']
        before = c.timeindex[0]
        if op == 'start':
            c.flagstart = True
            c.timex, c.temp1, c.temp2 = [], [], []
            c.timeindex = list(NOT_SET)
            c.autoChargeIdx = 0
            c.TPalarmtimeindex = None
            c.aw.buttonCHARGE.setFlat(False)
        elif op == 'sample':
            c.timex.append(float(st['t']))
            bt = -1.0 if st.get('bt') is None else float(st['bt'])
            c.temp1.append(bt)
            c.temp2.append(bt)
        elif op == 'fire':
            # OnRecorder's QTimer.singleShot calls fireChargeTimer, which queues markChargeSignal;
            # the queued slot is markCharge(False), run here straight after.
            TG.fireChargeTimer(c)
            TG.markCharge(c, False)
        elif op == 'charge':
            TG.markCharge(c, False)
        elif op == 'stop':
            c.flagstart = False
        else:
            raise SystemExit(f'unknown op {op}')
        out.append({'ti0': c.timeindex[0], 'event': derived_event(before, c.timeindex[0])})
    return out


def run_countdown(scn):
    log = []
    c = new_canvas(log)
    c.flagstart = True
    c.flagon = True
    c.chargeTimerFlag = scn['flag']
    c.chargeTimerPeriod = scn['period']
    c.timeindex = list(NOT_SET)
    out = []
    for tx in scn['tx']:
        c.timeclock = Clock(float(tx))
        c.lcd = []
        TG.updateLCDtime(c)
        if len(c.lcd) != 1:
            raise SystemExit(f'updateLCDtime set the LCD {len(c.lcd)} times')
        out.append(c.lcd[0])
    return out


def run_tp(scn):
    log = []
    c = new_canvas(log)
    out = []
    for st in scn['steps']:
        op = st['op']
        if op == 'start':
            c.flagstart = True
            c.timex, c.temp1, c.temp2 = [], [], []
            c.timeindex = list(NOT_SET)
            c.TPalarmtimeindex = None
            c.aw.buttonCHARGE.setFlat(False)
        elif op == 'sample':
            c.timex.append(float(st['t']))
            bt = -1.0 if st.get('bt') is None else float(st['bt'])
            c.temp1.append(bt)
            c.temp2.append(bt)
        elif op == 'charge':
            TG.markCharge(c, False)
        elif op == 'stop':
            c.flagstart = False
        elif op == 'mark_tp':
            c.markTPflag = bool(st['on'])
        elif op == 'trigger':
            del log[:]
            TG.markTPTrigger(c)
            annotated = any(e[0] == 'annotate' and str(e[1]).startswith('TP ') for e in log)
            out.append({'tp': c.TPalarmtimeindex, 'annotated': annotated})
        else:
            raise SystemExit(f'unknown op {op}')
    return out


# ---- scenarios -------------------------------------------------------------------------------

def charge_scenarios():
    p = 3  # CHARGE timer period in seconds for the fire scenarios
    return {
        # the fire sets CHARGE on the last reading stored before it
        'fire_sets_charge_on_last_reading': [
            {'op': 'start'},
            {'op': 'sample', 't': 1, 'bt': 60},
            {'op': 'sample', 't': 2, 'bt': 70},
            {'op': 'fire', 't': p},
            {'op': 'sample', 't': 4, 'bt': 90},
            {'op': 'stop'},
        ],
        # a fire while CHARGE is set is a second CHARGE press: it undoes CHARGE
        'fire_undoes_manual_charge': [
            {'op': 'start'},
            {'op': 'sample', 't': 1, 'bt': 60},
            {'op': 'sample', 't': 2, 'bt': 70},
            {'op': 'charge'},
            {'op': 'fire', 't': p},
            {'op': 'sample', 't': 4, 'bt': 90},
        ],
        # a fire before any reading does nothing, but leaves autoChargeIdx at 1, so the next
        # manual CHARGE lands on index 1
        'fire_before_first_reading_then_manual': [
            {'op': 'start'},
            {'op': 'fire', 't': p},
            {'op': 'sample', 't': 4, 'bt': 60},
            {'op': 'sample', 't': 5, 'bt': 70},
            {'op': 'sample', 't': 6, 'bt': 80},
            {'op': 'charge'},
        ],
        # period 0 with the timer on fires at once; with no reading yet it places nothing, and the
        # manual CHARGE afterwards uses autoChargeIdx 1
        'period_zero_fires_before_readings': [
            {'op': 'start'},
            {'op': 'fire', 't': 0},
            {'op': 'sample', 't': 1, 'bt': 60},
            {'op': 'sample', 't': 2, 'bt': 70},
            {'op': 'charge'},
        ],
        # a fire after STOP is a no-op (markCharge tests flagstart)
        'fire_after_stop_is_noop': [
            {'op': 'start'},
            {'op': 'sample', 't': 1, 'bt': 60},
            {'op': 'sample', 't': 2, 'bt': 70},
            {'op': 'stop'},
            {'op': 'fire', 't': p},
        ],
    }


def countdown_scenarios():
    tx = [0, 1.5, 2.0, 2.75, 4.25, 4.9, 5.0, 5.4, 5.5, 6.0, 6.25, 10, 61]
    return {
        'timer_on_period_5': {'flag': True, 'period': 5, 'tx': tx},
        'timer_on_period_0': {'flag': True, 'period': 0, 'tx': [0, 0.5, 3]},
        'timer_off': {'flag': False, 'period': 5, 'tx': [0, 2, 4.5, 5.5, 9]},
    }


def tp_scenarios():
    ch = [{'op': 'start'}, {'op': 'sample', 't': 1, 'bt': 100}, {'op': 'sample', 't': 2, 'bt': 120},
          {'op': 'charge'}]
    return {
        # no TP yet: the newest reading becomes the TP and is marked; a second trigger keeps it
        'trigger_marks_newest_then_keeps': ch + [
            {'op': 'sample', 't': 3, 'bt': 140}, {'op': 'trigger'},
            {'op': 'sample', 't': 4, 'bt': 150}, {'op': 'trigger'}],
        # mark TP off: the trigger does nothing
        'mark_off_trigger_does_nothing': ch + [
            {'op': 'sample', 't': 3, 'bt': 140}, {'op': 'mark_tp', 'on': False}, {'op': 'trigger'}],
        # STOP: the TP index is still set, but no mark is drawn
        'not_recording_sets_index_without_mark': ch + [
            {'op': 'sample', 't': 3, 'bt': 140}, {'op': 'stop'}, {'op': 'trigger'}],
        # no CHARGE: the index is set but the mark needs CHARGE
        'no_charge_sets_index_without_mark': [
            {'op': 'start'}, {'op': 'sample', 't': 1, 'bt': 100}, {'op': 'sample', 't': 2, 'bt': 120},
            {'op': 'sample', 't': 3, 'bt': 140}, {'op': 'trigger'}],
        # a dropout at the newest reading is not a proper temperature, so no mark
        'dropout_is_not_marked': ch + [
            {'op': 'sample', 't': 3, 'bt': None}, {'op': 'trigger'}],
        # an existing TP index stays when mark TP is turned off
        'mark_off_keeps_existing_index': ch + [
            {'op': 'sample', 't': 3, 'bt': 140}, {'op': 'trigger'},
            {'op': 'mark_tp', 'on': False}, {'op': 'sample', 't': 4, 'bt': 150}, {'op': 'trigger'}],
    }


def main():
    result = {
        'source': {k: f'src/artisanlib/canvas.py:{v}' for k, v in LINES.items()},
        'charge_fire': {},
        'countdown': {},
        'tp_trigger': {},
    }
    for name, steps in charge_scenarios().items():
        result['charge_fire'][name] = {'steps': steps, 'expect': run_charge({'steps': steps})}
    for name, scn in countdown_scenarios().items():
        result['countdown'][name] = {'flag': scn['flag'], 'period': scn['period'], 'tx': scn['tx'],
                                     'expect': run_countdown(scn)}
    for name, steps in tp_scenarios().items():
        result['tp_trigger'][name] = {'steps': steps, 'expect': run_tp({'steps': steps})}
    if ERRORS:
        raise SystemExit('exceptions inside the extracted Python code:\n' + '\n'.join(ERRORS))
    with open(OUT, 'w', encoding='utf-8') as f:
        json.dump(result, f, indent=1)
        f.write('\n')
    print(f'wrote {OUT}')


if __name__ == '__main__':
    main()
