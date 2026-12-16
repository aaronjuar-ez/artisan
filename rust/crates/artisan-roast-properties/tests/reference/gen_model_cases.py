"""Generates tests/generated/model_cases.rs for three blocks run from the Python sources:

* the weight/volume/density part of ApplicationWindow.loadProfile (main.py)
* the weight/volume/defects/loss/density part of ApplicationWindow.computedProfileInformation (main.py)
* volumeCalculatorDlg.resetInVolume (roast_properties.py)

Source spans are taken by line markers and executed with stub objects.
Run from this directory: python3 gen_model_cases.py ../generated/model_cases.rs
"""
import random
import sys
import gen_edit_cases as g
import pyextract as pe

MAIN = open(f'{pe.SRC_ROOT}/main.py', encoding='utf-8').read().split('\n')
RP = open(f'{pe.SRC_ROOT}/roast_properties.py', encoding='utf-8').read().split('\n')


def span(lines, start_pred, end_pred, after=0):
    s = next(i for i, l in enumerate(lines) if start_pred(l) and i >= after)
    e = next(i for i in range(s, len(lines)) if end_pred(lines[i]))
    return '\n'.join(lines[s:e + 1])


# loadProfile block: from 'weight_unit_idx = 0' to the density_roasted default
load_src = span(MAIN, lambda l: l.strip() == 'weight_unit_idx = 0', lambda l: "self.qmc.density_roasted = (0., 'g', 1.,'l')" in l,
                after=15000)
load_src = '\n'.join(['def load_block(self, profile):'] + load_src.split('\n'))
# computed block: from the weight/volume marker to the humidity marker (exclusive)
comp_src = span(MAIN, lambda l: '######### Weight, Volume, Defects, Loss, Gain, Density #########' in l,
                lambda l: '######### Humidity / Pressure #########' in l, after=16000)
comp_src = '\n'.join(['def computed_block(self, computedProfile):'] + comp_src.split('\n')[:-1])
# resetInVolume body ends before 'def resetOutVolume'
s = next(i for i, l in enumerate(RP) if 'def resetInVolume' in l)
e = next(i for i, l in enumerate(RP) if 'def resetOutVolume' in l)
while RP[e - 1].strip().startswith('@'):
    e -= 1
reset_src = '\n'.join(RP[s:e]).rstrip()

ns = dict(g.ns)
ns.update(sys=__import__('sys'), math=__import__('math'), codecs=__import__('codecs'))
pe.exec_top_level('util.py', {'decodeLocal', 'decodeLocalStrict', 'encodeLocal', 'encodeLocalStrict'}, ns)
ns['_log'] = type('L', (), {'exception': staticmethod(lambda *a, **k: None)})
exec(compile(load_src, 'loadProfile-block', 'exec'), ns)
exec(compile(comp_src, 'computed-block', 'exec'), ns)
exec(compile('\n'.join(l[4:] if l.startswith('    ') else l for l in reset_src.split('\n')), 'reset', 'exec'), ns)
load_block = ns['load_block']
computed_block = ns['computed_block']
reset_in = ns['resetInVolume']


class Obj:
    pass


def qmc_obj():
    q = Obj()
    q.weight = (0., 0., 'g')
    q.volume = (0., 0., 'l')
    q.density = (0., 'g', 1., 'l')
    q.density_roasted = (0., 'g', 1., 'l')
    q.roasted_defects_weight = 0.
    q.end_weight_est = 0
    q.moisture_greens = 0.
    q.moisture_roasted = 0.
    q.adderror = lambda *a, **k: None
    return q


