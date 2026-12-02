#!/usr/bin/env python3
# Generates the Python reference fixtures for artisan-transposer.
#
# Run as:  python3 -I gen_fixtures.py <artisan src dir> <profile.alog> <out dir>
#
# The real artisanlib/transposer.py is executed, with PyQt6 and the artisanlib
# dialog base class replaced by small stubs. The stub widgets record text, so
# the dialog's own preview and apply code produces the expected values. The
# helpers the dialog calls (stringtoseconds, stringfromseconds, float2float and
# the fit2str formatter from main.py) are extracted from their sources with
# `ast`, not re-typed. Nothing here touches the Artisan GUI.
import ast
import copy
import json
import math
import os
import re
import sys
import time as libtime
import types
import warnings
import logging
import functools
import typing
import collections.abc


import numpy

warnings.filterwarnings('ignore', category=numpy.exceptions.RankWarning)

SRC, PROFILE, OUT = sys.argv[1], sys.argv[2], sys.argv[3]
STRIDE_TIMEX = 4      # sample stride for timex / temp2 in the fixtures
STRIDE_EXTRA = 20     # sample stride for each extratimex curve


# ---------------------------------------------------------------- stubs
class Any:
    """Permissive stand-in for any Qt object: every attribute and call works."""
    def __init__(self, *a, **k):
        pass

    def __call__(self, *a, **k):
        return Any()

    def __getattr__(self, name):
        if name.startswith('__'):
            raise AttributeError(name)
        return Any()

    def __bool__(self):
        return False

    def __iter__(self):
        return iter(())

    def __len__(self):
        return 0

    def __getitem__(self, k):
        return Any()

    def __add__(self, o):
        return Any()
    __radd__ = __sub__ = __rsub__ = __mul__ = __rmul__ = __truediv__ = __add__
    __or__ = __ror__ = __and__ = __add__


class StubMeta(type):
    def __getattr__(cls, name):
        if name.startswith('__'):
            raise AttributeError(name)
        return Any()


def stub(name, base=Any):
    return StubMeta(name, (base,), {})


class QRegularExpression(Any):
    def __init__(self, pattern=''):
        self.pattern = pattern


class QTableWidgetItem(Any):
    def __init__(self, text=''):
        self._t = text

    def text(self):
        return self._t

    def setText(self, t):
        self._t = t


class QLineEdit(Any):
    def __init__(self, text=''):
        self._t = text
        self.editingFinished = Any()

    def text(self):
        return self._t

    def setText(self, t):
        self._t = t


class QLabel(QLineEdit):
    pass


class QTableWidget(Any):
    def __init__(self, *a, **k):
        self.items = {}

    def setItem(self, r, c, item):
        self.items[(r, c)] = item

    def clear(self):
        self.items = {}


class QApplication(Any):
    @staticmethod
    def translate(_ctx, text, *_a, **_k):
        return text


class QDateTime(Any):
    @staticmethod
    def currentDateTime():
        return FakeDateTime()


class FakeDateTime:
    def toSecsSinceEpoch(self):
        return 1767225600


def pyqtSlot(*_a, **_k):
    return lambda f: f


def _stub_module(name, attrs):
    m = types.ModuleType(name)
    m.__dict__.update(attrs)
    m.__getattr__ = lambda n: stub(n)
    return m


QtCoreAttrs = {'Qt': stub('Qt'), 'pyqtSlot': pyqtSlot, 'QSettings': stub('QSettings'),
               'QRegularExpression': QRegularExpression, 'QDateTime': QDateTime}
QtWidgetsAttrs = {'QApplication': QApplication, 'QTableWidget': QTableWidget,
                  'QTableWidgetItem': QTableWidgetItem, 'QLineEdit': QLineEdit, 'QLabel': QLabel}
sys.modules['PyQt6'] = _stub_module('PyQt6', {})
sys.modules['PyQt6.QtCore'] = _stub_module('PyQt6.QtCore', QtCoreAttrs)
sys.modules['PyQt6.QtGui'] = _stub_module('PyQt6.QtGui', {'QRegularExpressionValidator': stub('QRegularExpressionValidator')})
sys.modules['PyQt6.QtWidgets'] = _stub_module('PyQt6.QtWidgets', QtWidgetsAttrs)


class ArtisanDialog(Any):
    def __init__(self, parent, aw):
        self.aw = aw
        self.dialogbuttons = Any()


sys.modules['artisanlib'] = types.ModuleType('artisanlib')
sys.modules['artisanlib.dialogs'] = _stub_module('artisanlib.dialogs', {'ArtisanDialog': ArtisanDialog})


