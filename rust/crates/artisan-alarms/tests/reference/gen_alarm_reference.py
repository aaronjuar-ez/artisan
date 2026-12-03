#!/usr/bin/env python3
"""Generate alarm_reference.json: expected alarm decisions from Artisan's own Python code.

The alarm loop is the `for i, aflag in enumerate(self.alarmflag):` block in
src/artisanlib/canvas.py (inside sample_processing). This script takes that block's source text
verbatim, runs it as a function on a plain stub object, and records what it fires and how it
updates alarmstate. Nothing from the loop is re-typed, so the expected output is produced by the
Python source itself. Qt is not needed: the only collaborators are processAlarmSignal.emit and
timeclock.elapsed(), which are stubbed.

Usage:
    python3 gen_alarm_reference.py [path/to/canvas.py] [out.json]

The generated file is checked in and read by tests/reference.rs. Re-run this script whenever
the Python alarm code changes.
"""

import json
import logging
import random
import sys
import textwrap
from pathlib import Path

HERE = Path(__file__).resolve().parent
DEFAULT_CANVAS = Path('/home/user/artisan/src/artisanlib/canvas.py')
CANVAS = Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT_CANVAS
OUT = Path(sys.argv[2]) if len(sys.argv) > 2 else HERE / 'alarm_reference.json'
SEED = 20261201
CASES = 400

FOR_MARK = 'for i, aflag in enumerate(self.alarmflag):'
DEBUG_MARK = "_log.debug('alarm %s fired',i+1)"


def extract_block(path: Path) -> str:
    lines = path.read_text(encoding='utf-8').split('\n')
    start = next(i for i, line in enumerate(lines) if FOR_MARK in line)
    end = next(i for i in range(start, len(lines)) if DEBUG_MARK in lines[i])
    block = lines[start:end + 1]
    indent = len(block[0]) - len(block[0].lstrip())
    body = '\n'.join(line[indent:] if line.strip() else '' for line in block)
    signature = ('def alarm_block(self, local_flagstart, sample_timex, sample_temp1, sample_temp2, '
                 'sample_delta1, sample_delta2, sample_extratemp1, sample_extratemp2):\n')
    return signature + textwrap.indent(body, '    ') + '\n'


class Signal:
    def __init__(self):
        self.emitted = []

    def emit(self, *args):
        self.emitted.append(args)


class Clock:
    def __init__(self):
        self.ms = 0.0

    def elapsed(self):
        return self.ms


class Stub:
    """Plain attribute bag standing in for tgraphcanvas."""


NAMESPACE = {'_log': logging.getLogger('alarm_reference')}
exec(compile(extract_block(CANVAS), f'{CANVAS}#alarm-block', 'exec'), NAMESPACE)  # noqa: S102
ALARM_BLOCK = NAMESPACE['alarm_block']

READINGS = [-1.0, 0.0, 25.5, 50.0, 100.0, 150.0, 200.0, 501.0]


def reading(rng):
    if rng.random() < 0.5:
        return rng.choice(READINGS)
    return round(rng.uniform(-5.0, 250.0), 1)


def rand_guard(rng, n):
    r = rng.random()
    if r < 0.5:
        return -1
    if r < 0.93:
        return rng.randrange(0, n)
    return rng.choice([n, n + 1, -2])


def rand_alarm(rng, n, n_extra):
    time = rng.choice(range(-1, 11)) if rng.random() < 0.95 else rng.choice([-2, 11])
    guard = rand_guard(rng, n)
    if time == 10 and rng.random() < 0.8:
        guard = rng.randrange(0, n)
    max_source = 2 + 2 * n_extra
    source = rng.choice([-3, -2, -1, 0, 1] + list(range(2, max_source)))
    if rng.random() < 0.05:
        source = rng.choice([max_source, max_source + 1, -4])
    return {
        'flag': 1 if rng.random() < 0.9 else 0,
        'guard': guard,
        'negguard': rand_guard(rng, n),
        'time': time,
        'offset': rng.choice([0, 0, 1, 5, 10, 30, 60]),
        'cond': rng.choice([0, 1, 2, 3, 0, 1]) if rng.random() < 0.97 else 4,
        'source': source,
        'temp': rng.choice([-1.0, 0.0, 50.0, 100.0, 150.0, 200.0, 500.0, 25.5]),
        'action': rng.randrange(-1, 27),
        'beep': rng.randrange(2),
        'string': rng.choice(['', 'Alarm one', 'Alarm#comment', 'x#y#z', '#ff00aa', 'a,b', '3>5,2']),
    }


def rand_series(rng, length):
    return [reading(rng) for _ in range(length)]