def load_cases(n, seed=11):
    rnd = random.Random(seed)
    out = []
    wunits = ['g', 'Kg', 'lb', 'oz']
    vunits = ['l', 'gal', 'qt', 'pt', 'cup', 'ml']
    for _ in range(n):
        profile = {}
        if rnd.random() < 0.9:
            profile['weight'] = [rnd.choice([0.0, 100.0, 250.5, 1.5, 2000.0]), rnd.choice([0.0, 80.0, 0.9, 1200.0]),
                                 rnd.choice(['g', 'Kg', 'lb', 'oz', 'KG'])]
        if rnd.random() < 0.6:
            profile['defects_weight'] = rnd.choice([0, 5.0, -2.0, 300.0, 0.25])
        if rnd.random() < 0.8:
            profile['volume'] = [rnd.choice([0.0, 500.0, 1.25]), rnd.choice([0.0, 800.0, 0.5]), rnd.choice(vunits)]
        if rnd.random() < 0.7:
            profile['density'] = [rnd.choice([0.0, 550.5, 700.0]), 'g', 1.0, 'l']
        if rnd.random() < 0.5:
            profile['density_roasted'] = [rnd.choice([0.0, 450.0]), 'g', 1.0, 'l']
        if rnd.random() < 0.5:
            profile['end_weight_est'] = rnd.choice([0, 1])
        cur_w = rnd.choice(wunits)
        cur_v = rnd.choice(vunits)
        out.append((profile, cur_w, cur_v))
    return out


def run_load(profile, cur_w, cur_v):
    self = Obj()
    self.qmc = qmc_obj()
    self.qmc.weight = (0., 0., cur_w)
    self.qmc.volume = (0., 0., cur_v)
    err = False
    try:
        load_block(self, profile)
    except Exception:
        err = True
    q = self.qmc
    return dict(error=err, weight=q.weight, defects=q.roasted_defects_weight, volume=q.volume,
                density=q.density, density_roasted=q.density_roasted, end_weight_est=q.end_weight_est)


def comp_cases(n, seed=12):
    rnd = random.Random(seed)
    wunits = ['g', 'Kg', 'lb', 'oz']
    vunits = ['l', 'gal', 'qt', 'pt', 'cup', 'ml']
    out = []
    for _ in range(n):
        st = dict(
            weight=(rnd.choice([0.0, 100.0, 250.5, 1000.0]), rnd.choice([0.0, 80.0, 200.0, 0.5]), rnd.choice(wunits)),
            volume=(rnd.choice([0.0, 500.0, 1.5]), rnd.choice([0.0, 800.0, 0.25]), rnd.choice(vunits)),
            density=(rnd.choice([0.0, 550.5]), 'g', rnd.choice([1.0, 0.0]), 'l'),
            rdw=rnd.choice([0.0, 5.0, 12.5]),
            mg=rnd.choice([0.0, 12.5]), mr=rnd.choice([0.0, 8.0, 10.0]),
            pd=rnd.randrange(3),
        )
        out.append(st)
    return out


def run_comp(st):
    self = Obj()
    self.qmc = qmc_obj()
    self.qmc.weight = st['weight']
    self.qmc.volume = st['volume']
    self.qmc.density = st['density']
    self.qmc.roasted_defects_weight = st['rdw']
    self.qmc.moisture_greens = st['mg']
    self.qmc.moisture_roasted = st['mr']
    self.percent_decimals = st['pd']
    self.weight_loss = g.AW_METHODS['weight_loss']
    self.volume_increase = g.AW_METHODS['volume_increase']
    cp = {}
    err = False
    try:
        computed_block(self, cp)
    except Exception:
        err = True
    return err, cp


def reset_cases(n, seed=13):
    rnd = random.Random(seed)
    out = []
    for _ in range(n):
        out.append(dict(weight_in=rnd.choice([None, 1000.0, 250.5, 0.0]), weight_unit=rnd.randrange(4),
                        unit_weight=rnd.choice(['', '0', '100', '250.5', 'abc', ' 80 ']),
                        unit_volume=rnd.choice(['500', '1000', '0', 'x', '1,5']), volume_unit=rnd.randrange(6)))
    return out


