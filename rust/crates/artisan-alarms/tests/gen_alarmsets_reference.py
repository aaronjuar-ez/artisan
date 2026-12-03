#!/usr/bin/env python3
"""Reference results for artisan-alarms' stored alarm sets, from Artisan's own Python code.

Usage: python3 -I gen_alarmsets_reference.py <repo root> <out.json>

The functions under test are taken from the sources by ast and run unchanged:
  * src/artisanlib/canvas.py, class tgraphcanvas: emptyAlarmSet, makeAlarmSet, lists2AlarmSet,
    alarmSet2Lists, getAlarmSet, setAlarmSet, selectAlarmSet, findAlarmSet.
  * src/artisanlib/alarms.py, class AlarmDlg: setAlarmSetLabels, setAlarmSet (Store Alarm Set),
    setAlarmTable (Activate Alarm Set).
Decorators are dropped and annotations are removed. The stubs are a Semaphore, two combo box
and line edit widgets, and a label; Qt is not used.

Each case starts with no sets, then runs a sequence of operations:
  table   the alarm table as savealarms() leaves it (alarms.py:748-800). The row-to-list mapping
          is written here, from those lines, and is not taken from the Python code.
  store   Store Alarm Set with the combo box at index n and the label field at `label`
  activate Activate Alarm Set with the combo box at index n
  select  canvas.selectAlarmSet(n), the path of an `alarmset(<n>)` script command
  find    canvas.findAlarmSet(label)
  lists   canvas.lists2AlarmSet(items), the settings loader's conversion (main.py:18631)

After each operation the state is written: the ten sets (alarmSet2Lists), alarmsetlabel, the
table lists, and the operation's result. tests/sets_reference.rs replays the same operations
and compares every field.

The fixture is generated with a fixed seed and checked in. Re-run this script whenever the
Python code changes.
"""
import ast
import json
import os
import random
import sys
import types

ROOT, OUT = sys.argv[1], sys.argv[2]
CANVAS = os.path.join(ROOT, 'src', 'artisanlib', 'canvas.py')
ALARMS = os.path.join(ROOT, 'src', 'artisanlib', 'alarms.py')

NALARMS_MAX = 6
COUNT = 10  # ALARMSET_COUNT, canvas.py:263
CASES = 100
OPS_PER_CASE = 14
SEED = 20260302


def find_class(path, name):
    tree = ast.parse(open(path, encoding='utf-8').read())
    for node in tree.body:
        if isinstance(node, ast.ClassDef) and node.name == name:
            return node
    raise SystemExit(f'class {name} not found in {path}')


def method_source(cls, name):
    for item in cls.body:
        if isinstance(item, ast.FunctionDef) and item.name == name:
            static = any(isinstance(d, ast.Name) and d.id == 'staticmethod' for d in item.decorator_list)
            item.decorator_list = [ast.Name(id='staticmethod', ctx=ast.Load())] if static else []
            item.returns = None
            for arg in item.args.args:
                arg.annotation = None
            return ast.unparse(item)
    raise SystemExit(f'{cls.name}.{name} not found')


def build_class(path, cls_name, new_name, methods):
    cls = find_class(path, cls_name)
    body = '\n'.join(textwrap_indent(method_source(cls, m)) for m in methods)
    return f'class {new_name}:\n{body}\n'


def textwrap_indent(text):
    return '\n'.join('    ' + line if line else line for line in text.splitlines())


class Semaphore:
    def acquire(self, n=1):
        return True

    def release(self, n=1):
        return None

    def available(self):
        return 1


class ComboBox:
    def __init__(self):
        self.items = []
        self.index = -1

    def clear(self):
        self.items = []

    def addItems(self, items):
        self.items.extend(items)

    def currentIndex(self):
        return self.index

    def setCurrentIndex(self, i):
        self.index = i


class LineEdit:
    def __init__(self, text=''):
        self._text = text

    def text(self):
        return self._text

    def setText(self, text):
        self._text = text


class Label:
    def setText(self, text):
        self.text = text