def extract_functions(path, names, class_name=None):
    """Compile the named top-level (or class-level) functions from a source file, without decorators."""
    tree = ast.parse(open(path, encoding='utf-8').read(), filename=path)
    scope = tree.body
    if class_name is not None:
        scope = next(n for n in tree.body if isinstance(n, ast.ClassDef) and n.name == class_name).body
    nodes = []
    for n in scope:
        if isinstance(n, ast.FunctionDef) and n.name in names:
            n.decorator_list = []
            nodes.append(n)
    found = {n.name for n in nodes}
    missing = set(names) - found
    assert not missing, f'missing {missing} in {path}'
    return nodes


util_nodes = extract_functions(os.path.join(SRC, 'artisanlib/util.py'),
                               {'stringtoseconds', 'stringfromseconds', 'float2float'})
util_ns = {'math': math, 'numpy': numpy, 'functools': functools}
exec(compile(ast.Module(util_nodes, []), 'util.py', 'exec'), util_ns)
sys.modules['artisanlib.util'] = _stub_module('artisanlib.util', {
    'stringtoseconds': util_ns['stringtoseconds'],
    'stringfromseconds': util_ns['stringfromseconds'],
    'float2float': util_ns['float2float'],
})

fit_nodes = extract_functions(os.path.join(SRC, 'artisanlib/main.py'), {'fit2str'}, class_name='ApplicationWindow')
fit_ns = {'numpy': numpy, '_log': logging.getLogger('main')}
exec(compile(ast.Module(fit_nodes, []), 'main.py', 'exec'), fit_ns)
fit2str = fit_ns['fit2str']

# ---------------------------------------------------------------- transposer module
TRANSPOSER = os.path.join(SRC, 'artisanlib/transposer.py')
tsrc = open(TRANSPOSER, encoding='utf-8').read()
tmod = types.ModuleType('artisanlib.transposer')
tmod.__file__ = TRANSPOSER
exec(compile(tsrc, TRANSPOSER, 'exec'), tmod.__dict__)
Dlg = tmod.profileTransformatorDlg


class FakeQmc:
    pass


class FakeAW:
    def __init__(self, prof):
        q = FakeQmc()
        q.timex = list(prof['timex'])
        q.temp2 = list(prof['temp2'])
        q.extratimex = [list(x) for x in prof['extratimex']]
        q.timeindex = list(prof['timeindex'])
        q.timeindexB = [0] * 8
        q.timeB = []
        q.temp2B = []
        q.backgroundprofile = None
        q.transMappingMode = 0
        q.mode = prof['mode']
        q.roastUUID = prof['roastUUID']
        q.roastdate = None
        q.roastepoch = prof['roastepoch']
        q.roasttzoffset = prof['roasttzoffset']
        q.roastbatchnr = prof['roastbatchnr']
        q.safesaveflag = False
        q.l_event_flags_dict = {}
        q.l_annotations_dict = {}
        for name in ('fileDirty', 'fileClean', 'timealign', 'redraw'):
            setattr(q, name, lambda *a, **k: None)
        self.qmc = q
        self.curFile = None
        self.fit2str = fit2str

    def setCurrentFile(self, *a, **k):
        pass

    def autoAdjustAxis(self, *a, **k):
        pass


def make_dialog(prof, mode):
    aw = FakeAW(prof)
    aw.qmc.transMappingMode = mode
    return Dlg(None, aw)


# ---------------------------------------------------------------- helpers
def finite(x):
    assert x is None or (isinstance(x, (int, float)) and math.isfinite(x)), x
    return x


def fmt_time(sec):
    return util_ns['stringfromseconds'](sec, True)


def fmt_temp(t):
    return f'{t:.1f}'


def sample_indices(n, stride, events):
    idx = set(range(0, n, stride)) | {n - 1}
    for e in events:
        for k in (e - 1, e, e + 1):
            if 0 <= k < n:
                idx.add(k)
    return sorted(idx)


def read_values(lst, idx):
    return {'idx': idx, 'val': [finite(float(lst[i])) for i in idx]}


def _set(widgets, i, t):
    if widgets[i] is not None:
        widgets[i].setText(t)