def run_reset(c):
    self = Obj()
    self.weightIn = c['weight_in']
    self.weightunit = c['weight_unit']
    self.volumeunit = c['volume_unit']
    self.unitvolumeEdit = g.FEdit(c['unit_volume'])
    self.coffeeinweightEdit = g.FEdit(c['unit_weight'])
    self.coffeeinvolume = g.FEdit('')
    self.inVolume = None
    self.weightOut = None
    reset_in(self)
    return self.inVolume, self.coffeeinvolume.text()


def opt(x):
    return 'None' if x is None else f'Some({float(x)!r})'


def rs_s(s):
    return '"' + s.replace('\\', '\\\\').replace('"', '\\"') + '"'


def emit(path):
    out = ['// @generated by tests/reference/gen_model_cases.py from main.py and roast_properties.py.',
           '// Do not edit by hand.', '']
    out.append('pub static LOAD_CASES: &[LoadCase] = &[')
    for profile, cw, cv in load_cases(120):
        r = run_load(profile, cw, cv)
        ew = r['end_weight_est']
        out.append(f'    ({rs_s(repr(profile))}, {rs_s(cw)}, {rs_s(cv)}, {str(r["error"]).lower()}, '
                   f'({float(r["weight"][0])!r}, {float(r["weight"][1])!r}, {rs_s(r["weight"][2])}), {float(r["defects"])!r}, '
                   f'({float(r["volume"][0])!r}, {float(r["volume"][1])!r}, {rs_s(r["volume"][2])}), '
                   f'({float(r["density"][0])!r}, {rs_s(r["density"][1])}, {float(r["density"][2])!r}, {rs_s(r["density"][3])}), '
                   f'({float(r["density_roasted"][0])!r}, {rs_s(r["density_roasted"][1])}, {float(r["density_roasted"][2])!r}, {rs_s(r["density_roasted"][3])}), '
                   f'{"None" if ew is None else "Some(" + str(int(ew)) + ")"}),')
    out.append('];')
    keys = ['weight_loss', 'roast_defects_loss', 'volume_gain', 'moisture_loss', 'organic_loss', 'volumein', 'volumeout',
            'weightin', 'weightout', 'roast_defects_weight', 'total_yield', 'total_loss', 'green_density',
            'roasted_density', 'set_density']
    out.append('pub static COMPUTED_CASES: &[ComputedCase] = &[')
    for st in comp_cases(150):
        err, cp = run_comp(st)
        vals = []
        for k in keys:
            v = cp.get(k)
            if k in ('volumein', 'volumeout', 'weightin', 'weightout', 'roast_defects_weight'):
                vals.append(f'Some({float(v if v is not None else 0.0)!r})')
            else:
                vals.append(opt(v))
        out.append(f'    ComputedCase {{ weight: ({float(st["weight"][0])!r}, {float(st["weight"][1])!r}, {rs_s(st["weight"][2])}), '
                   f'volume: ({float(st["volume"][0])!r}, {float(st["volume"][1])!r}, {rs_s(st["volume"][2])}), '
                   f'density: ({float(st["density"][0])!r}, {rs_s(st["density"][1])}, {float(st["density"][2])!r}, {rs_s(st["density"][3])}), '
                   f'rdw: {float(st["rdw"])!r}, mg: {float(st["mg"])!r}, mr: {float(st["mr"])!r}, pd: {st["pd"]}, '
                   f'error: {str(err).lower()}, values: [{", ".join(vals)}] }},')
    out.append('];')
    out.append('pub static RESET_CASES: &[ResetCase] = &[')
    for c in reset_cases(80):
        v, disp = run_reset(c)
        out.append(f'    ({opt(c["weight_in"]).replace("Some(", "Some(").strip()}, {c["weight_unit"]}, {rs_s(c["unit_weight"])}, '
                   f'{rs_s(c["unit_volume"])}, {c["volume_unit"]}, {opt(v)}, {rs_s(disp)}),')
    out.append('];')
    with open(path, 'w', encoding='utf-8') as fh:
        fh.write('\n'.join(out) + '\n')
    print('wrote model cases')


if __name__ == '__main__':
    emit(sys.argv[1])
