#!/usr/bin/env python3
"""Generates tests/fixtures/autosave_reference.json from the real Python autosave code.

The methods are taken from src/artisanlib/main.py by AST (generateFilename,
parseAutosaveprefix, removeDisallowedFilenameChars, automaticsave, autosave) and from
src/artisanlib/util.py (float2float, float2str, encodeLocal). They run against stub Qt
classes and a stub `qmc`, so no GUI is needed. Each case records the filename, or the
side effects of automaticsave (alog write, recent-file update, clean, image export).

Run:  python3 tests/gen_reference.py   (from the crate directory, any Python >= 3.11)
"""
from __future__ import annotations

import __future__
import ast
import codecs
import datetime
import functools
import json
import math
import os
import random
import re
import sys
import typing
from pathlib import Path

HERE = Path(__file__).resolve().parent
SRC = HERE.parents[3] / 'src' / 'artisanlib'
FIXTURE = HERE / 'fixtures' / 'autosave_reference.json'
SEED = 20260402
CASES_FN = 1400
CASES_AUTO = 350
BASE_NOW = [2026, 12, 2, 9, 5, 44]
MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec']
DAYS = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun']
EVENTS: list = []


def rec(*item):
    EVENTS.append([str(x) if not isinstance(x, (list, bool)) else x for x in item])


# ---- Qt and application stubs -------------------------------------------------------------
class QApplication:
    @staticmethod
    def translate(_context, text, *_args, **_kw):
        return text


class QDir:
    existing: set = set()
    cwd = '/'

    @classmethod
    def setCurrent(cls, path):
        if path in cls.existing:
            cls.cwd = path
            return True
        return False

    @classmethod
    def current(cls):
        return cls.cwd


class QtDate:
    """QDateTime stand-in whose toString() handles the Qt tokens the autosave code uses."""

    def __init__(self, fields):
        self.fields = fields

    def toString(self, fmt):
        y, mo, d, h, mi, s = self.fields
        values = {
            'yyyy': f'{y:04d}', 'yy': f'{y % 100:02d}', 'MMM': MONTHS[mo - 1], 'MM': f'{mo:02d}',
            'ddd': DAYS[datetime.date(y, mo, d).weekday()], 'dd': f'{d:02d}',
            'hh': f'{h:02d}', 'mm': f'{mi:02d}', 'ss': f'{s:02d}',
        }
        return re.sub(r'yyyy|yy|MMM|MM|ddd|dd|hh|mm|ss', lambda m: values[m.group(0)], fmt)


class QDateTime:
    now = BASE_NOW

    @staticmethod
    def currentDateTime():
        return QtDate(QDateTime.now)


class _Log:
    def info(self, *a, **k):
        pass

    def exception(self, *a, **k):
        pass


class _Signal:
    def emit(self):
        rec('clean')


def serialize(path, _profile):
    rec('alog', path)


# ---- extraction ---------------------------------------------------------------------------
def extract(path: Path, names: list, ns: dict) -> dict:
    tree = ast.parse(path.read_text(encoding='utf-8'), filename=str(path))
    found: dict = {}
    for node in ast.walk(tree):
        if isinstance(node, ast.FunctionDef) and node.name in names:
            found.setdefault(node.name, []).append(node)
    for name in names:
        assert len(found.get(name, [])) == 1, (name, len(found.get(name, [])))
    out = {}
    for name in names:
        node = found[name][0]
        node.decorator_list = []
        module = ast.Module(body=[node], type_ignores=[])
        ast.fix_missing_locations(module)
        code = compile(module, str(path), 'exec', flags=__future__.annotations.compiler_flag, dont_inherit=True)
        exec(code, ns)  # noqa: S102 - the point of the harness: run the real code
        out[name] = ns[name]
    return out