def run_scenario(prof, mode, sc):
    dlg = make_dialog(prof, mode)
    ti = dlg.aw.qmc.timeindex
    targets = sc['targets']
    # set the text fields as the user would
    for i, t in enumerate(targets['time']):
        if t:
            # no widget for an event the profile lacks: the user cannot type it
            if dlg.time_target_widgets[i] is not None:
                dlg.time_target_widgets[i].setText(t)
    for i, t in enumerate(targets['phase_time']):
        if t:
            dlg.phases_target_widgets_time[i].setText(t)
    for i, t in enumerate(targets['phase_percent']):
        if t:
            dlg.phases_target_widgets_percent[i].setText(t)
    for i, t in enumerate(targets['temp']):
        if t:
            if dlg.temp_target_widgets[i] is not None:
                dlg.temp_target_widgets[i].setText(t)

    out = {'name': sc['name'], 'targets': targets}
    # preview (updateTimeResults / updateTempResults write the result widgets)
    try:
        dlg.updateTimeResults()
        dlg.updateTempResults()
    except Exception as e:  # recorded: the Rust side must report an error too
        out['preview_error'] = type(e).__name__
    def wtext(w):
        return w.text() if w is not None else None
    res = [wtext(dlg.time_result_widgets[i]) for i in range(4)]
    if all(not r for r in res):
        out['time_preview'] = None
    else:
        # numeric results come from the dialog's own calculation with the targets it holds now
        secs = dlg.calcTimeResults()
        out['time_preview'] = {'texts': res,
                               'phase_texts': [wtext(dlg.phases_result_widgets[i]) for i in range(3)],
                               'seconds': [finite(float(s)) for s in secs]}
    temp_texts = [wtext(dlg.temp_result_widgets[i]) for i in range(5)]
    if all(not t for t in temp_texts) and not dlg.temp_formula.text():
        out['temp_preview'] = None
    else:
        vals, fit = dlg.calcTempResults()
        out['temp_preview'] = {'texts': [t if t else None for t in temp_texts],
                               'values': [None if v is None else finite(float(v)) for v in vals],
                               'formula': dlg.temp_formula.text()}

    # apply, as the Apply button does, on a fresh dialog
    dlg_apply = make_dialog(prof, mode)
    for i, t in enumerate(targets['time']):
        if t:
            _set(dlg_apply.time_target_widgets, i, t)
    for i, t in enumerate(targets['phase_time']):
        if t:
            dlg_apply.phases_target_widgets_time[i].setText(t)
    for i, t in enumerate(targets['phase_percent']):
        if t:
            dlg_apply.phases_target_widgets_percent[i].setText(t)
    for i, t in enumerate(targets['temp']):
        if t:
            _set(dlg_apply.temp_target_widgets, i, t)
    try:
        dlg_apply.apply()
        q = dlg_apply.aw.qmc
        ev = [e for e in (ti[1], ti[2], ti[4], ti[6]) if e > 0] + [ti[0]]
        n = len(q.timex)
        out['apply'] = {
            'timex': read_values(q.timex, sample_indices(n, STRIDE_TIMEX, ev)),
            'temp2': read_values(q.temp2, sample_indices(len(q.temp2), STRIDE_TIMEX, ev)),
            'extratimex': [read_values(c, sample_indices(len(c), STRIDE_EXTRA, ev)) for c in q.extratimex],
            'roastUUID': q.roastUUID,
            'roastepoch': q.roastepoch,
            'roasttzoffset': q.roasttzoffset,
            'roastbatchnr': q.roastbatchnr,
            'flags_cleared': q.l_event_flags_dict == {} and q.l_annotations_dict == {},
        }
    except Exception as e:
        out['apply_error'] = type(e).__name__
    # the time and temperature applied flags, as applyTimeTransformation returns them
    dlg_flags = make_dialog(prof, mode)
    for i, t in enumerate(targets['time']):
        if t:
            _set(dlg_flags.time_target_widgets, i, t)
    for i, t in enumerate(targets['phase_time']):
        if t:
            dlg_flags.phases_target_widgets_time[i].setText(t)
    for i, t in enumerate(targets['phase_percent']):
        if t:
            dlg_flags.phases_target_widgets_percent[i].setText(t)
    for i, t in enumerate(targets['temp']):
        if t:
            _set(dlg_flags.temp_target_widgets, i, t)
    try:
        out['time_applied'] = bool(dlg_flags.applyTimeTransformation())
        out['temp_applied'] = bool(dlg_flags.applyTempTransformation())
    except Exception as e:
        out['flags_error'] = type(e).__name__
    return out


