#!/usr/bin/env python3
"""Reference output for artisan-ui-events: Python's palette file text and the Events combo lists.

Usage: python3 -I gen_events_reference.py <repo root> <out.json>

`makePalette`, `mapTree` (`encodeTreeStrings`) and `backuppaletteeventbuttons`' writer are taken
from src/artisanlib/main.py, `encodeLocal` and `serialize` from util.py, all by ast, and run
unchanged. The button and slider action lists come from events.py the same way. Qt, the
application and the dialog are not loaded.

The output JSON holds the Python text of several `.apal` books, written exactly as
`serialize(filename, palette)` writes them (`repr` of the dict, no trailing newline), and the
two action lists as Python builds and sorts them. The Rust test (tests/python_events.rs) reads
each text, checks that the Rust reader and writer give the same text, and checks the lists.

Python 3 only, no numpy, no PyQt.
"""
import ast
import codecs
import json
import os
import sys
import tempfile
import textwrap
from types import SimpleNamespace
from typing import Any, Callable, cast  # noqa: F401 (names used by the extracted code)

ROOT, OUT = sys.argv[1], sys.argv[2]
SRC = os.path.join(ROOT, 'src', 'artisanlib')
MAIN = os.path.join(SRC, 'main.py')
UTIL = os.path.join(SRC, 'util.py')
EVENTS = os.path.join(SRC, 'events.py')


def read(path):
    with open(path, encoding='utf-8') as f:
        return f.read()


def function_source(path, name):
    """Source text of the first function or method called `name` in `path`, dedented."""
    source = read(path)
    for node in ast.walk(ast.parse(source)):
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)) and node.name == name:
            return textwrap.dedent(ast.get_source_segment(source, node))
    raise SystemExit(f'{name} not found in {path}')


def load_function(path, name, namespace):
    exec(compile(function_source(path, name), f'{path}:{name}', 'exec'), namespace)
    return namespace[name]


def label_list(path, attr):
    """The labels of the list assigned to `attr`, read from its literal (QApplication.translate calls)."""
    for node in ast.walk(ast.parse(read(path))):
        target = None
        value = None
        if isinstance(node, ast.AnnAssign):
            target, value = node.target, node.value
        elif isinstance(node, ast.Assign) and len(node.targets) == 1:
            target, value = node.targets[0], node.value
        name = getattr(target, 'attr', None) or getattr(target, 'id', None)
        if name == attr and isinstance(value, ast.List):
            labels = []
            for element in value.elts:
                if isinstance(element, ast.Constant):
                    labels.append(element.value)
                elif isinstance(element, ast.Call) and len(element.args) >= 2:
                    labels.append(element.args[1].value)
                else:
                    raise SystemExit(f'unexpected element in {attr}: {ast.dump(element)}')
            return labels
    raise SystemExit(f'{attr} not found in {path}')


namespace = {'Any': Any, 'Callable': Callable, 'cast': cast, 'codecs': codecs}
encodeLocal = load_function(UTIL, 'encodeLocal', namespace)
serialize = load_function(UTIL, 'serialize', namespace)
namespace['encodeLocal'] = encodeLocal
map_tree = load_function(MAIN, 'mapTree', namespace)
make_palette = load_function(MAIN, 'makePalette', namespace)


class Aw:
    """The part of the application object `makePalette` and `mapTree` use."""
    buttonpalette_label = ''
    extraeventstypes = []

    def __init__(self):
        self.makePalette = lambda empty=True: make_palette(self, empty)
        self.mapTree = lambda tree, f: map_tree(self, tree, f)

    def encodeTreeStrings(self, tree):
        return self.mapTree(tree, encodeLocal)


def write_book(name, palettes, maxlen):
    """Writes the book as backuppaletteeventbuttons does, and returns the file text."""
    aw = Aw()
    palette = {}
    for i, pa in enumerate(palettes):
        palette[str(i)] = aw.encodeTreeStrings(pa)
    palette['maxlen'] = maxlen
    fd, path = tempfile.mkstemp(suffix='.apal')
    os.close(fd)
    try:
        serialize(path, palette)
        text = read(path)
    finally:
        os.remove(path)
    return {'name': name, 'text': text}


def column_palette(label, buttons, sliders):
    """A palette tuple in the 28-column layout of makePalette(empty=False).

    buttons: list of (type, value, action, visibility, command, label, description, color, text_color)
    sliders: dict of 4-item lists for the slider and quantifier columns, plus the palette label.
    """
    cols = [[b[k] for b in buttons] for k in range(9)]
    s = sliders
    return tuple(
        [list(c) for c in cols]
        + [
            s['visibility'], s['action'], s['command'], s['offset'], s['factor'],
            s['q_active'], s['q_source'], s['q_min'], s['q_max'], s['q_coarse'],
            s['min'], s['max'], s['coarse'], s['temp'], s['units'], s['bernoulli'],
            label,
            s['q_action'], s['q_sv'],
        ]
    )