def rand_case(rng):
    n = rng.randint(1, 6)
    n_extra = rng.randint(0, 2)
    alarms = [rand_alarm(rng, n, n_extra) for _ in range(n)]
    states = []
    for _ in range(n):
        if rng.random() < 0.7:
            states.append(-1)
        else:
            states.append(rng.choice([-2, rng.randrange(0, 8)]))
    ticks = []
    now_ms = 0.0
    timex = []
    for _ in range(rng.randint(1, 6)):
        now_ms += rng.choice([500.0, 1000.0, 2000.0, 7000.0, 15000.0])
        length = rng.randint(0, 12) if rng.random() > 0.1 else 0
        step = rng.choice([1.0, 2.5, 5.0, 10.0])
        timex = [round(k * step, 1) for k in range(length)]
        timeindex = []
        for slot in range(8):
            r = rng.random()
            if slot == 0 and r < 0.4:
                timeindex.append(-1)
            elif r < 0.4:
                timeindex.append(0)
            elif r < 0.95:
                timeindex.append(rng.randrange(0, max(length, 1)))
            else:
                timeindex.append(length + rng.randrange(0, 3))
        tp = None if rng.random() < 0.4 else rng.randrange(0, max(length, 1))
        series_len = length if rng.random() > 0.05 else max(length - 1, 0)
        flag_start = rng.random() < 0.85
        sample = {
            'timex': timex,
            'et': rand_series(rng, series_len),
            'bt': rand_series(rng, series_len),
            'delta_et': [None if rng.random() < 0.2 else reading(rng) for _ in range(series_len)],
            'delta_bt': [None if rng.random() < 0.2 else reading(rng) for _ in range(series_len)],
            'extra1': [rand_series(rng, series_len) for _ in range(n_extra)],
            'extra2': [rand_series(rng, series_len) for _ in range(n_extra)],
        }
        if not flag_start and rng.random() < 0.6:
            # Outside recording, canvas.py passes the last curvefilter samples (x[-m_len:]).
            m_len = rng.randint(1, max(length, 1) + 2)
            sample = {key: (val[-m_len:] if isinstance(val, list) else val)
                      for key, val in sample.items()}
            sample['extra1'] = [v[-m_len:] for v in sample['extra1']]
            sample['extra2'] = [v[-m_len:] for v in sample['extra2']]
        ticks.append({
            'elapsed_ms': now_ms,
            'flag_start': flag_start,
            'timeindex': timeindex,
            'tp': tp,
            'record_len': length,
            **sample,
        })
    return {'alarms': alarms, 'initial_states': states, 'ticks': ticks}


def run_case(case):
    obj = Stub()
    alarms = case['alarms']
    obj.alarmflag = [a['flag'] for a in alarms]
    obj.alarmguard = [a['guard'] for a in alarms]
    obj.alarmnegguard = [a['negguard'] for a in alarms]
    obj.alarmtime = [a['time'] for a in alarms]
    obj.alarmoffset = [a['offset'] for a in alarms]
    obj.alarmcond = [a['cond'] for a in alarms]
    obj.alarmsource = [a['source'] for a in alarms]
    obj.alarmtemperature = [a['temp'] for a in alarms]
    obj.alarmaction = [a['action'] for a in alarms]
    obj.alarmbeep = [a['beep'] for a in alarms]
    obj.alarmstrings = [a['string'] for a in alarms]
    obj.alarmstate = list(case['initial_states'])
    n_extra = len(case['ticks'][0]['extra1']) if case['ticks'] else 0
    obj.extradevices = [None] * n_extra
    obj.timeclock = Clock()
    results = []
    for t in case['ticks']:
        obj.processAlarmSignal = Signal()
        obj.timeclock.ms = t['elapsed_ms']
        obj.timeindex = list(t['timeindex'])
        obj.TPalarmtimeindex = t['tp']
        obj.timex = [0.0] * t['record_len']  # only len(self.timex) is read by the block
        aborted = False
        try:
            ALARM_BLOCK(obj, t['flag_start'], t['timex'], t['et'], t['bt'], t['delta_et'],
                        t['delta_bt'], t['extra1'], t['extra2'])
        except Exception:  # noqa: BLE001 - the Python loop catches everything; mirror that
            aborted = True
        fired = [
            {'number': number, 'beep': bool(beep), 'action': action, 'string': string}
            for (number, beep, action, string) in obj.processAlarmSignal.emitted
        ]
        results.append({'fired': fired, 'states': list(obj.alarmstate), 'aborted': aborted})
    return results


def main():
    rng = random.Random(SEED)
    cases = []
    for _ in range(CASES):
        case = rand_case(rng)
        case['expected'] = run_case(case)
        cases.append(case)
    total_fired = sum(len(t['fired']) for c in cases for t in c['expected'])
    aborts = sum(t['aborted'] for c in cases for t in c['expected'])
    doc = {
        'generator': 'gen_alarm_reference.py',
        'source': str(CANVAS.name),
        'seed': SEED,
        'cases': cases,
    }
    OUT.write_text(json.dumps(doc, separators=(',', ':'), allow_nan=False) + '\n', encoding='utf-8')
    print(f'wrote {OUT}: {len(cases)} cases, {total_fired} fired alarms, {aborts} aborted ticks',
          file=sys.stderr)


if __name__ == '__main__':
    main()
