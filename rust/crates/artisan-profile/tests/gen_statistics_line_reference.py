#!/usr/bin/env python3
"""Reference results for artisan-profile's statistics line, from Artisan's own code.

Usage: python3 -I gen_statistics_line_reference.py <repo root> <out.json>

tgraphcanvas.writecharacteristics is taken from src/artisanlib/canvas.py by ast and run unchanged
on a stub canvas. Its statistics modes 0 (standard: MET, RoR, AUC, CM, FC) and 1 (roast
properties: date, beans, time, weight, volume, colours) are checked. The helpers it calls are
taken from main.py (ts, profileAUC, calcAUC, findTP, curveSimilarity, weight_loss, volume_increase)
and util.py (stringfromseconds, float2float, float2str, abbrevString, render_weight, ...).

Qt is replaced by stubs. QDateTime.fromSecsSinceEpoch gives the date in the zone the case names
(`utc_offset`, seconds east of UTC), as Qt gives the viewer's local time. QLocale's short date
format is the English one, M/d/yy. set_xlabel records every label Artisan would show.

Each case is a set of changes to src/test/data/profile1.alog and to the settings. The same
changes are made on the Rust side (tests/statistics_line_reference.rs), so the case descriptions
are copied into the output. Output holds the inputs and the Python label per case. Python 3 with
numpy (curveSimilarity uses it).
"""
import ast
import copy
import json
import math
import os
import sys
import types
from datetime import datetime, timedelta, timezone
from typing import Any, Callable, Sequence, Final, cast  # noqa: F401 (names used by the extracted code)

import numpy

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
from datetime import datetime, timedelta, timezone
from typing import Any, Callable, Sequence, Final, cast

class _Log:
    def exception(self, *a, **k):
        print('LOGGED EXCEPTION', a, file=sys.stderr)
    def debug(self, *a, **k):
        pass
_log = _Log()

class QApplication:
    @staticmethod
    def translate(context, text, *a, **k):
        return text

class QLocale:
    class FormatType:
        ShortFormat = 'short'
    def dateFormat(self, fmt):
        # en_US ShortFormat
        return 'M/d/yy'

class _QTime:
    def __init__(self, dt):
        self.dt = dt
    def toString(self, *a):
        # Qt::TextDate of a QTime: HH:mm:ss
        return f'{self.dt.hour:02d}:{self.dt.minute:02d}:{self.dt.second:02d}'

class _QDate:
    def __init__(self, dt):
        self.dt = dt
    def toString(self, fmt):
        if fmt != 'M/d/yy':
            raise ValueError(fmt)
        return f'{self.dt.month}/{self.dt.day}/{self.dt.year % 100:02d}'

class QDateTime:
    """Stands in for Qt's QDateTime, holding the local time of the roast."""
    def __init__(self, dt):
        self.dt = dt
    @staticmethod
    def fromSecsSinceEpoch(secs, tz=None):
        return QDateTime(datetime.fromtimestamp(secs, tz))
    def time(self):
        return _QTime(self.dt)
    def date(self):
        return _QDate(self.dt)

class _Font:
    def copy(self):
        return self
    def set_size(self, *a):
        pass
    def get_family(self):
        return 'sans'

class _Patches:
    pass

weight_units = ('g', 'Kg', 'lb', 'oz')

def right_to_left(locale):
    return False
