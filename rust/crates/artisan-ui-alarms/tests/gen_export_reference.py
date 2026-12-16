#!/usr/bin/env python3
"""Reference output for artisan-ui-alarms: Python's alarm table save and .alrm export.

Usage: python3 -I gen_export_reference.py <repo root> <out.json>

`AlarmDlg.savealarms` and `AlarmDlg.exportalarmsJSON` in src/artisanlib/alarms.py are taken from the
source by ast and run unchanged, against stub widgets that hold the cell states of a hand-built
table. `comma2dot` is taken from util.py the same way, and `menuidx2alarmtime` from canvas.py.
Qt, the application and the rest of the dialog are not loaded.

The output JSON holds, per case, the widget states given and what Python writes: the `.alrm` text
and the `qmc` alarm lists after savealarms. The Rust test (tests/python_export.rs) replays the same
widget states through AlarmTableView's setters and compares the bytes.

Python 3 only, no numpy, no PyQt.
"""
import ast
import json
import logging
import os
import sys
import tempfile
import textwrap
from types import SimpleNamespace
from typing import cast, Final  # noqa: F401 (names used by the extracted code)

ROOT, OUT = sys.argv[1], sys.argv[2]
SRC = os.path.join(ROOT, 'src', 'artisanlib')
ALARMS = os.path.join(SRC, 'alarms.py')
CANVAS = os.path.join(SRC, 'canvas.py')
UTIL = os.path.join(SRC, 'util.py')


def read(path):
    with open(path, encoding='utf-8') as f:
        return f.read()


def function_source(path, name):
    """Source text of the first function called `name` in `path`, dedented."""
    source = read(path)
    for node in ast.walk(ast.parse(source)):
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)) and node.name == name:
            return textwrap.dedent(ast.get_source_segment(source, node))
    raise SystemExit(f'{name} not found in {path}')


def menuidx2alarmtime():
    for node in ast.walk(ast.parse(read(CANVAS))):
        if isinstance(node, ast.AnnAssign) and isinstance(node.target, ast.Attribute) \
                and node.target.attr == 'menuidx2alarmtime':
            return ast.literal_eval(node.value)
    raise SystemExit('menuidx2alarmtime not found')


# Stubs for the names the extracted code refers to.
class QT:
    """QTime with minute() and second()."""
    def __init__(self, minute, second):
        self._m, self._s = minute, second

    def minute(self):
        return self._m

    def second(self):
        return self._s


class Item:
    def __init__(self, widget):
        self._w = widget

    def widget(self):
        return self._w


class Layout:
    def __init__(self, widget):
        self._w = widget

    def itemAt(self, _i):
        return Item(self._w)


class Cell:
    """One cell widget. Only the methods the save code calls are modelled."""
    def __init__(self, checked=False, text='', index=0, minute=0, second=0, beep=None):
        self._checked, self._text, self._index = checked, text, index
        self._time, self._beep = QT(minute, second), beep

    def isChecked(self):
        return self._checked

    def text(self):
        return self._text

    def currentIndex(self):
        return self._index

    def time(self):
        return self._time

    def layout(self):
        return None if self._beep is None else Layout(self._beep)


class FakeTable:
    def __init__(self, cells, rows):
        self._cells, self._rows = cells, rows

    def sortItems(self, _column):
        pass  # rows are given in table (Nr) order

    def rowCount(self):
        return self._rows

    def cellWidget(self, row, column):
        return self._cells[(row, column)]


def build_cells(rows):
    """The cell widgets of savealarms' columns 1..11, as the dialog holds them."""
    cells = {}
    for i, r in enumerate(rows):
        minute, second = (int(x) for x in r['offset'].split(':'))
        cells[(i, 1)] = Cell(checked=r['flag'])
        cells[(i, 2)] = Cell(text=r['guard'])
        cells[(i, 3)] = Cell(text=r['negguard'])
        cells[(i, 4)] = Cell(index=r['time_index'])
        cells[(i, 5)] = Cell(minute=minute, second=second)
        cells[(i, 6)] = Cell(index=r['source_index'])
        cells[(i, 7)] = Cell(index=r['cond_index'])
        cells[(i, 8)] = Cell(text=r['temp'])
        cells[(i, 9)] = Cell(index=r['action_index'])
        cells[(i, 10)] = Cell(beep=Cell(checked=r['beep']))
        cells[(i, 11)] = Cell(text=r['desc'])
    return cells


def main():
    comma2dot_src = function_source(UTIL, 'comma2dot')
    ns = {
        'cast': cast, 'Final': Final, 'sys': sys, 'os': os,
        '_log': logging.getLogger('alarms-reference'),
        'QApplication': SimpleNamespace(translate=lambda _ctx, text, *_a: text),
        'QCheckBox': object, 'QLineEdit': object, 'MyQComboBox': object,
        'QTimeEdit': object, 'QWidget': object,
    }
    exec(comma2dot_src, ns)  # comma2dot
    for name in ('savealarms', 'exportalarmsJSON'):
        exec(function_source(ALARMS, name), ns)

    cases = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'python_export_cases.json'), encoding='utf-8'))
    results = []
    for case in cases:
        rows = case['rows']
        qmc = SimpleNamespace(
            menuidx2alarmtime=menuidx2alarmtime(), adderror=lambda *_a: None,
            alarmflag=[], alarmguard=[], alarmnegguard=[], alarmtime=[], alarmoffset=[],
            alarmcond=[], alarmstate=[], alarmsource=[], alarmtemperature=[], alarmaction=[],
            alarmbeep=[], alarmstrings=[], loadalarmsfromprofile=False, loadalarmsfrombackground=False,
        )
        aw = SimpleNamespace(qmc=qmc, QTime2time=lambda t: t.minute() * 60 + t.second())
        dialog = SimpleNamespace(
            alarmtable=FakeTable(build_cells(rows), len(rows)), aw=aw,
            loadAlarmsFromProfile=Cell(checked=case.get('load_from_profile', False)),
            loadAlarmsFromBackground=Cell(checked=case.get('load_from_background', False)),
        )
        dialog.savealarms = lambda d=dialog: ns['savealarms'](d)
        dialog.exportalarmsJSON = lambda fn, d=dialog: ns['exportalarmsJSON'](d, fn)
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, 'out.alrm')
            ok = dialog.exportalarmsJSON(path)
            text = read(path)
        results.append({
            'name': case['name'],
            'rows': rows,
            'load_from_profile': case.get('load_from_profile', False),
            'load_from_background': case.get('load_from_background', False),
            'ok': ok,
            'expected_alrm': text,
            'qmc': {
                'alarmflag': qmc.alarmflag, 'alarmguard': qmc.alarmguard,
                'alarmnegguard': qmc.alarmnegguard, 'alarmtime': qmc.alarmtime,
                'alarmoffset': qmc.alarmoffset, 'alarmcond': qmc.alarmcond,
                'alarmsource': qmc.alarmsource, 'alarmtemperature': qmc.alarmtemperature,
                'alarmaction': qmc.alarmaction, 'alarmbeep': qmc.alarmbeep,
                'alarmstrings': qmc.alarmstrings,
            },
        })
    with open(OUT, 'w', encoding='utf-8') as f:
        json.dump(results, f, ensure_ascii=False, indent=1)
        f.write('\n')


if __name__ == '__main__':
    main()
