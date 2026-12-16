#!/usr/bin/env python3
"""Reference output for the Config tab of artisan-ui-events (the event names and display flags).

Usage: python3 -I gen_config_reference.py <repo root> <out.json>

The Python under test is taken from the sources by ast and run unchanged, with stub widgets:

* the defaults of the Config values, read from the first assignment of each attribute in
  `canvas.py` (`Qmc.__init__`) and `main.py` (`EventsDlg` is not needed for them);
* `get_etype_default` and `get_etypes_defaults` (`canvas.py`);
* the `etypes` block of `settingsLoad` (`main.py`, the `if settings.contains('etypes')` statement)
  and of `saveAllSettings` (the `if (len(self.qmc.etypes) == 5 ...)` statement);
* the names block of `updatetypes` (`events.py`, the `if len(self.etype0.text()) ...` statement),
  including its `else` branch;
* the Markers combo: the start-up statements of `EventsDlg.__init__` that set its position and the
  Snap box, and `eventsGraphTypeflagChanged`. Qt's `setCurrentIndex` is modelled: a position past
  the list is ignored and the position stays where it was;
* the keys the Config values are saved under and loaded from: the `settingsSetValue` and
  `settings.value`/`settings.contains` calls in `saveAllSettings` and `settingsLoad`, with the
  `beginGroup` each one sits under.

Qt, the application and the dialog are not loaded. The output JSON is read by
tests/python_config.rs.

Python 3 only, no numpy, no PyQt.
"""
import ast
import json
import os
import sys
import textwrap
from types import SimpleNamespace
from typing import Any, Callable, cast  # noqa: F401 (names used by the extracted code)

ROOT, OUT = sys.argv[1], sys.argv[2]
SRC = os.path.join(ROOT, 'src', 'artisanlib')
MAIN = os.path.join(SRC, 'main.py')
CANVAS = os.path.join(SRC, 'canvas.py')
EVENTS = os.path.join(SRC, 'events.py')
UTIL = os.path.join(SRC, 'util.py')

OUR_KEYS = [
    'etypes', 'default_etypes_set', 'showEtypes', 'eventsshowflag', 'eventsGraphflag', 'clampEvents',
    'renderEventsDescr', 'eventslabelschars', 'annotationsflag', 'showeventsonbt', 'eventsbuttonflag',
    'chargeTimer', 'chargeTimerPeriod', 'autoCharge', 'autoDrop', 'autoChargeMode', 'autoDropMode',
    'markTP', 'showmet', 'showtimeguide',
]

_trees: dict[str, ast.AST] = {}


def read(path):
    with open(path, encoding='utf-8') as f:
        return f.read()


def tree(path):
    if path not in _trees:
        _trees[path] = ast.parse(read(path))
    return _trees[path]


def segment(path, node):
    return ast.get_source_segment(read(path), node) or ''


def find_function(path, name):
    for node in ast.walk(tree(path)):
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)) and node.name == name:
            return node
    raise SystemExit(f'{name} not found in {path}')


def load_function(path, name, namespace):
    """The function `name` of `path`, defined in `namespace` as its source is."""
    source = textwrap.dedent(segment(path, find_function(path, name)))
    exec(compile(source, f'{path}:{name}', 'exec'), namespace)
    return namespace[name]


def find_if(path, function, test_contains):
    """The first `if` statement, in any function called `function`, whose test source contains
    `test_contains`. Several classes of `events.py` have an `__init__`, so every one is searched."""
    for fn in ast.walk(tree(path)):
        if isinstance(fn, (ast.FunctionDef, ast.AsyncFunctionDef)) and fn.name == function:
            for node in ast.walk(fn):
                if isinstance(node, ast.If) and test_contains in segment(path, node.test):
                    return node
    raise SystemExit(f'no if with {test_contains!r} in {function}')


def run_block(node, namespace):
    """Runs one statement of the source in `namespace`, a single dict for globals and locals."""
    module = ast.Module(body=[node], type_ignores=[])
    ast.fix_missing_locations(module)
    exec(compile(module, '<python block>', 'exec'), namespace)