'''

STATS_CANVAS = ['writecharacteristics']
STATS_AW = ['ts', 'profileAUC', 'calcAUC', 'findTP', 'curveSimilarity']
STATIC_AW = ['weight_loss', 'volume_increase']
UTIL_FUNCTIONS = [
    'stringfromseconds', 'float2float', 'float2str', 'abbrevString', 'render_weight',
    'convertWeight', 'convertTemp', 'fromFtoCstrict', 'fromCtoFstrict', 'findTPint',
    'is_proper_temp', 'float2floatWeightVolume', 'scaleFloat2String',
]


def find_def(tree, name, cls=None):
    """The FunctionDef called `name` in the module (cls None) or in the class `cls`.

    Decorators are dropped, so the extracted function is a plain function. Static methods are
    wrapped again by the caller.
    """
    body = tree.body
    if cls is not None:
        body = next(n for n in tree.body if isinstance(n, ast.ClassDef) and n.name == cls).body
    for n in body:
        if isinstance(n, ast.FunctionDef) and n.name == name:
            n.decorator_list = []
            n.returns = None
            return n
    raise SystemExit(f'{cls or "module"}.{name} not found')


canvas_tree = ast.parse(open(CANVAS, encoding='utf-8').read(), CANVAS)
main_tree = ast.parse(open(MAIN, encoding='utf-8').read(), MAIN)
util_tree = ast.parse(open(UTIL, encoding='utf-8').read(), UTIL)

ns: dict[str, Any] = {'numpy': numpy}
exec(HEADER, ns)
QDateTime = ns['QDateTime']
_Font = ns['_Font']
for name in UTIL_FUNCTIONS:
    exec(ast.unparse(find_def(util_tree, name)), ns)
for name in STATS_CANVAS:
    exec(ast.unparse(find_def(canvas_tree, name, 'tgraphcanvas')), ns)
for name in STATS_AW + STATIC_AW:
    exec(ast.unparse(find_def(main_tree, name, 'ApplicationWindow')), ns)

BASE = ast.literal_eval(open(PROFILE, encoding='utf-8').read())


class FakeAW:
    """ApplicationWindow stand-in: the methods reached from writecharacteristics."""
    arabicReshape = staticmethod(lambda s: s)

    def __init__(self, canvas, percent_decimals):
        self.qmc = canvas
        self.percent_decimals = percent_decimals
        self.mpl_fontproperties = _Font()


class FakeCanvas:
    """tgraphcanvas stand-in holding the profile state the statistics line reads."""

    def __init__(self, profile, case):
        self.timex = list(profile['timex'])
        self.temp1 = list(profile['temp1'])
        self.temp2 = list(profile['temp2'])
        self.timeindex = list(profile['timeindex'])
        self.mode = profile['mode']
        self.phases = list(profile.get('phases', [90, 148, 193, 207]))
        self.greens_temp = profile.get('greens_temp', 0) or 0
        self.statisticsflags = [1, 1, 0, int(case['flags3']), 0, 0, 1]
        self.statisticsmode = case['statisticsmode']
        self.LCDdecimalplaces = int(case['lcd'])
        self.AUCbegin = case['auc']['begin']
        self.AUCbaseFlag = case['auc']['base_from_bt']
        self.AUCbase = case['auc']['base']
        self.TPalarmtimeindex = 0
        self.locale_str = 'en'
        self.showmet = False  # the MET marker is drawn, not written; not part of the line
        self.ETcurve = True
        self.BTcurve = True
        self.ax = None
        self.beans = profile.get('beans', '')
        self.weight = list(profile.get('weight', [0, 0, 'g']))
        self.volume = list(profile.get('volume', [0, 0, 'ml']))
        self.whole_color = profile.get('whole_color', 0)
        self.ground_color = profile.get('ground_color', 0)
        if 'roastepoch' in profile:
            offset = timezone(timedelta(seconds=case['utc_offset']))
            self.roastdate = QDateTime.fromSecsSinceEpoch(profile['roastepoch'], offset)
        else:
            self.roastdate = None
        self.backgroundprofile = None
        self.xlabels: list[str] = []
        self.errors: list[str] = []
        self.aw = FakeAW(self, case['percent_decimals'])

    def set_xlabel(self, text):
        self.xlabels.append(text)

    def default_xlabel_text(self):
        return '<default xlabel>'

    def adderror(self, *a, **k):
        self.errors.append(str(a))


for name in STATIC_AW:
    setattr(FakeAW, name, staticmethod(ns[name]))
for name in STATS_AW:
    setattr(FakeAW, name, ns[name])
setattr(FakeCanvas, 'writecharacteristics', ns['writecharacteristics'])

# Background: the profile shifted by the case's time offset and temperature offsets.
# The background DROP index can be overridden (0 means no DROP).


def shifted(values, offset):
    return [v if v == -1 else v + offset for v in values]


def apply_case_profile(case):
    """The roast profile of a case: BASE with the case's full-key and timeindex overrides."""
    p = copy.deepcopy(BASE)
    for k, v in case.get('profile', {}).items():
        p[k] = v
    for k in case.get('profile_remove', []):
        p.pop(k, None)
    if case.get('bt_zero'):
        # BT reads zero everywhere, so no TP is found (findTPint gives 0).
        p['temp2'] = [0.0] * len(p['temp2'])
    for k, v in case.get('timeindex', {}).items():
        p['timeindex'][int(k)] = v
    return p


def background_profile(case):
    bg = case.get('background')
    if bg is None:
        return None
    b = copy.deepcopy(BASE)
    b['timex'] = [t + bg['shift'] for t in b['timex']]
    b['temp1'] = shifted(b['temp1'], bg['et_offset'])
    b['temp2'] = shifted(b['temp2'], bg['bt_offset'])
    if 'drop' in bg:
        b['timeindex'][6] = bg['drop']
    return b


def run_case(case):
    p = apply_case_profile(case)
    c = FakeCanvas(p, case)
    bg = background_profile(case)
    if bg is not None:
        c.backgroundprofile = object()
        c.timeB = list(bg['timex'])
        c.temp1B = list(bg['temp1'])
        c.temp2B = list(bg['temp2'])
        c.timeindexB = list(bg['timeindex'])
    c.writecharacteristics()
    default_text = c.default_xlabel_text()
    # The line is the last label written by the statistics part. A call with the default text
    # is the path where the statistics are off or there is no CHARGE; that is no line.
    line = c.xlabels[-1] if c.xlabels else None
    if line == default_text:
        line = None
    return {'line': line, 'errors': len(c.errors)}


def base_case(**over):
    case = {
        'statisticsmode': 0,
        'flags3': True,
        'lcd': True,
        'percent_decimals': 1,
        'auc': {'begin': 1, 'base_from_bt': False, 'base': 100},
        'utc_offset': 0,
        'background': None,
        'profile': {},
        'profile_remove': [],
        'timeindex': {},
        'bt_zero': False,
    }
    case.update(over)
    return case


MODE0 = 0
MODE1 = 1
F_AUC = {'begin': 1, 'base_from_bt': False, 'base': 212}
F_PROFILE = {'mode': 'F'}
BG_SHIFTED = {'shift': 15.0, 'et_offset': 4.0, 'bt_offset': -2.0}
BG_F = {'shift': -10.0, 'et_offset': 2.0, 'bt_offset': 3.0}


def cases():
    out = []

    def add(name, **over):
        out.append({'name': name, **base_case(**over)})

    # Mode 0: MET, RoR, AUC, CM, FC
    add('m0_default', statisticsmode=MODE0)
    add('m0_lcd_off', statisticsmode=MODE0, lcd=False)
    add('m0_auc_charge', statisticsmode=MODE0, auc={'begin': 0, 'base_from_bt': False, 'base': 100})
    add('m0_auc_dry_end', statisticsmode=MODE0, auc={'begin': 2, 'base_from_bt': False, 'base': 100})
    add('m0_auc_fcs', statisticsmode=MODE0, auc={'begin': 3, 'base_from_bt': False, 'base': 100})
    add('m0_auc_base_from_bt', statisticsmode=MODE0, auc={'begin': 1, 'base_from_bt': True, 'base': 100})
    add('m0_auc_base_from_bt_charge', statisticsmode=MODE0,
        auc={'begin': 0, 'base_from_bt': True, 'base': 100})
    add('m0_auc_const_150', statisticsmode=MODE0, auc={'begin': 1, 'base_from_bt': False, 'base': 150})
    add('m0_fahrenheit', statisticsmode=MODE0, profile=F_PROFILE, auc=F_AUC)
    add('m0_no_fcs', statisticsmode=MODE0, timeindex={'2': 0})
    add('m0_fce_set', statisticsmode=MODE0, timeindex={'3': 1400})
    add('m0_fc_over_ten_minutes', statisticsmode=MODE0, timeindex={'2': 834, '3': 0})
    add('m0_no_drop', statisticsmode=MODE0, timeindex={'6': 0})
    add('m0_no_charge', statisticsmode=MODE0, timeindex={'0': -1})
    add('m0_flags_off', statisticsmode=MODE0, flags3=False)
    add('m0_tp_not_found', statisticsmode=MODE0, bt_zero=True)
    add('m0_tp_not_found_auc_charge', statisticsmode=MODE0, bt_zero=True,
        auc={'begin': 0, 'base_from_bt': False, 'base': 100})
    add('m0_bg_shifted', statisticsmode=MODE0, background=BG_SHIFTED)
    add('m0_bg_drop_zero', statisticsmode=MODE0,
        background={'shift': 0.0, 'et_offset': 1.0, 'bt_offset': 1.0, 'drop': 0})
    add('m0_bg_fahrenheit', statisticsmode=MODE0, profile=F_PROFILE, auc=F_AUC, background=BG_F)
    add('m0_bg_no_roast_drop', statisticsmode=MODE0, timeindex={'6': 0}, background=BG_SHIFTED)
    add('m0_bg_lcd_off', statisticsmode=MODE0, lcd=False, background=BG_SHIFTED)

    # Mode 1: roast properties
    add('m1_default', statisticsmode=MODE1, profile={
        'weight': [2000.0, 1718.9999999999998, 'g'],
        'volume': [2721.1, 0.0, 'ml'],
    })
    add('m1_midnight', statisticsmode=MODE1, utc_offset=0, profile={'roastepoch': 1748649600})
    add('m1_utc_offset', statisticsmode=MODE1, utc_offset=7200)
    add('m1_pd_zero', statisticsmode=MODE1, percent_decimals=0)
    add('m1_loss_negative_pd1', statisticsmode=MODE1, profile={'weight': [1000.0, 1100.0, 'g']})
    add('m1_loss_negative_pd0', statisticsmode=MODE1, percent_decimals=0,
        profile={'weight': [1000.0, 1100.0, 'g']})
    add('m1_kg_weight', statisticsmode=MODE1, profile={'weight': [2.0, 1.72, 'Kg']})
    add('m1_green_only_weight', statisticsmode=MODE1, profile={'weight': [250.0, 0.0, 'g']})
    add('m1_roasted_only_weight', statisticsmode=MODE1, profile={'weight': [0.0, 500.0, 'g']})
    add('m1_volume_increase', statisticsmode=MODE1,
        profile={'weight': [2000.0, 1719.0, 'g'], 'volume': [2721.1, 3000.0, 'ml']})
    add('m1_volume_reversed', statisticsmode=MODE1, profile={'volume': [3000.0, 2000.0, 'ml']})
    add('m1_ground_color_only', statisticsmode=MODE1, profile={'whole_color': 0, 'ground_color': 45})
    add('m1_colours_both_int', statisticsmode=MODE1, profile={'whole_color': 55, 'ground_color': 40})
    add('m1_colours_both_float', statisticsmode=MODE1,
        profile={'whole_color': 55.5, 'ground_color': 40.0})
    add('m1_beans_newline', statisticsmode=MODE1, profile={'beans': 'Brazil\nNatural'})
    add('m1_beans_empty_no_weight', statisticsmode=MODE1,
        profile={'beans': '', 'weight': [0, 0, 'g'], 'volume': [0, 0, 'ml']})
    add('m1_no_drop', statisticsmode=MODE1, timeindex={'6': 0})
    add('m1_drop_before_charge', statisticsmode=MODE1, timeindex={'6': 800})
    add('m1_no_roastepoch', statisticsmode=MODE1, profile_remove=['roastepoch'])
    add('m1_flags_off', statisticsmode=MODE1, flags3=False)
    add('m1_no_charge', statisticsmode=MODE1, timeindex={'0': -1})
    add('m1_fahrenheit', statisticsmode=MODE1, profile=F_PROFILE)
    return out


results = []
for case in cases():
    res = run_case(case)
    results.append({**case, **res})

out = {
    'profile': 'src/test/data/profile1.alog',
    'cases': results,
}
with open(OUT, 'w', encoding='utf-8') as f:
    json.dump(out, f, indent=1, ensure_ascii=False)
    f.write('\n')
print(f'wrote {len(results)} statistics line cases to {OUT}', file=sys.stderr)