EMPTY_SLIDERS = {
    'visibility': [0, 0, 0, 0], 'action': [0, 0, 0, 0], 'command': ['', '', '', ''],
    'offset': [0.0, 0.0, 0.0, 0.0], 'factor': [1.0, 1.0, 1.0, 1.0],
    'q_active': [0, 0, 0, 0], 'q_source': [0, 0, 0, 0], 'q_min': [0, 0, 0, 0],
    'q_max': [100, 100, 100, 100], 'q_coarse': [0, 0, 0, 0],
    'min': [0, 0, 0, 0], 'max': [100, 100, 100, 100], 'coarse': [0, 0, 0, 0],
    'temp': [0, 0, 0, 0], 'units': ['', '', '', ''], 'bernoulli': [0, 0, 0, 0],
    'q_action': [0, 0, 0, 0], 'q_sv': [0, 0, 0, 0],
}


def cases():
    out = []
    # 1. The empty book, from makePalette itself.
    empty = [make_palette(Aw(), True) for _ in range(10)]
    out.append(write_book('empty book', empty, [14] * 10))

    # 2. Palette 0 with three buttons and two non-default sliders; the rest empty.
    pal0 = column_palette(
        'Roast A',
        [
            (5, 1.1, 1, 1, 'x{}', '+1', 'Fan up', '#ff8800', 'white'),
            (9, -1.0, 4, 0, 'writem(1,2,[3])', 'Burner–up', 'tab\there', '#00ff00', '#000000'),
            (4, 0.0, 8, 1, 'just this\nand that', 'E', '', '#808080', 'white'),
        ],
        dict(EMPTY_SLIDERS,
             visibility=[1, 0, 0, 1], action=[2, 0, 0, 5], command=['w {}', '', '', 'heat={}'],
             offset=[1.5, -0.25, 0.0, 0.0], factor=[0.5, 1.0, 0.0, 2.0],
             min=[10, 0, 0, 20], max=[90, 100, 0, 80], coarse=[1, 2, 0, 0],
             temp=[1, 0, 0, 0], units=['C', '', '', '%'], bernoulli=[1, 0, 0, 0],
             q_active=[1, 0, 0, 0], q_source=[1, 0, 0, 0], q_min=[20, 0, 0, 0],
             q_max=[80, 100, 100, 100], q_coarse=[2, 0, 0, 0], q_action=[1, 0, 0, 0]),
    )
    # 3. Palette 3: unicode text and a Python-only escape in a label; palette 9: no buttons.
    pal3 = column_palette(
        'Fan \U0001F525',
        [(0, 3.7, 8, 1, 'heater {}', 'Aäß', 'déjà vu', '#abcdef', 'red')],
        dict(EMPTY_SLIDERS, action=[0, 1, 0, 0], command=['', 'set({})', '', ''], units=['', 'F', '', '']),
    )
    palettes = [pal0, empty[1], empty[2], pal3] + [empty[i] for i in range(4, 10)]
    out.append(write_book('two palettes', palettes, [6, 14, 2, 50, 14, 14, 14, 14, 14, 14]))

    # 4. Same palette, saved as one palette in a book: the rest empty, as the editor writes it.
    palettes = [empty[i] for i in range(10)]
    palettes[9] = pal0
    out.append(write_book('palette in the last slot', palettes, [8] * 10))

    # 5. Ten filled palettes, every column a float where Python holds floats. This is the one book
    # whose text the Rust writer must reproduce byte for byte: makePalette(empty=True) writes the
    # offset column as integers (`[0, 0, 0, 0]`), which the Rust writer does not.
    filled = []
    for i in range(10):
        filled.append(column_palette(
            f'Palette {i}',
            [(i % 4, 10.1 + i, 1 + (i % 22), 1, f'cmd{i}', f'B{i}', f'desc {i}', '#102030', 'white')],
            dict(EMPTY_SLIDERS, visibility=[1, 0, 0, 1], offset=[0.5 * i, 1.0, -2.25, 0.0],
                 factor=[1.5, 2.0, -0.5, 1.0], min=[0, 5, 10, 0], max=[100, 90, 80, 70],
                 units=['C', '', 'F', '%']),
        ))
    out.append(write_book('ten filled palettes', filled, [2, 3, 4, 5, 6, 7, 8, 9, 10, 50]))
    return out


SLIDER_FIELDS = ['vis', 'action', 'command', 'offset', 'factor', 'min', 'max', 'bern', 'step', 'temp', 'unit']


