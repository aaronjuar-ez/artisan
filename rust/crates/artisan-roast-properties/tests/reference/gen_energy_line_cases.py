"""Generates tests/fixtures/energy_line_expected.txt: the energy statistics line of Artisan.

The statistics line of tgraphcanvas.writecharacteristics in canvas.py, for statisticsmode 2
(total energy and CO2) and 3 (roast only), is taken from the source with ast
(tests/reference/pyextract.py). The guard `if self.statisticsflags[3] and self.timeindex[0] > -1`
is evaluated from its own test expression. The two mode branches are compiled as a function of
`self` in which every `self.set_xlabel(text)` becomes `return text`, so the text is the label
Artisan would draw. calcEnergyuse, calcCO2g, convertHeat, scaleFloat2String and right_to_left
are the Python code. Qt, platform and the translations are stubs: QApplication.translate returns
the English text, the Roast label goes through an identity `__dijkstra_to_ascii`, and platform
gives the system and release each case names.

Profiles come from gen_energy_cases.py (the base is src/test/data/profile1.alog; the cases are
its seeded random variations), plus cases with no time data, with a zero green weight, and with
out of range result units. Each profile is run in both modes, with and without the statistics
flag. Output: the overrides of the profile, the settings and the Python text (None where
Python writes no new label).

Run from this directory:  python3 gen_energy_line_cases.py ../fixtures
"""
import ast
import copy
import random
import sys

import pyextract as pe
import gen_energy_cases as ge

ns = ge.ns
pe.exec_top_level('util.py', {'scaleFloat2String', 'right_to_left'}, ns)

# the branches to run, from canvas.py
_canvas_tree = pe._source_tree('canvas.py')
_wc = next(n for n in pe.find_class(_canvas_tree, 'tgraphcanvas').body
           if isinstance(n, ast.FunctionDef) and n.name == 'writecharacteristics')


def _find_if(test_src):
    for node in ast.walk(_wc):
        if isinstance(node, ast.If) and ast.unparse(node.test) == test_src:
            return node
    raise KeyError(test_src)


GUARD_IF = _find_if('self.statisticsflags[3] and self.timeindex[0] > -1')
MODE2_IF = _find_if('self.statisticsmode == 2')
assert ast.unparse(MODE2_IF.orelse[0].test) == 'self.statisticsmode == 3'


class _SetXlabelToReturn(ast.NodeTransformer):
    def visit_Expr(self, node):
        call = node.value
        if (isinstance(call, ast.Call) and isinstance(call.func, ast.Attribute)
                and call.func.attr == 'set_xlabel' and isinstance(call.func.value, ast.Name)
                and call.func.value.id == 'self'):
            return ast.copy_location(ast.Return(value=call.args[0]), node)
        return node


_branch = _SetXlabelToReturn().visit(copy.deepcopy(MODE2_IF))
_fn = ast.FunctionDef(
    name='energy_line',
    args=ast.arguments(posonlyargs=[], args=[ast.arg(arg='self')], kwonlyargs=[], kw_defaults=[], defaults=[]),
    body=[_branch],
    decorator_list=[],
    returns=None,
    type_comment=None,
)
_fn.type_params = []
_mod = ast.Module(body=[_fn], type_ignores=[])
ast.fix_missing_locations(_mod)
exec(compile(_mod, 'canvas.py:writecharacteristics[mode 2,3]', 'exec'), ns)
energy_line = ns['energy_line']

GUARD_TEST = ast.Expression(body=GUARD_IF.test)
ast.fix_missing_locations(GUARD_TEST)
GUARD_CODE = compile(GUARD_TEST, 'canvas.py:writecharacteristics[guard]', 'eval')


class _Platform:
    def __init__(self, system, release):
        self._system = system
        self._release = release

    def system(self):
        return self._system

    def release(self):
        return self._release


class LineCanvas(ge.Calc):
    """ge.Calc (profile attributes and calcEnergyuse) plus the attributes the statistics line reads."""

    def __init__(self, prof, flags3, mode, result_unit, locale, graphfont):
        super().__init__(prof)
        self.statisticsflags = [1, 1, 0, flags3, 0, 0, 1]
        self.statisticsmode = mode
        self.energyunits = ['BTU', 'kJ', 'kCal', 'kWh', 'hph', 'Wh']
        self.energyresultunit_setup = result_unit
        self.locale_str = locale
        self.graphfont = graphfont
        setattr(self, '__dijkstra_to_ascii', lambda s: s)  # the Roast label is taken as is

    def set_xlabel(self, text):  # not reached through the extracted branch; kept for safety
        raise AssertionError('set_xlabel should have been rewritten')