def field_names_in_order(path: Path) -> list:
    """The `fields` list in parseAutosaveprefix, read from the AST, in source order."""
    tree = ast.parse(path.read_text(encoding='utf-8'))
    for node in ast.walk(tree):
        if isinstance(node, ast.FunctionDef) and node.name == 'parseAutosaveprefix':
            for sub in ast.walk(node):
                if isinstance(sub, ast.AnnAssign) and getattr(sub.target, 'id', '') == 'fields':
                    pass
                if isinstance(sub, ast.Assign) and getattr(sub.targets[0], 'id', '') == 'fields':
                    return [elt.elts[0].value for elt in sub.value.elts]
    raise RuntimeError('fields list not found')


ns: dict = {
    're': re, 'os': os, 'sys': sys, 'math': math, 'functools': functools, 'codecs': codecs,
    'typing': typing, 'Any': typing.Any, 'cast': typing.cast, 'Final': typing.Final,
    'QApplication': QApplication, 'QDir': QDir, 'QDateTime': QDateTime, 'serialize': serialize,
    '_log': _Log(),
}
ns.update(extract(SRC / 'util.py', ['float2float', 'float2str', 'encodeLocal'], ns))
methods = extract(SRC / 'main.py', [
    'removeDisallowedFilenameChars', 'generateFilename', 'parseAutosaveprefix', 'automaticsave', 'autosave',
], ns)
FIELD_NAMES = field_names_in_order(SRC / 'main.py')


class Qmc:
    def __init__(self):
        self.fileCleanSignal = _Signal()

    def adderror(self, *a, **k):
        pass


class Harness:
    def __init__(self, state: dict, settings: dict):
        self.qmc = Qmc()
        self.computed = state['computed']
        self.qmc.flagon = state['flag_on']
        self.qmc.batchcounter = state['batch_counter']
        self.qmc.roastbatchnr = state['roast_batch_nr']
        self.qmc.roastbatchpos = state['roast_batch_pos']
        self.qmc.roastbatchprefix = state['roast_batch_prefix']
        self.qmc.batchprefix = state['batch_prefix']
        self.qmc.title = state['title']
        self.qmc.beans = state['beans']
        self.qmc.roastingnotes = state['roasting_notes']
        self.qmc.cuppingnotes = state['cupping_notes']
        self.qmc.roastdate = QtDate(state['roast_date'])
        QDateTime.now = state['now']
        self.qmc.operator = state['operator']
        self.qmc.organization = state['organization']
        self.qmc.roastertype = state['roaster_type']
        self.qmc.roastersize = state['roaster_size']
        self.qmc.drumspeed = state['drum_speed']
        self.qmc.mode = state['mode']
        self.qmc.weight = state['weight']
        self.qmc.volume = state['volume']
        self.qmc.density = state['density']
        self.qmc.density_roasted = state['density_roasted']
        self.qmc.moisture_greens = state['moisture_greens']
        self.qmc.moisture_roasted = state['moisture_roasted']
        self.qmc.roasted_defects_weight = state['roasted_defects_weight']
        self.qmc.greens_temp = state['greens_temp']
        self.qmc.beansize_min = state['beansize_min']
        self.qmc.beansize_max = state['beansize_max']
        self.qmc.whole_color = state['whole_color']
        self.qmc.ground_color = state['ground_color']
        self.qmc.color_systems = [state['color_system']]
        self.qmc.color_system_idx = 0
        self.qmc.LCDdecimalplaces = state['lcd_decimal_places']
        self.qmc.autosaveflag = int(settings['enabled'])
        self.qmc.autosavepath = settings['path']
        self.qmc.autosavealsopath = settings['also_path']
        self.qmc.autosaveprefix = settings['prefix']
        self.qmc.autosaveaddtorecentfilesflag = settings['add_to_recent']
        self.qmc.autosaveimage = settings['image']
        self.qmc.autosaveimageformat = settings['image_format']

    def computedProfileInformation(self):
        return dict(self.computed)

    def getProfile(self, generate_hash=False):
        return {}

    def plusAddPath(self, pf, path):
        pass

    def sendmessage(self, msg):
        pass

    def updatePlusStatus(self):
        pass

    def setCurrentFile(self, path, add=None):
        rec('recent', path, bool(add))

    def saveVectorGraph(self, extension=None, fname=None):
        rec('image', 'saveVectorGraph', extension, fname)

    def roastReport(self, pdf_filename=None):
        rec('image', 'roastReport', pdf_filename)

    def exportCSV(self, path):
        rec('image', 'exportCSV', path)

    def exportJSON(self, path):
        rec('image', 'exportJSON', path)

    def exportExcel(self, path):
        rec('image', 'exportExcel', path)

    def exportOrbiterROP(self, path):
        rec('image', 'exportOrbiterROP', path)

    def resizeImgToSize(self, w, h, fmt, fname=None):
        rec('image', 'resizeImgToSize', w, h, fmt, fname)


