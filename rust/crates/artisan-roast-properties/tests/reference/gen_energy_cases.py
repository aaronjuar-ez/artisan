"""Generates tests/generated/energy_cases.rs from the Python energy code.

The methods calcEnergyuse, measureFromprofile, calcCO2g and convertHeat of tgraphcanvas
(canvas.py) and toInt, toFloat, convertWeight and float2float (util.py) are extracted with ast
(tests/reference/pyextract.py) and run against stub objects. Cases start from
src/test/data/profile1.alog and add seeded random variations: burner events, load types,
pressure and calibration percents, CHARGE/DROP positions (including the -1 and 0 markers),
PID duty % curves, protocol energies, meter reads, mixes and bean weights.

Run from this directory:  python3 gen_energy_cases.py ../generated/energy_cases.rs ../fixtures/profile1_energy.txt
"""
import ast
import functools
import logging
import math
import random
import sys
import typing

import pyextract as pe

SRC = pe.SRC_ROOT
PROFILE_PATH = '/home/user/artisan/src/test/data/profile1.alog'

ns = {
    'math': math,
    'sys': sys,
    'Final': typing.Final,
    'functools': functools,
    '_log': logging.getLogger('energy-reference'),
    'EnergyMetrics': dict,
    'BTU': dict,
}


class _QApplication:
    @staticmethod
    def translate(_context, text, *_args):
        return text


ns['QApplication'] = _QApplication
ns['_log'].disabled = True  # the expected error cases log tracebacks; they are recorded via adderror
pe.exec_top_level('util.py', {'toInt', 'toFloat', 'convertWeight', 'float2float', 'weight_units'}, ns)
canvas_methods = pe.class_methods('canvas.py', 'tgraphcanvas',
                                  {'calcEnergyuse', 'calcCO2g', 'measureFromprofile', 'convertHeat'}, ns)

# Python keys of EnergyMetrics, in the order the Rust EnergyMetrics::entries() returns them
METRIC_KEYS = [
    'BTU_batch', 'BTU_batch_per_green_kg', 'CO2_batch', 'BTU_preheat', 'CO2_preheat', 'BTU_bbp',
    'CO2_bbp', 'BTU_cooling', 'CO2_cooling', 'BTU_roast', 'BTU_roast_per_green_kg', 'CO2_roast',
    'CO2_batch_per_green_kg', 'CO2_roast_per_green_kg', 'BTU_LPG', 'BTU_NG', 'BTU_ELEC',
    'BTU_METER1', 'BTU_METER2', 'KWH_batch_per_green_kg', 'KWH_roast_per_green_kg',
]


class Calc:
    """Holds the attributes calcEnergyuse and measureFromprofile read from tgraphcanvas."""

    def __init__(self, prof):
        self.errors = []
        self.timex = prof['timex']
        self.timeindex = prof['timeindex']
        self.specialevents = prof['specialevents']
        self.specialeventstype = prof['specialeventstype']
        self.specialeventsvalue = prof['specialeventsvalue']
        self.extradevices = prof['extradevices']
        self.extraname2 = prof['extraname2']
        self.extratimex = prof['extratimex']
        self.extratemp2 = prof['extratemp2']
        self.roastbatchpos = prof['roastbatchpos']
        self.weight = prof['weight']
        self.etypes = prof['etypes']
        self.loadlabels = prof['loadlabels']
        self.loadratings = prof['loadratings']
        self.ratingunits = prof['ratingunits']
        self.sourcetypes = prof['sourcetypes']
        self.load_etypes = prof['load_etypes']
        self.presssure_percents = prof['presssure_percents']
        self.loadevent_zeropcts = prof['loadevent_zeropcts']
        self.loadevent_hundpcts = prof['loadevent_hundpcts']
        self.meterlabels = prof['meterlabels']
        self.meterunits = prof['meterunits']
        self.metersources = prof['metersources']
        self.meterfuels = prof['meterfuels']
        self.meterreads = prof['meterreads']
        self.CO2kg_per_BTU = prof['co2kg_per_btu']
        self.Biogas_CO2_Reduction = prof['biogas_co2_reduction']
        self.preheatDuration = prof['preheatDuration']
        self.preheatenergies = prof['preheatenergies']
        self.betweenbatchDuration = prof['betweenbatchDuration']
        self.betweenbatchenergies = prof['betweenbatchenergies']
        self.coolingDuration = prof['coolingDuration']
        self.coolingenergies = prof['coolingenergies']
        self.betweenbatch_after_preheat = prof['betweenbatch_after_preheat']
        self.electricEnergyMix = prof['electricEnergyMix']
        self.gasMix = prof['gasMix']
        self.powerunits = ['BTU/h', 'kJ/h', 'kCal/h', 'kW', 'hp', 'W']

    def adderror(self, msg, _line=None):
        self.errors.append(msg)