def const(node):
    """The value of a literal the defaults are written with (also the translate calls)."""
    if isinstance(node, ast.Constant):
        return node.value
    if isinstance(node, ast.UnaryOp) and isinstance(node.op, ast.USub):
        return -const(node.operand)
    if isinstance(node, ast.List):
        return [const(e) for e in node.elts]
    if isinstance(node, ast.BinOp) and isinstance(node.op, ast.Mult):
        return const(node.left) * const(node.right)
    if isinstance(node, ast.Call) and getattr(node.func, 'attr', None) == 'translate':
        return node.args[1].value
    raise SystemExit(f'not a literal default: {ast.dump(node)}')


def first_assignment(path, attr):
    nodes = [n for n in ast.walk(tree(path)) if isinstance(n, (ast.Assign, ast.AnnAssign))]
    for node in sorted(nodes, key=lambda n: n.lineno):
        targets = node.targets if isinstance(node, ast.Assign) else [node.target]
        for target in targets:
            if isinstance(target, ast.Attribute) and target.attr == attr and node.value is not None:
                return const(node.value)
    raise SystemExit(f'{attr} is never assigned in {path}')


def defaults():
    out = {}
    for attr in ['eventsGraphflag', 'eventsshowflag', 'clampEvents', 'renderEventsDescr',
                 'eventslabelschars', 'annotationsflag', 'showeventsonbt', 'showEtypes',
                 'chargeTimerFlag', 'chargeTimerPeriod', 'autoChargeFlag', 'autoDropFlag',
                 'autoChargeMode', 'autoDropMode', 'markTPflag', 'showmet', 'showtimeguide',
                 'default_etypes_set', 'etypes', 'etypesdefault', 'alt_etypesdefault']:
        out[attr] = first_assignment(CANVAS, attr)
    out['eventsbuttonflag'] = first_assignment(MAIN, 'eventsbuttonflag')
    return out


class Qmc:
    """The part of `aw.qmc` the extracted code reads and writes."""

    def __init__(self, etypesdefault, alt_etypesdefault, default_etypes_set):
        self.etypesdefault = etypesdefault
        self.alt_etypesdefault = alt_etypesdefault
        self.default_etypes_set = list(default_etypes_set)
        self.etypes = []
        self.redraws = 0
        self.EvalueColor = ['#ff0000', '#00ff00', '#0000ff', '#ffff00']
        self.EvalueTextColor = ['white', 'white', 'white', 'white']
        self.palette = {'background': '#ffffff'}
        self.restarts = 0

    def redraw(self, recomputeAllDeltas=True):
        del recomputeAllDeltas
        self.redraws += 1

    def restartPhidgetManager(self):
        self.restarts += 1


class Settings:
    """`QSettings` for the group `events`: contains, value, remove and setValue."""

    def __init__(self, values=None):
        self.values = dict(values or {})
        self.removed = []

    def contains(self, key):
        return key in self.values

    def value(self, key, default=None):
        return self.values.get(key, default)

    def remove(self, key):
        self.removed.append(key)
        self.values.pop(key, None)


class Combo:
    """A QComboBox: `setCurrentIndex` ignores a position outside the list, as Qt does for
    positions past the end. Position -1 clears the selection."""

    def __init__(self, count, position=0):
        self.count = count
        self.position = position

    def setCurrentIndex(self, index):
        if index == -1:
            self.position = -1
        elif 0 <= index < self.count:
            self.position = index

    def currentIndex(self):
        return self.position


class Widget:
    """A line edit: the text."""

    def __init__(self, text):
        self._text = text

    def text(self):
        return self._text


class Checkbox:
    def __init__(self):
        self.enabled_calls = []

    def setEnabled(self, flag):
        self.enabled_calls.append(bool(flag))


def qmc_methods(ns):
    get_etype_default = load_function(CANVAS, 'get_etype_default', ns)
    get_etypes_defaults = load_function(CANVAS, 'get_etypes_defaults', ns)
    return get_etype_default, get_etypes_defaults