for _name, _fn in methods.items():
    setattr(Harness, _name, _fn)
Harness.removeDisallowedFilenameChars = staticmethod(methods['removeDisallowedFilenameChars'])
for _name in ['removeDisallowedFilenameChars']:
    pass

# ---- inputs -------------------------------------------------------------------------------
BASE_STATE = {
    'title': 'Guji Shakiso', 'roast_date': [2025, 5, 30, 14, 32, 8], 'now': BASE_NOW,
    'beans': 'Ethiopia Guji Shakiso, fully washed (Heirloom), 2024\nsecond line',
    'roasting_notes': 'from 30sec after reduction 80% burner', 'cupping_notes': '',
    'operator': 'Marko Luther', 'organization': 'Kaffee Fritz', 'roaster_type': 'Probat LG3',
    'roaster_size': 3.0, 'drum_speed': '67', 'mode': 'C',
    'weight': [2000.0, 1719.0, 'g'], 'volume': [2721.1, 0.0, 'ml'], 'density': [735.0, 'g', 1.0, 'l'],
    'density_roasted': [0.0, 'g', 1.0, 'l'], 'moisture_greens': 11.4, 'moisture_roasted': 0.0,
    'roasted_defects_weight': 0.0, 'greens_temp': 0.0, 'beansize_min': 0, 'beansize_max': 0,
    'whole_color': 0.0, 'ground_color': 0.0, 'color_system': 'Agtron', 'lcd_decimal_places': True,
    'batch_counter': -1, 'batch_prefix': 'B', 'roast_batch_prefix': 'P', 'roast_batch_nr': 336,
    'roast_batch_pos': 1, 'flag_on': False,
    'computed': {
        'CHARGE_ET': 210.8, 'DRY_time': 258.0, 'FCs_time': 518.0, 'FCs_ET': 207.4,
        'FCs_BT': 192.5, 'DROP_time': 617.0, 'DROP_ET': 213.0, 'DROP_BT': 203.2, 'totaltime': 617.0,
        'weight_loss': 14.1, 'moisture_loss': 11.4, 'AUC': 296.0, 'AUCbase': 150.0,
        'dry_phase_delta_temp': 33.3, 'mid_phase_delta_temp': 20.1, 'finish_phase_delta_temp': 5.9,
        'green_density': 735.0, 'roasted_density': 530.0, 'ambient_temperature': 22.5,
        'ambient_humidity': 55.0, 'ambient_pressure': 1013.2, 'BTU_batch': 1234.5, 'CO2_batch': 0.0,
        'BTU_roast': 880.0, 'CO2_roast': 41.75, 'BTU_preheat': 300.25, 'CO2_preheat': 0.0,
        'BTU_bbp': 10.0, 'CO2_bbp': 1.5, 'CO2_roast_per_green_kg': 12.25, 'CO2_batch_per_green_kg': 0.5,
        'BTU_batch_per_green_kg': 1.75, 'BTU_roast_per_green_kg': 2.0, 'KWH_batch_per_green_kg': 0.3,
        'KWH_roast_per_green_kg': 0.25, 'roast_defects_loss': 0.0, 'CHARGE_BT': 185.2,
    },
    'color_system_idx': 0,
}
BASE_SETTINGS = {
    'enabled': True, 'path': '/data/roasts', 'also_path': '', 'prefix': '', 'add_to_recent': True,
    'image': False, 'image_format': 'PDF',
}
DIR_POOL = ['/data/roasts', '/data/other', '/data/roasts/', '/nonexistent', '', '/exports']
STATE_KEYS_STR = ['title', 'beans', 'roasting_notes', 'cupping_notes', 'operator', 'organization',
                  'roaster_type', 'drum_speed', 'mode', 'color_system']