def scenarios(prof):
    times = [None] * 4
    temps = [None] * 5
    ti = prof['timeindex']
    # profile values, derived from the same arithmetic the dialog uses
    offset = prof['timex'][ti[0]]
    for k, ev in enumerate((1, 2, 4, 6)):
        if ti[ev] != 0:
            times[k] = prof['timex'][ti[ev]] - offset
    for k, ev in enumerate((0, 1, 2, 4, 6)):
        if (ev == 0 and ti[0] == -1) or (ev != 0 and ti[ev] == 0):
            continue
        temps[k] = prof['temp2'][ti[ev]]
    d, f, s, p = times
    c, dt, ft, sct, dr = temps
    assert d and f and p, (times, temps)
    empty = lambda: {'phase_time': [''] * 3, 'phase_percent': [''] * 3, 'time': [''] * 4, 'temp': [''] * 5}

    def T(**kw):
        t = empty()
        for k, v in kw.items():
            t[k] = v
        return t

    tv = lambda x: fmt_time(x)
    S = []
    S.append(('none', T()))
    S.append(('time_all', T(time=[tv(d * 0.9), tv(f * 0.95), '05:00', tv(p * 1.02)])))
    S.append(('time_dry_drop_only', T(time=[tv(d * 1.05), '', '', tv(p * 0.97)])))
    S.append(('time_fcs_drop_gap', T(time=['', tv(f * 1.02), '', tv(p * 0.99)])))
    S.append(('time_unparsable_ignored', T(time=['abc', tv(f), '', ''])))
    S.append(('phase_absolute_and_relative', T(phase_time=[tv(d * 0.9), tv(f - d), '']))
    )
    S.append(('phase_percent_dry_and_drop', T(phase_percent=['35', '', '20.5'])))
    S.append(('phase_mixed', T(phase_time=['', '02:30', ''], phase_percent=['', '', '98'])))
    S.append(('phase_and_time_both', T(phase_time=[tv(d * 0.9), '', ''], time=['', tv(f * 0.95), '', ''])))
    S.append(('temp_drop_only', T(temp=['', '', '', '', fmt_temp(dr - 3)])))
    S.append(('temp_dry_drop', T(temp=['', fmt_temp(dt + 2), '', '', fmt_temp(dr + 1)])))
    S.append(('temp_three_formula', T(temp=['', fmt_temp(dt + 2), fmt_temp(ft + 1), '', fmt_temp(dr + 1)])))
    S.append(('temp_all_five', T(temp=[fmt_temp(c * 0.98), fmt_temp(dt + 2), fmt_temp(ft + 1),
                                       fmt_temp(sct) if sct else '', fmt_temp(dr + 1)])))
    S.append(('temp_unparsable_error', T(temp=['', 'x', '', '', ''])))
    S.append(('time_and_temp', T(time=[tv(d * 0.92), tv(f * 0.96), '', tv(p * 1.01)],
                                 temp=[fmt_temp(c * 0.98), fmt_temp(dt + 2), '', '', fmt_temp(dr + 1)])))
    S.append(('phases_and_temp', T(phase_time=[tv(d * 0.9), '', ''],
                                   temp=['', fmt_temp(dt + 1), fmt_temp(ft + 3), '', fmt_temp(dr)])))
    return S


MODE_NAMES = {0: 'discrete', 1: 'linear', 2: 'quadratic'}