CANVAS_METHODS = ['emptyAlarmSet', 'makeAlarmSet', 'lists2AlarmSet', 'alarmSet2Lists', 'getAlarmSet',
                  'setAlarmSet', 'selectAlarmSet', 'findAlarmSet']
DLG_METHODS = ['setAlarmSetLabels', 'setAlarmSet', 'setAlarmTable']

# AlarmSet is a TypedDict in atypes.py, so makeAlarmSet returns a plain dict.
ns = {'AlarmSet': dict}
exec(build_class(CANVAS, 'tgraphcanvas', 'tgraphcanvas', CANVAS_METHODS), ns)
exec(build_class(ALARMS, 'AlarmDlg', 'AlarmDlg', DLG_METHODS), ns)
tgraphcanvas = ns['tgraphcanvas']
AlarmDlg = ns['AlarmDlg']
# Class constants (canvas.py:263 and 264).
tgraphcanvas.ALARMSET_COUNT = COUNT
tgraphcanvas.ALARMSET_ITEMS = 12

TABLE_KEYS = ['alarmflag', 'alarmguard', 'alarmnegguard', 'alarmtime', 'alarmoffset', 'alarmsource',
              'alarmcond', 'alarmtemperature', 'alarmaction', 'alarmbeep', 'alarmstrings']


def new_qmc():
    qmc = tgraphcanvas()
    qmc.alarmSemaphore = Semaphore()
    qmc.alarmsets = [qmc.emptyAlarmSet() for _ in range(COUNT)]
    qmc.alarmsetlabel = ''
    qmc.alarmsfile = ''
    qmc.alarmstate = []
    for k in TABLE_KEYS:
        setattr(qmc, k, [])
    return qmc


def new_dialog(qmc):
    dlg = AlarmDlg()
    dlg.aw = types.SimpleNamespace(qmc=qmc)
    dlg.transferalarmsetcombobox = ComboBox()
    dlg.transferalarmesetcurrentset = LineEdit(qmc.alarmsetlabel)
    dlg.alarmsfile = Label()
    return dlg


def savealarms_lists(rows):
    """The table lists savealarms() writes (alarms.py:754-800), from rows of raw values."""
    return {
        'alarmflag': [int(r['enabled']) for r in rows],
        'alarmguard': [r['guard'] for r in rows],
        'alarmnegguard': [r['negguard'] for r in rows],
        'alarmtime': [r['time'] for r in rows],
        'alarmoffset': [r['offset'] for r in rows],
        'alarmsource': [r['source'] for r in rows],
        'alarmcond': [r['cond'] for r in rows],
        'alarmtemperature': [float(r['temperature']) for r in rows],
        'alarmaction': [r['action'] for r in rows],
        'alarmbeep': [int(r['beep']) for r in rows],
        'alarmstrings': [r['description'] for r in rows],
    }


def set_items(aset):
    """alarmSet2Lists, as the twelve items in the fixture."""
    return [aset['label'], aset['flags'], aset['guards'], aset['negguards'], aset['times'],
            aset['offsets'], aset['sources'], aset['conditions'], aset['temperatures'],
            aset['actions'], aset['beeps'], aset['alarmstrings']]


def table_state(qmc):
    return {
        'label': qmc.alarmsetlabel,
        'flags': list(qmc.alarmflag),
        'guards': list(qmc.alarmguard),
        'negguards': list(qmc.alarmnegguard),
        'times': list(qmc.alarmtime),
        'offsets': list(qmc.alarmoffset),
        'sources': list(qmc.alarmsource),
        'conditions': list(qmc.alarmcond),
        'temperatures': list(qmc.alarmtemperature),
        'actions': list(qmc.alarmaction),
        'beeps': list(qmc.alarmbeep),
        'alarmstrings': list(qmc.alarmstrings),
    }


def snapshot(qmc, result):
    return {
        'sets': [set_items(s) for s in qmc.alarmsets],
        'label': qmc.alarmsetlabel,
        'table': set_items(table_state(qmc)),
        'result': result,
    }