PIECES = ['a', 'B', 'x', '_', '-', ' ', '/', '\\', ':', '*', '?', '<', '>', '|', '"', "'", 'é', '日', '~',
          '(', ')', '.', '1', '0', '\t', '\\d', '\\n', '\\1', '\\g<0>', '\\\\', '\\.', '\\012', '\\0', '\\x']
ESC_VALUES = ['a\\d', 'x\\1y', 'q\\g<0>z', 'back\\\\slash', 'tab\\tx', 'oct\\101', 'bad\\', 'pct\\.',
              '\\g<name>', '\\8', 'nul\\0z', 'A/B:C?', '~date~', '~title', "'on'", '"off"', 'é日', ' sp ']
NUMS = [0.0, 1.0, 2000.0, 1718.9999999999998, 12.5, 0.1, 1e-5, 123456.789, 1e16, 3.0, 100.0, -4.25, 0.04,
        2.675, 0.125, 0.00012, 999.95, 5.0e-324, 1.5e15, -0.0]


def rnd_float(rng):
    return rng.choice(NUMS) if rng.random() < 0.6 else round(rng.uniform(-50, 3000), rng.randint(0, 6))


def rnd_text(rng, n=None):
    n = rng.randint(0, 14) if n is None else n
    return ''.join(rng.choice(PIECES) for _ in range(n))


def rnd_field_token(rng):
    name = rng.choice(FIELD_NAMES)
    cased = ''.join(c.upper() if rng.random() < 0.2 else c for c in name)
    return '~' + cased


def rnd_prefix(rng):
    parts = []
    for _ in range(rng.randint(1, 6)):
        r = rng.random()
        if r < 0.5:
            parts.append(rnd_field_token(rng))
        elif r < 0.6:
            parts.append(rng.choice(["'", '"']) + rnd_text(rng, rng.randint(0, 4)) + rng.choice(["'", '"']))
        elif r < 0.65:
            parts.append('\n')
        else:
            parts.append(rnd_text(rng, rng.randint(1, 4)))
    return ''.join(parts)


def rnd_roast_date(rng):
    d = datetime.date(1990, 1, 1) + datetime.timedelta(days=rng.randint(0, 17000))
    return [d.year, d.month, d.day, rng.randint(0, 23), rng.randint(0, 59), rng.randint(0, 59)]


def rnd_state_override(rng):
    s = {}
    if rng.random() < 0.5:
        s['title'] = rng.choice(['Roaster Scope', '', rnd_text(rng, 8), rng.choice(ESC_VALUES), rnd_field_token(rng)])
    if rng.random() < 0.4:
        s['beans'] = rng.choice(ESC_VALUES) + '\n' + rnd_text(rng, 10) + rng.choice(['', 'long beans name over thirty characters ok'])
    if rng.random() < 0.3:
        s['roasting_notes'] = rnd_text(rng, 20) + '\n' + rnd_text(rng, 5)
    if rng.random() < 0.2:
        s['cupping_notes'] = rnd_text(rng, 12)
    if rng.random() < 0.3:
        s['operator'] = rng.choice(ESC_VALUES + [rnd_text(rng, 6)])
    if rng.random() < 0.3:
        s['roast_date'] = rnd_roast_date(rng)
    if rng.random() < 0.3:
        s['now'] = rnd_roast_date(rng)
    if rng.random() < 0.4:
        s['batch_counter'] = rng.choice([-1, 0, 4, 99])
        s['roast_batch_nr'] = rng.choice([0, 1, 336])
    if rng.random() < 0.3:
        s['batch_prefix'] = rng.choice(['', 'B', 'roast ~date', rnd_text(rng, 3)])
    if rng.random() < 0.3:
        s['roast_batch_prefix'] = rng.choice(['', 'P', rnd_text(rng, 3)])
    if rng.random() < 0.3:
        s['flag_on'] = rng.random() < 0.5
    if rng.random() < 0.3:
        s['lcd_decimal_places'] = rng.random() < 0.5
    if rng.random() < 0.4:
        s['weight'] = [rnd_float(rng), rnd_float(rng), rng.choice(['g', 'kg', 'lb', 'oz'])]
    if rng.random() < 0.3:
        s['roaster_size'] = rnd_float(rng)
    if rng.random() < 0.3:
        s['roasted_defects_weight'] = rng.choice([0.0, 1.2345, 0.0004, 25.0])
    if rng.random() < 0.3:
        s['whole_color'] = rng.choice([0.0, 45.0, 100.0, 9.99])
    if rng.random() < 0.2:
        s['density'] = [rnd_float(rng), 'g', 1.0, rng.choice(['l', 'ml'])]
    if rng.random() < 0.2:
        s['beansize_max'] = rng.choice([0, 14, 18])
    if rng.random() < 0.3:
        s['computed'] = rnd_computed(rng)
    return s