for _name, _fn in canvas_methods.items():
    if _name == 'convertHeat':
        setattr(Calc, _name, staticmethod(_fn))
    else:
        setattr(Calc, _name, _fn)


def fmt(x):
    """Python float as a Rust float literal (repr round-trips exactly)."""
    if isinstance(x, bool):
        return 'true' if x else 'false'
    if isinstance(x, int):
        return f'{x}.0'
    s = repr(float(x))
    if s in ('inf', '-inf', 'nan'):
        raise ValueError(s)
    if not any(c in s for c in '.en'):
        s += '.0'
    return s


def rust_str(s):
    assert '"#' not in s
    return f'"{s}"'


PROFILE_KEYS = ['timex', 'timeindex', 'specialevents', 'specialeventstype', 'specialeventsvalue',
                'extradevices', 'extraname2', 'extratimex', 'extratemp2', 'roastbatchpos', 'weight',
                'etypes', 'loadlabels', 'loadratings', 'ratingunits', 'sourcetypes', 'load_etypes',
                'presssure_percents', 'loadevent_zeropcts', 'loadevent_hundpcts', 'meterlabels',
                'meterunits', 'metersources', 'meterfuels', 'meterreads', 'co2kg_per_btu',
                'biogas_co2_reduction', 'preheatDuration', 'preheatenergies', 'betweenbatchDuration',
                'betweenbatchenergies', 'coolingDuration', 'coolingenergies',
                'betweenbatch_after_preheat', 'electricEnergyMix', 'gasMix']


def profile_repr(prof):
    return repr({k: prof[k] for k in PROFILE_KEYS})


def run_energy(prof, bean_weight):
    c = Calc(prof)
    metrics, btu_list = c.calcEnergyuse(bean_weight)
    error = len(c.errors) > 0
    return c, metrics, btu_list, error


def run_measure(prof):
    c = Calc(prof)
    heat, cool, hd, cd = c.measureFromprofile()
    return heat, cool, hd, cd


def base_profile():
    d = ast.literal_eval(open(PROFILE_PATH, encoding='utf-8').read())
    return {k: d[k] for k in PROFILE_KEYS}