TIMES = [-1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]
SOURCES = [-3, -2, -1, 0, 1, 2, 3, 4]
ACTIONS = [-1, 0, 1, 5, 10, 25]
DESCRIPTIONS = ['', 'Start', 'Dry end', 'Alarm #1 note', 'x,y', "it's"]
LABELS = ['', 'Roast', 'Fan', 'Drum', 'Fan 2', 'x y']


def random_rows(rng):
    n = rng.randint(0, NALARMS_MAX)
    rows = []
    for _ in range(n):
        rows.append({
            'enabled': rng.random() < 0.7,
            'guard': rng.randint(-1, n - 1) if n else -1,
            'negguard': rng.randint(-1, n - 1) if n else -1,
            'time': rng.choice(TIMES),
            'offset': rng.randint(0, 3599),
            'source': rng.choice(SOURCES),
            'cond': rng.randint(0, 3),
            'temperature': round(rng.uniform(-20, 600), 1),
            'action': rng.choice(ACTIONS),
            'beep': rng.random() < 0.3,
            'description': rng.choice(DESCRIPTIONS),
        })
    return rows


def random_items(rng):
    """Items for lists2AlarmSet: twelve of them most of the time, sometimes the wrong count."""
    def ints(k):
        return [rng.randint(-3, 9) for _ in range(k)]
    k = rng.randint(0, 3)
    items = [rng.choice(LABELS), ints(k), ints(k), ints(k), ints(k), ints(k), ints(k), ints(k),
             [round(rng.uniform(0, 500), 1) for _ in range(k)], ints(k), ints(k),
             [rng.choice(DESCRIPTIONS) for _ in range(k)]]
    roll = rng.random()
    if roll < 0.1:
        items = items[:11]
    elif roll < 0.15:
        items.append(None)
    return items


def random_op(rng, qmc, label_now):
    roll = rng.random()
    if roll < 0.25:
        return {'op': 'table', 'label': rng.choice(LABELS), 'rows': random_rows(rng)}
    if roll < 0.45:
        n = rng.choice(list(range(COUNT)) + [-1, COUNT])
        if 0 <= n < COUNT:
            label = rng.choice(LABELS)
        else:
            label = label_now  # an invalid index changes nothing, so the field shows the label
        return {'op': 'store', 'n': n, 'label': label}
    if roll < 0.65:
        return {'op': 'activate', 'n': rng.choice(list(range(COUNT)) + [-1, COUNT])}
    if roll < 0.75:
        return {'op': 'select', 'n': rng.choice(list(range(COUNT)) + [-1, COUNT])}
    if roll < 0.87:
        return {'op': 'find', 'label': rng.choice(LABELS)}
    return {'op': 'lists', 'items': random_items(rng)}


def run_case(rng):
    qmc = new_qmc()
    dlg = new_dialog(qmc)
    ops = []
    for _ in range(OPS_PER_CASE):
        op = random_op(rng, qmc, qmc.alarmsetlabel)
        kind = op['op']
        result = None
        if kind == 'table':
            qmc.alarmsetlabel = op['label']
            for k, v in savealarms_lists(op['rows']).items():
                setattr(qmc, k, v)
            qmc.alarmstate = [-1] * len(qmc.alarmflag)
        elif kind == 'store':
            dlg.transferalarmesetcurrentset = LineEdit(op['label'])
            dlg.transferalarmsetcombobox.index = op['n']
            dlg.setAlarmSet()
        elif kind == 'activate':
            dlg.transferalarmsetcombobox.index = op['n']
            dlg.setAlarmTable()
        elif kind == 'select':
            qmc.selectAlarmSet(op['n'])
        elif kind == 'find':
            result = qmc.findAlarmSet(op['label'])
        elif kind == 'lists':
            aset = qmc.lists2AlarmSet(op['items'])
            result = set_items(aset)
        ops.append({'op': op, 'expect': snapshot(qmc, result)})
    return {'ops': ops}


rng = random.Random(SEED)
cases = [run_case(rng) for _ in range(CASES)]
with open(OUT, 'w', encoding='utf-8') as f:
    json.dump({"seed": SEED, "count": COUNT, "cases": cases}, f, separators=(",", ":"), sort_keys=True)
    f.write('\n')
print(f'wrote {len(cases)} cases to {OUT}')