def rnd_computed(rng):
    base = dict(BASE_STATE['computed'])
    keys = list(base)
    for k in keys:
        if rng.random() < 0.15:
            del base[k]
    for k in list(base):
        if rng.random() < 0.3:
            base[k] = rnd_float(rng)
    if rng.random() < 0.2:
        base['green_density'] = rng.choice([0.0, 735.0])
    if rng.random() < 0.2:
        base['roasted_density'] = rnd_float(rng)
    if rng.random() < 0.2:
        base['DROP_time'] = rng.choice([0.0, 60.0, 300.0, 617.0])
    if rng.random() < 0.15:
        base['FCs_time'] = rng.choice([-5.0, 0.0, 59.99, 600.0, 3600.5])
    if rng.random() < 0.15:
        base['test'] = 1.0
    if rng.random() < 0.15:
        base['roast_defects_loss'] = rnd_float(rng)
    if rng.random() < 0.15:
        base['weight_loss'] = rnd_float(rng)
    return base


def run_python_fn(state_ovr, prefix, preview):
    state = merged(BASE_STATE, state_ovr)
    h = Harness(state, BASE_SETTINGS)
    return h.generateFilename(prefix=prefix, previewmode=preview)


def merged(base, over):
    out = json.loads(json.dumps(base))
    for k, v in over.items():
        out[k] = v
    return out


def run_python_auto(state_ovr, settings_ovr, interactive, existing):
    state = merged(BASE_STATE, state_ovr)
    settings = merged(BASE_SETTINGS, settings_ovr)
    h = Harness(state, settings)
    QDir.existing = set(existing)
    QDir.cwd = '/'
    EVENTS.clear()
    h.automaticsave(interactive)
    return [list(e) for e in EVENTS]


def to_python_state(state: dict) -> dict:
    """Python gets dates and tuples as the Harness expects."""
    return state