class Widget:
    """A widget whose state is one value: the checked state, the combo index, the text or the value."""

    def __init__(self, state):
        self.state = state

    def isChecked(self):
        return self.state

    def currentIndex(self):
        return self.state

    def text(self):
        return self.state

    def value(self):
        return self.state


def slider_save_cases(action_types, action_sorted):
    """Runs saveSliderSettings (events.py) on stub widgets holding each case's states.

    Each case gives the four sliders' widget states. The stored lists after the save are the
    expected values the Rust coerce_slider must give for the same states.
    """
    save = load_function(EVENTS, 'saveSliderSettings', {'Any': Any})
    coarse2pos = load_function(EVENTS, 'slidercoarse2stepSizePos', {})
    base = [
        dict(vis=True, action=1, command='w {}', offset=1.5, factor=0.5, min=10, max=90, bern=True, step=2, temp=True, unit='C'),
        dict(vis=False, action=0, command='', offset=-0.25, factor=0.0, min=100, max=0, bern=False, step=1, temp=False, unit=''),
        dict(vis=True, action=19, command='x', offset=0.0, factor=0.0, min=0, max=999, bern=False, step=0, temp=False, unit='%'),
        dict(vis=False, action=5, command='heat={}', offset=2.0, factor=1.0, min=5, max=5, bern=True, step=1, temp=True, unit='F'),
    ]
    cases = {
        'mixed': base,
        'zero factors': [dict(b, factor=0.0) for b in base],
        'action out of combo': [dict(b, action=0) for b in base],
    }
    out = []
    for name, sliders in cases.items():
        aw = SimpleNamespace(
            eventslidervisibilities=[0] * 4, eventslideractions=[0] * 4, eventslidercommands=[''] * 4,
            eventslideroffsets=[0.0] * 4, eventsliderfactors=[1.0] * 4, eventslidermin=[0] * 4,
            eventslidermax=[100] * 4, eventsliderBernoulli=[0] * 4, eventslidercoarse=[0] * 4,
            eventslidertemp=[0] * 4, eventsliderunits=[''] * 4,
            updateSliderMinMax=lambda: None,
            slidersAction=SimpleNamespace(setEnabled=lambda b: None),
            pidcontrol=SimpleNamespace(svSlider=False),
        )
        dlg = SimpleNamespace(aw=aw, sliderActionTypes=action_types, sliderActionTypesSorted=action_sorted,
                              slidercoarse2stepSizePos=coarse2pos)
        for i, b in enumerate(sliders, start=1):
            setattr(dlg, f'E{i}visibility', Widget(b['vis']))
            setattr(dlg, f'E{i}action', Widget(b['action']))
            setattr(dlg, f'E{i}command', Widget(b['command']))
            setattr(dlg, f'E{i}offset', Widget(b['offset']))
            setattr(dlg, f'E{i}factor', Widget(b['factor']))
            setattr(dlg, f'E{i}_min', Widget(b['min']))
            setattr(dlg, f'E{i}_max', Widget(b['max']))
            setattr(dlg, f'E{i}slider_bernoulli', Widget(b['bern']))
            setattr(dlg, f'E{i}slider_step', Widget(b['step']))
            setattr(dlg, f'E{i}slider_temp', Widget(b['temp']))
            setattr(dlg, f'E{i}unit', Widget(b['unit']))
        save(dlg)
        expected = [
            {'vis': aw.eventslidervisibilities[i], 'action': aw.eventslideractions[i],
             'command': aw.eventslidercommands[i], 'offset': aw.eventslideroffsets[i],
             'factor': aw.eventsliderfactors[i], 'min': aw.eventslidermin[i], 'max': aw.eventslidermax[i],
             'bern': aw.eventsliderBernoulli[i], 'coarse': aw.eventslidercoarse[i],
             'temp': aw.eventslidertemp[i], 'unit': aw.eventsliderunits[i]}
            for i in range(4)
        ]
        out.append({'name': name, 'widgets': sliders, 'expected': expected})
    return out


def main():
    action_types = label_list(EVENTS, 'sliderActionTypes')
    result = {
        'custom_button_actions': label_list(EVENTS, 'custom_button_actions'),
        'custom_button_actions_sorted': sorted(label_list(EVENTS, 'custom_button_actions')),
        'slider_action_types': label_list(EVENTS, 'sliderActionTypes'),
        'slider_action_types_sorted': sorted(label_list(EVENTS, 'sliderActionTypes')),
        'cases': cases(),
        'slider_save_cases': slider_save_cases(action_types, sorted(action_types)),
    }
    with open(OUT, 'w', encoding='utf-8') as f:
        json.dump(result, f, ensure_ascii=False, indent=1)
        f.write('\n')
    print(f'wrote {OUT}: {len(result["cases"])} cases')


if __name__ == '__main__':
    main()