def bind(qmc, get_etype_default, get_etypes_defaults):
    qmc.get_etype_default = lambda i, default_etypes_set=None: get_etype_default(qmc, i, default_etypes_set)
    qmc.get_etypes_defaults = lambda: get_etypes_defaults(qmc)


def make_qmc(values, names=None):
    qmc = Qmc(values['etypesdefault'], values['alt_etypesdefault'], values['default_etypes_set'])
    if names is not None:
        qmc.etypes = list(names)
    return qmc


def default_names_cases(d):
    ns = {'Any': Any, 'Callable': Callable, 'cast': cast}
    get_etype_default, get_etypes_defaults = qmc_methods(ns)
    out = []
    for name, flags in [
        ('all standard', [0, 0, 0, 0, 0]),
        ('first alternative', [1, 0, 0, 0, 0]),
        ('third and fourth alternative', [0, 0, 1, 1, 0]),
        ('all alternative', [1, 1, 1, 1, 1]),
    ]:
        qmc = make_qmc(dict(d, default_etypes_set=flags))
        bind(qmc, get_etype_default, get_etypes_defaults)
        out.append({
            'name': name,
            'default_etypes_set': flags,
            'per_type': [qmc.get_etype_default(i) for i in range(5)],
            'defaults': qmc.get_etypes_defaults(),
        })
    return out


def load_cases(d):
    """Runs the `etypes` statement of settingsLoad (main.py) on a settings file."""
    ns = {'Any': Any, 'Callable': Callable, 'cast': cast}
    ns['toStringList'] = load_function(UTIL, 'toStringList', ns)
    get_etype_default, get_etypes_defaults = qmc_methods(ns)
    block = find_if(MAIN, 'settingsLoad', "settings.contains('etypes')")
    cases = [
        ('no key, standard names', [0, 0, 0, 0, 0], None),
        ('no key, first alternative', [1, 0, 0, 0, 0], None),
        ('stored defaults as blanks', [0, 0, 0, 0, 0], ['', '', '', '']),
        ('blank for an alternative type', [0, 0, 1, 0, 0], ['', 'Mill', '', '']),
        ('all names stored', [0, 0, 0, 0, 0], ['Heat', 'Fan', 'Mix', 'Cool']),
        ('short list', [0, 0, 0, 0, 0], ['Heat']),
        ('all blank, alternative set', [1, 0, 1, 0, 0], ['', '', '', '']),
    ]
    out = []
    for name, flags, stored in cases:
        qmc = make_qmc(dict(d, default_etypes_set=flags))
        bind(qmc, get_etype_default, get_etypes_defaults)
        qmc.etypes = qmc.get_etypes_defaults()
        settings = Settings({} if stored is None else {'etypes': stored})
        self_ns = SimpleNamespace(qmc=qmc, etypeComboBox=SimpleNamespace(clear=lambda: None, addItems=lambda items: None))
        run_ns = dict(ns, self=self_ns, settings=settings)
        run_block(block, run_ns)
        out.append({
            'name': name,
            'default_etypes_set': flags,
            'stored': stored,
            'etypes': list(qmc.etypes),
        })
    return out