def run_line(canvas):
    """The label Artisan draws in this statistics mode, or None when it draws no new label."""
    if not eval(GUARD_CODE, ns, {'self': canvas}):
        return None
    try:
        return energy_line(canvas)
    except Exception as e:  # the outer try of writecharacteristics logs the error and keeps the label
        assert isinstance(e, IndexError), repr(e)  # only a bad result unit is expected here
        return None


RESULT_UNITS = [0, 1, 2, 3, 4, 5, 5, 0, 3, -1, -6, 6, -7]
LOCALES = ['en', 'en', 'en', 'ar', 'fa', 'he', 'de']
GRAPH_FONTS = [0, 0, 3, 1, 2, 4, 9, 10]
PLATFORMS = [('Linux', '6.18.0'), ('Windows', '10'), ('Windows', '7'), ('Darwin', '23.4.0')]


def legacy_windows(system, release):
    # `platform.system() == 'Windows' and int(platform.release()) < 10`
    return system == 'Windows' and int(release) < 10


def base_profile_with(p_changes, base):
    p = {k: (list(v) if isinstance(v, list) else v) for k, v in base.items()}
    p.update(p_changes)
    return p


def build_cases(seed=20260703, count=90):
    rng = random.Random(seed)
    base = ge.base_profile()
    profiles = [('base', base)]
    for _ in range(count):
        profiles.append(('random', ge.randomize(rng, base)))
    # no time data: the calculation returns an empty dict, so mode 2 shows zeros with units and
    # mode 3 shows bare zeros
    no_time = base_profile_with({'timex': []}, base)
    profiles.append(('no_time', no_time))
    # a green weight of zero: no per-kilogram figures
    for _ in range(6):
        p = ge.randomize(rng, base)
        p['weight'] = [0.0, p['weight'][1], p['weight'][2]]
        profiles.append(('zero_weight', p))
    # a roast without CHARGE: no line at all
    no_charge = ge.randomize(rng, base)
    no_charge['timeindex'] = [-1] + list(no_charge['timeindex'][1:])
    profiles.append(('no_charge', no_charge))

    cases = []
    for kind, prof in profiles:
        for mode in (2, 3):
            system, release = rng.choice(PLATFORMS)
            flags3 = rng.random() < 0.9
            result_unit = rng.choice(RESULT_UNITS)
            locale = rng.choice(LOCALES)
            graph_font = rng.choice(GRAPH_FONTS)
            if kind == 'base' and mode == 2:
                # the unmodified profile, with each unit once in the plain setting
                system, release, flags3, result_unit, locale, graph_font = 'Linux', '6.18.0', True, 0, 'en', 0
            if kind == 'base' and mode == 3:
                system, release, flags3, result_unit, locale, graph_font = 'Linux', '6.18.0', True, 4, 'en', 3
            cases.append((kind, prof, mode, flags3, result_unit, locale, graph_font, system, release))
    # the base profile in every energy unit and the two right-to-left and legacy Windows variants
    for unit in range(6):
        for mode in (2, 3):
            cases.append(('base', base, mode, True, unit, 'en', 0, 'Linux', '6.18.0'))
    cases.append(('base', base, 2, True, 0, 'he', 0, 'Windows', '7'))
    cases.append(('base', base, 3, True, 1, 'ar', 0, 'Windows', '10'))
    return cases


def emit(fixture_dir):
    base = ge.base_profile()
    cases = build_cases()
    out = []
    stats = {}
    for kind, prof, mode, flags3, result_unit, locale, graph_font, system, release in cases:
        ge.ns['platform'] = _Platform(system, release)
        canvas = LineCanvas(prof, flags3, mode, result_unit, locale, graph_font)
        text = run_line(canvas)
        legacy = legacy_windows(system, release)
        out.append({
            'overrides': ge.overrides_of(prof, base),
            'mode': mode,
            'show': flags3,
            'result_unit': result_unit,
            'locale': locale,
            'graph_font': graph_font,
            'legacy_windows': legacy,
            'expected': text,
        })
        if text is None:
            key = 'none'
        else:
            key = 'text'
            for token in ('Wh/kg', 'kWh/kg', 'g/kg', 'kg/kg', 'CO₂', 'nan', '0BTU', 'Roast Energy: 0BTU', ':'):
                if token in text:
                    stats[token] = stats.get(token, 0) + 1
        stats[key] = stats.get(key, 0) + 1
    open(f'{fixture_dir}/energy_line_expected.txt', 'w', encoding='utf-8').write(repr(out))
    print(f'cases: {len(out)}')
    print('coverage:', stats)


if __name__ == '__main__':
    emit(sys.argv[1])