def build_cases(rng: random.Random) -> tuple[list, list]:
    fn_cases = []
    edge_prefixes = [
        ('~date', 0), ('~title', 0), ("'~batch'~date", 0), ("'~batch'\"~date\"", 1), ("'x'", 0), ('', 0),
        ('no fields here', 0), ('~DATE~TIME', 2), ('~roastedweight/~ambtemp', 0), ('~yield~moisture', 0),
        ('~btubatchpergreenkg|~co2roastpergreenkg', 0), ('~colorwhole~colorground', 0),
        ('~fcstime_long_~droptime_long_~devtime_long', 0), ('~test~dtr', 0), ('~beans_10~beans', 0),
        ('~roastingnotes_15~cuppingnotes_10', 1), ('a\nb~title\n', 0), ('~mmm~ddd~yyyy~hour~minute', 0),
        ('~currtime~batch_long', 0), ('~densityloss~densityunits~weightunits', 0),
    ]
    for prefix, preview in edge_prefixes:
        fn_cases.append({'prefix': prefix, 'preview': preview, 'set': {}})
    fn_cases.append({'prefix': '~title', 'preview': 0, 'set': {'computed': {'green_density': 0.0, 'roasted_density': 1.0}}})
    fn_cases.append({'prefix': '~date', 'preview': 0, 'set': {'title': 'Roaster Scope'}})
    fn_cases.append({'prefix': '~date', 'preview': 0, 'set': {'title': 'Roaster Scope', 'roast_date': [2025, 1, 2, 3, 4, 5]}})
    for v in ESC_VALUES:
        fn_cases.append({'prefix': '~title~beans', 'preview': 0, 'set': {'title': v, 'beans': v}})
        fn_cases.append({'prefix': '~roastingnotes_30~operator', 'preview': 0, 'set': {'roasting_notes': v, 'operator': v}})
    while len(fn_cases) < CASES_FN:
        r = rng.random()
        st = rnd_state_override(rng)
        if r < 0.15:
            prefix = ''
        elif r < 0.25:
            prefix = rng.choice(['no tilde', '', 'plain-prefix'])
        else:
            prefix = rnd_prefix(rng)
        fn_cases.append({'prefix': prefix, 'preview': rng.choice([0, 0, 1, 2]), 'set': st})

    auto_cases = []
    for _ in range(CASES_AUTO):
        st = rnd_state_override(rng)
        sett = {}
        if rng.random() < 0.15:
            sett['enabled'] = False
        if rng.random() < 0.2:
            sett['path'] = ''
        if rng.random() < 0.3:
            sett['prefix'] = rnd_prefix(rng) if rng.random() < 0.7 else ''
        if rng.random() < 0.3:
            sett['also_path'] = rng.choice(DIR_POOL)
        if rng.random() < 0.4:
            sett['image'] = True
            sett['image_format'] = rng.choice(['PDF', 'PDF Report', 'SVG', 'CSV', 'JSON', 'Excel', 'Orbiter', 'PNG', 'JPEG'])
        if rng.random() < 0.3:
            sett['path'] = rng.choice(DIR_POOL)
        if rng.random() < 0.2:
            sett['add_to_recent'] = False
        if rng.random() < 0.2:
            st['flag_on'] = True
        existing = [d for d in DIR_POOL if d and rng.random() < 0.6]
        auto_cases.append({'interactive': rng.random() < 0.5, 'set': st, 'settings': sett, 'existing': existing})
    return fn_cases, auto_cases


def main():
    rng = random.Random(SEED)
    fn_cases, auto_cases = build_cases(rng)
    out_fn = []
    for i, c in enumerate(fn_cases):
        c_out = run_python_fn(c['set'], c['prefix'], c['preview'])
        out_fn.append({'id': f'fn{i}', 'prefix': c['prefix'], 'preview': c['preview'], 'set': c['set'], 'out': c_out})
    out_auto = []
    for i, c in enumerate(auto_cases):
        events = run_python_auto(c['set'], c['settings'], c['interactive'], c['existing'])
        out_auto.append({'id': f'auto{i}', 'interactive': c['interactive'], 'set': c['set'],
                         'settings': c['settings'], 'existing': c['existing'], 'events': events})
    fixture = {
        'generator': 'tests/gen_reference.py',
        'python': sys.version.split()[0],
        'source': 'src/artisanlib/main.py (generateFilename, parseAutosaveprefix, automaticsave, autosave)',
        'base_state': BASE_STATE,
        'base_settings': BASE_SETTINGS,
        'filename_cases': out_fn,
        'automatic_cases': out_auto,
    }
    FIXTURE.parent.mkdir(parents=True, exist_ok=True)
    FIXTURE.write_text(json.dumps(fixture, ensure_ascii=False, separators=(',', ':')) + '\n', encoding='utf-8')
    print(f'wrote {FIXTURE} ({FIXTURE.stat().st_size} bytes): {len(out_fn)} filename, {len(out_auto)} automatic cases')


if __name__ == '__main__':
    main()