def save_cases(d):
    """Runs the `etypes` statement of saveAllSettings (main.py) and records what it writes."""
    ns = {'Any': Any, 'Callable': Callable, 'cast': cast}
    get_etype_default, get_etypes_defaults = qmc_methods(ns)
    block = find_if(MAIN, 'saveAllSettings', 'len(self.qmc.etypes) == 5')
    cases = [
        ('standard names', [0, 0, 0, 0, 0], ['Air', 'Drum', 'Damper', 'Burner', '--']),
        ('one name changed', [0, 0, 0, 0, 0], ['Air', 'Mill', 'Damper', 'Burner', '--']),
        ('standard name under the alternative set', [1, 0, 0, 0, 0], ['Air', 'Drum', 'Damper', 'Burner', '--']),
        ('alternative names under the alternative set', [1, 0, 0, 0, 0], ['Fan', 'Drum', 'Damper', 'Burner', '--']),
        ('names changed back to the alternative', [0, 0, 1, 0, 0], ['Air', 'Drum', 'Cooling', 'Heater', '--']),
        ('whitespace name is a change', [0, 0, 0, 0, 0], [' ', 'Drum', 'Damper', 'Burner', '--']),
    ]
    out = []
    for name, flags, names in cases:
        qmc = make_qmc(dict(d, default_etypes_set=flags), names)
        bind(qmc, get_etype_default, get_etypes_defaults)
        written = {}
        settings = Settings()

        def set_value(settings_, default_settings, key, value, read_defaults):
            del settings_, default_settings, read_defaults
            written[key] = list(value)

        self_ns = SimpleNamespace(qmc=qmc, settingsSetValue=set_value)
        run_ns = dict(ns, self=self_ns, settings=settings, read_defaults=False, default_settings=None)
        run_block(block, run_ns)
        out.append({
            'name': name,
            'default_etypes_set': flags,
            'etypes': names,
            'written': written.get('etypes'),
            'removed': 'etypes' in settings.removed,
        })
    return out


def names_block_cases(d):
    """Runs the names block of updatetypes (events.py) for each set of typed names."""
    ns = {'Any': Any, 'Callable': Callable, 'cast': cast}
    ns['QApplication'] = SimpleNamespace(translate=lambda context, text, *rest: text)
    block = find_if(EVENTS, 'updatetypes', 'len(self.etype0.text())')
    cases = [
        ('all filled', ['Heat', 'Fan', 'Mix', 'Cool']),
        ('one blank', ['Heat', '', 'Mix', 'Cool']),
        ('last one blank', ['Heat', 'Fan', 'Mix', '']),
        ('whitespace only', [' ', 'Fan', 'Mix', 'Cool']),
    ]
    out = []
    for name, typed in cases:
        qmc = make_qmc(d, ['Air', 'Drum', 'Damper', 'Burner', '--'])
        bind(qmc, *qmc_methods(ns))
        messages = []
        closed = []
        aw = SimpleNamespace(
            qmc=qmc,
            checkColors=lambda pairs: None,
            sendmessage=lambda text: messages.append(text),
            largeExtraLCDs_dialog=None,
            establish_etypes=lambda: None,
        )
        self_ns = SimpleNamespace(
            etype0=Widget(typed[0]), etype1=Widget(typed[1]), etype2=Widget(typed[2]), etype3=Widget(typed[3]),
            aw=aw, close=lambda: closed.append(True),
        )
        run_ns = dict(ns, self=self_ns)
        run_block(block, run_ns)
        out.append({
            'name': name,
            'typed': typed,
            'etypes': list(qmc.etypes[:4]),
            'messages': messages,
            'redraws': qmc.redraws,
            'closed': bool(closed),
        })
    return out


def bar_init_cases(d):
    """Runs the Markers and Snap start-up statements of EventsDlg.__init__ (events.py)."""
    ns = {'Any': Any, 'Callable': Callable, 'cast': cast}
    block_position = find_if(EVENTS, '__init__', 'not self.aw.qmc.eventsshowflag')
    block_snap = find_if(EVENTS, '__init__', 'not in [2,3,4]')
    out = []
    for show in [0, 1]:
        for graph in [-1, 0, 1, 2, 3, 4, 5, 6]:
            combo = Combo(6, 0)
            snap = Checkbox()
            qmc = SimpleNamespace(eventsshowflag=show, eventsGraphflag=graph)
            self_ns = SimpleNamespace(
                aw=SimpleNamespace(qmc=qmc), bartypeComboBox=combo, eventsclampflag=snap,
            )
            run_ns = dict(ns, self=self_ns)
            run_block(block_position, run_ns)
            run_block(block_snap, run_ns)
            out.append({
                'show': show,
                'graph': graph,
                'position': combo.currentIndex(),
                'snap_enabled': snap.enabled_calls[-1] if snap.enabled_calls else None,
            })
    del d
    return out