def randomize(rng, base):
    """A variation of the base profile with random burner, event and protocol settings."""
    p = {k: (list(v) if isinstance(v, list) else v) for k, v in base.items()}
    n = len(base['timex'])
    p['timex'] = list(base['timex'])
    p['extratimex'] = [list(x) for x in base['extratimex']]
    p['extratemp2'] = [list(x) for x in base['extratemp2']]
    p['loadlabels'] = [rng.choice(['', 'Gas', 'Motor', 'Aux', 'Oven']) for _ in range(4)]
    p['loadratings'] = [float(rng.choice([0, 0, 1200, 7500, 17346, 746, 2.5])) for _ in range(4)]
    p['ratingunits'] = [rng.randrange(6) for _ in range(4)]
    p['sourcetypes'] = [rng.randrange(3) for _ in range(4)]
    p['load_etypes'] = [rng.choice([0, 1, 2, 3, 4, 6, 4, 1]) for _ in range(4)]
    p['presssure_percents'] = [rng.random() < 0.4 for _ in range(4)]
    zero = [rng.randrange(0, 4) for _ in range(4)]
    hund = [z + rng.randrange(3, 12) for z in zero]
    if rng.random() < 0.15:  # invalid calibration: emax == emin
        hund[rng.randrange(4)] = zero[0]
    p['loadevent_zeropcts'] = zero
    p['loadevent_hundpcts'] = hund
    # specialevents: sample index, event type 0-4, value 1-12
    m = rng.randrange(0, 30)
    p['specialevents'] = [rng.randrange(n) for _ in range(m)]
    p['specialeventstype'] = [rng.randrange(0, 5) for _ in range(m)]
    p['specialeventsvalue'] = [round(rng.uniform(1.0, 12.0), 1) for _ in range(m)]
    if rng.random() < 0.3 and m:
        p['specialeventstype'][0] = rng.randrange(0, 5)
    # CHARGE / DROP positions, including the -1 and 0 markers
    charge = rng.randrange(20, n // 2)
    drop = rng.randrange(charge + 20, n - 5)
    ti = list(base['timeindex'])
    mode = rng.random()
    if mode < 0.12:
        ti[0] = -1
    elif mode < 0.22:
        ti[6] = 0
    elif mode < 0.27:
        ti[6] = -1
    else:
        ti[0] = charge
        ti[6] = drop
    ti[1] = rng.randrange(0, n)
    ti[2] = rng.randrange(0, n)
    p['timeindex'] = ti
    p['roastbatchpos'] = rng.choice([0, 1, 1, 2, 3])
    p['weight'] = [rng.choice([2000.0, 1500.0, 500.0]), 1700.0, rng.choice(['g', 'g', 'Kg', 'lb', 'oz'])]
    # PID duty % device: keep 22 at index 5 and randomise its curve
    # integer duty values keep the generated file small; -1 (PID off) and 101 exercise the rejection
    for j in range(len(p['extratemp2'][5])):
        p['extratemp2'][5][j] = rng.choice([-1, rng.randrange(0, 101), rng.randrange(0, 101), 101])
    if rng.random() < 0.2:
        p['extradevices'] = [58, 25, 29, 114, 59, 22]
        p['extraname2'] = list(base['extraname2'])
    # protocol energies: measured (positive) or percent (negative)
    p['preheatenergies'] = [rng.choice([0.0, -1.0, -0.5, 0.25, 1.5]) for _ in range(4)]
    p['betweenbatchenergies'] = [rng.choice([0.0, -0.3, 0.8, -1.0]) for _ in range(4)]
    p['coolingenergies'] = [rng.choice([0.0, -1.0, 0.4, -0.2]) for _ in range(4)]
    p['preheatDuration'] = rng.choice([0, 2100, 600])
    p['betweenbatchDuration'] = rng.choice([0, 360, 120])
    p['coolingDuration'] = rng.choice([0, 900, 300])
    p['betweenbatch_after_preheat'] = rng.random() < 0.5
    # meters: [ON to OFF, CHARGE, ..., DROP] already in BTU
    reads = []
    for _ in range(2):
        if rng.random() < 0.7:
            batch = rng.uniform(100.0, 40000.0)
            vals = [batch, batch * rng.uniform(0.1, 0.4)] + [0.0] * 5 + [batch * rng.uniform(0.6, 0.95)]
            reads.append(vals)
        else:
            reads.append([0.0] * 9)
    p['meterreads'] = reads
    p['metersources'] = [rng.randrange(0, 3), rng.randrange(0, 3)]
    p['meterunits'] = [rng.randrange(6), rng.randrange(6)]
    p['meterfuels'] = [rng.randrange(3), rng.randrange(3)]
    p['gasMix'] = rng.choice([0, 25, 100])
    p['electricEnergyMix'] = rng.choice([0, 50, 100])
    p['biogas_co2_reduction'] = rng.choice([0.7562, 0.0, 1.0])
    p['co2kg_per_btu'] = [6.288e-05, 5.291e-05, 2.964e-04]
    return p


def bean_weight_for(rng):
    return rng.choice(['', '', '', '1500', '1718.5', '250', 'abc', '0'])


def build_cases(seed=20260612, count=300):
    rng = random.Random(seed)
    base = base_profile()
    energy_cases = []
    measure_cases = []
    # the unmodified profile, with and without a bean weight override
    for bw in ['', '1500']:
        energy_cases.append((base, bw))
    for _ in range(count):
        p = randomize(rng, base)
        energy_cases.append((p, bean_weight_for(rng)))
    out_energy = []
    for prof, bw in energy_cases:
        c, metrics, btu_list, error = run_energy(prof, bw)
        out_energy.append((prof, bw, metrics, btu_list, error))
    for prof, _bw in energy_cases:
        heat, cool, hd, cd = run_measure(prof)
        measure_cases.append((prof, heat, cool, hd, cd))
    return out_energy, measure_cases


def overrides_of(prof, base):
    """Keys (and PID duty list entries) of prof that differ from the base profile."""
    out = {}
    for k in PROFILE_KEYS:
        if k == 'extratemp2':
            for idx, (a, b) in enumerate(zip(prof[k], base[k])):
                if a != b:
                    out[f'extratemp2_{idx}'] = a
        elif prof[k] != base[k]:
            out[k] = prof[k]
    return out


def emit(path, fixture_path):
    energy, measure = build_cases()
    base = base_profile()
    open(fixture_path, 'w', encoding='utf-8').write(repr(base))
    lines = []
    lines.append('// Generated by tests/reference/gen_energy_cases.py from the Python sources. Do not edit.')
    lines.append('')
    lines.append('pub const ENERGY_CASES: &[EnergyCase] = &[')
    for (prof, bw, metrics, btu_list, error), (mprof, heat, cool, hd, cd) in zip(energy, measure):
        assert mprof is prof
        if error or not metrics:
            mlist = 'None'
        else:
            vals = ', '.join(fmt(metrics[k]) for k in METRIC_KEYS)
            mlist = f'Some([{vals}])'
        entries = []
        for e in btu_list:
            entries.append(
                f"({fmt(e['load_pct'])}, {fmt(e['duration'])}, {fmt(e['BTUs'])}, {fmt(e['CO2g'])}, "
                f"{rust_str(e['LoadLabel'])}, {e['Kind']}, {e['SourceType']}, {e['SortOrder']})")
        ov = repr(overrides_of(prof, base))
        assert '"###' not in ov
        lines.append('    EnergyCase {')
        lines.append(f'        overrides: r###"{ov}"###,')
        lines.append(f'        bean_weight: {rust_str(bw)},')
        lines.append(f'        error: {"true" if error else "false"},')
        lines.append(f'        metrics: {mlist},')
        lines.append(f'        btus: &[{", ".join(entries)}],')
        lines.append(f'        heat: [{", ".join(fmt(x) for x in heat)}],')
        lines.append(f'        cool: [{", ".join(fmt(x) for x in cool)}],')
        lines.append(f'        heat_duration: {fmt(hd)},')
        lines.append(f'        cool_duration: {fmt(cd)},')
        lines.append('    },')
    lines.append('];')
    lines.append('')
    with open(path, 'w', encoding='utf-8') as f:
        f.write('\n'.join(lines))
    n_err = sum(1 for e in energy if e[4])
    print(f'cases: {len(energy)} (python errors: {n_err})')


if __name__ == '__main__':
    emit(sys.argv[1], sys.argv[2])