def main():
    prof = ast.literal_eval(open(PROFILE, encoding='utf-8').read())
    os.makedirs(OUT, exist_ok=True)

    # profile-level displays, from a fresh dialog in each mode (mode does not affect them)
    dlg0 = make_dialog(prof, 0)
    phase_items = [dlg0.phasestable.items.get((0, i)) for i in range(3)]
    time_items = [dlg0.timetable.items.get((0, i)) for i in range(4)]
    temp_items = [dlg0.temptable.items.get((0, i)) for i in range(5)]
    helpers = {
        'profile': {
            'timeindex': list(prof['timeindex']),
            'phase_texts': [it.text() if it is not None else None for it in phase_items],
            'time_texts': [it.text() if it is not None else None for it in time_items],
            'temp_texts': [it.text() if it is not None else None for it in temp_items],
            'mode': prof['mode'],
        },
        'timezone': libtime.timezone,
    }

    # validators: the dialog's own regex patterns, under Python's full-match
    pats = {'time': dlg0.regextime.pattern, 'temp': dlg0.regextemp.pattern, 'percent': dlg0.regexpercent.pattern}
    valid_cases = ['', '0:00', '12:59', '-1:05', '123:05', '1h30', '1,30', '1234:00', '12:60', '12:6', '12',
                   ':30', '-:30', '1:30:00', 'a:00', '12:5x', ' 1:30', '999.9', '.5', '5.', '.', '1234', '12.34',
                   '42', '4.5', '100', '99.9', '-5:00', '0h00', '9h59']
    helpers['validators'] = {
        'patterns': pats,
        'cases': [{'text': t,
                   'time': re.fullmatch(pats['time'], t) is not None,
                   'temp': re.fullmatch(pats['temp'], t) is not None,
                   'percent': re.fullmatch(pats['percent'], t) is not None} for t in valid_cases],
    }
    fix_in = ['12', '12:', '12:0', '12:34', '1h3', '', '5:', '7:8']
    tmod_validator = tmod.MyQRegularExpressionValidator
    helpers['fixup'] = [{'text': t, 'out': tmod_validator.fixup(None, t)} for t in fix_in]

    # stringtoseconds: value or error
    ts_in = ['00:00', '03:45', '-00:30', '-1:05', '1h30', '-2h15', '12:34', '', ':30', '1:x', '1:2:3', '+1:30', ' 1:30', '0h0']
    st = []
    for t in ts_in:
        try:
            st.append({'text': t, 'value': util_ns['stringtoseconds'](t)})
        except Exception as e:
            st.append({'text': t, 'error': type(e).__name__})
    helpers['stringtoseconds'] = st

    # fit2str and calcDiscretefits, on fixed inputs
    fit_in = [[1.0, 0.0], [0.5, -3.0], [-0.25, 0.0, 10.0], [0.0, 0.0, 0.0], [2.0, -1.0, 0.0], [1.0, 2.0, 3.0],
              [0.0, 1.0], [-1.0, 0.0, -1.0], [0.00049, 0.0, 0.00151]]
    helpers['fit2str'] = [{'coeffs': c, 'text': fit2str(numpy.array(c))} for c in fit_in]

    disc_in = [
        ([0, 10.0, 20.0, 30.0, 40.0], [0, 12.0, None, 35.0, 44.0]),
        ([0, 10.0, None, 30.0, 40.0], [0, None, 15.0, 32.0, None]),
        ([None, 10.0, 20.0, 30.0, 40.0], [None, 11.0, 22.0, 33.0, 44.0]),
        ([0, 10.0, 10.0, 30.0, 40.0], [0, 11.0, 13.0, 30.0, 41.0]),
        ([0, 10.0, 20.0], [0, None, None]),
        ([5.0, 5.0], [7.0, 9.0]),
    ]
    dfits = []
    for src, tgt in disc_in:
        fits = tmod.profileTransformatorDlg.calcDiscretefits(src, tgt)
        dfits.append({'sources': src, 'targets': tgt,
                      'fits': [None if f is None else [float(x) for x in f] for f in fits]})
    helpers['discrete_fits'] = dfits

    # polyfit with the RankWarning flag, as the dialog's warnings-as-errors would see it
    pf_in = [([0.0, 1.0, 2.0, 3.0], [1.0, 2.0, 5.0, 10.0], 2), ([0.0, 2.0], [1.0, 5.0], 1),
             ([2.0, 2.0], [1.0, 3.0], 1), ([0.0, 1.0, 2.0, 3.0], [0.1, 0.9, 2.2, 2.8], 1),
             ([0.0, 90.0, 150.0, 300.0, 600.0], [0.0, 85.0, 140.0, 250.0, 500.0], 2),
             ([0.0, 0.0, 5.0], [0.0, 1.0, 4.0], 2)]
    pf = []
    for x, y, d in pf_in:
        with warnings.catch_warnings(record=True) as w:
            warnings.simplefilter('always')
            c = numpy.polyfit(x, y, d)
        full = not any(issubclass(x_.category, numpy.exceptions.RankWarning) for x_ in w)
        pf.append({'x': x, 'y': y, 'deg': d, 'coeffs': [float(v) for v in c], 'full_rank': full})
    helpers['polyfit'] = pf

    with open(os.path.join(OUT, 'helpers.json'), 'w', encoding='utf-8') as fh:
        json.dump(helpers, fh, separators=(',', ':'))

    for mode in (0, 1, 2):
        cases = []
        for name, targets in scenarios(prof):
            sc = {'name': name, 'targets': targets}
            cases.append(run_scenario(prof, mode, sc))
        doc = {'mode': mode, 'mode_name': MODE_NAMES[mode], 'scenarios': cases}
        with open(os.path.join(OUT, f'transposer_{MODE_NAMES[mode]}.json'), 'w', encoding='utf-8') as fh:
            json.dump(doc, fh, separators=(',', ':'))
    print('wrote fixtures to', OUT)


if __name__ == '__main__':
    main()