def bar_change_cases():
    """Runs eventsGraphTypeflagChanged (events.py) for each combo position from each start."""
    ns = {'Any': Any, 'Callable': Callable, 'cast': cast}
    handler = load_function(EVENTS, 'eventsGraphTypeflagChanged', ns)
    out = []
    for show in [0, 1]:
        for graph in [0, 1, 2, 3, 4]:
            for position in range(6):
                qmc = SimpleNamespace(eventsshowflag=show, eventsGraphflag=graph, l_event_flags_dict={},
                                      redraw=lambda recomputeAllDeltas=True: None)
                combo = Combo(6, position)
                snap = Checkbox()
                self_ns = SimpleNamespace(aw=SimpleNamespace(qmc=qmc), bartypeComboBox=combo, eventsclampflag=snap)
                handler(self_ns, 0)
                out.append({
                    'show': show,
                    'graph': graph,
                    'position': position,
                    'result_show': int(qmc.eventsshowflag),
                    'result_graph': qmc.eventsGraphflag,
                    'snap_enabled': snap.enabled_calls[-1],
                })
    return out


def key_cases():
    """The group and the load and save statements of each Config key."""
    save_fn = find_function(MAIN, 'saveAllSettings')
    load_fn = find_function(MAIN, 'settingsLoad')

    def calls(fn):
        return [n for n in ast.walk(fn) if isinstance(n, ast.Call)]

    def group_of(fn, lineno):
        group = None
        begins = sorted(
            (c for c in calls(fn) if getattr(c.func, 'attr', None) == 'beginGroup'),
            key=lambda c: c.lineno,
        )
        for c in begins:
            if c.lineno <= lineno:
                group = c.args[0].value
        return group

    saved = {}
    for c in calls(save_fn):
        if getattr(c.func, 'attr', None) == 'settingsSetValue' and isinstance(c.args[2], ast.Constant):
            saved.setdefault(c.args[2].value, group_of(save_fn, c.lineno))
    loaded = {}
    for c in calls(load_fn):
        if getattr(c.func, 'attr', None) in {'value', 'contains'} and c.args and isinstance(c.args[0], ast.Constant):
            loaded.setdefault(c.args[0].value, group_of(load_fn, c.lineno))
    out = []
    for key in OUR_KEYS:
        out.append({
            'key': key,
            'save_group': saved.get(key),
            'load_group': loaded.get(key),
        })
    return out


def main():
    d = defaults()
    result = {
        'defaults': {
            'eventsGraphflag': d['eventsGraphflag'],
            'eventsshowflag': d['eventsshowflag'],
            'clampEvents': d['clampEvents'],
            'renderEventsDescr': d['renderEventsDescr'],
            'eventslabelschars': d['eventslabelschars'],
            'annotationsflag': d['annotationsflag'],
            'showeventsonbt': d['showeventsonbt'],
            'showEtypes': d['showEtypes'],
            'chargeTimerFlag': d['chargeTimerFlag'],
            'chargeTimerPeriod': d['chargeTimerPeriod'],
            'autoChargeFlag': d['autoChargeFlag'],
            'autoDropFlag': d['autoDropFlag'],
            'autoChargeMode': d['autoChargeMode'],
            'autoDropMode': d['autoDropMode'],
            'markTPflag': d['markTPflag'],
            'showmet': d['showmet'],
            'showtimeguide': d['showtimeguide'],
            'eventsbuttonflag': d['eventsbuttonflag'],
            'etypes': d['etypes'],
            'etypesdefault': d['etypesdefault'],
            'alt_etypesdefault': d['alt_etypesdefault'],
            'default_etypes_set': d['default_etypes_set'],
        },
        'default_names': default_names_cases(d),
        'load': load_cases(d),
        'save': save_cases(d),
        'names_block': names_block_cases(d),
        'bar_init': bar_init_cases(d),
        'bar_change': bar_change_cases(),
        'keys': key_cases(),
    }
    with open(OUT, 'w', encoding='utf-8') as f:
        json.dump(result, f, ensure_ascii=False, indent=1)
        f.write('\n')
    print(f'wrote {OUT}')


if __name__ == '__main__':
    main()
