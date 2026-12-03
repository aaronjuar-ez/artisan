"""Generates tests/generated/edit_cases.rs by running the Python RoastProperties edit handlers.

The handlers are extracted from src/artisanlib/roast_properties.py and util.py and run against
stub widgets. Run with: python3 -I gen_edit_cases.py <output.rs>   (from this directory)
"""
import sys
import random
import pyextract as pe

RP = 'roast_properties.py'
ns = pe.base_namespace()
pe.exec_top_level('util.py', {'comma2dot', 'weightVolumeDigits', 'float2float', 'float2floatWeightVolume',
                              'convertWeight', 'convertVolume', 'weight_units', 'weight_units_lower',
                              'volume_units'}, ns)
ns['QApplication'] = pe.Translate
AW_METHODS = pe.class_methods('main.py', 'ApplicationWindow', ['weight_loss', 'volume_increase'], ns)

METHODS = ['weightoutedit_text', 'percent', 'defect_percent', 'density_percent', 'moisture_percent',
           'volume_percent', 'calc_density', 'calculated_density', 'calc_organic_loss',
           'calculated_organic_loss', 'recalc_on_density_in_editing_finished', 'density_in_editing_finished',
           'density_out_editing_finished', 'volume_in_editing_finished', 'volume_out_editing_finished',
           'weightouteditChanged', 'weightoutdefectsChanged', 'weightineditChanged', 'checkWeightOut',
           'checkVolumeOut', 'checkDensityOut', 'checkMoistureOut', 'markWidget', 'weightouteditSetText']
methods = pe.class_methods(RP, 'editGraphDlg', METHODS, ns)


class FEdit:
    def __init__(self, text='', placeholder=''):
        self._t = text
        self._p = placeholder
        self.style = ''

    def text(self):
        return self._t

    def setText(self, t):
        self._t = str(t)

    def placeholderText(self):
        return self._p

    def setPlaceholderText(self, t):
        self._p = str(t)

    def setStyleSheet(self, s):
        self.style = s

    def clear(self):
        self._t = ''

    def repaint(self):
        pass


class FLabel(FEdit):
    pass


class FCombo:
    def __init__(self, names, idx):
        self.names, self.idx = names, idx

    def currentIndex(self):
        return self.idx

    def currentText(self):
        return self.names[self.idx]


class FAW:
    pass


class FDlg:
    pass


for name, fn in methods.items():
    setattr(FDlg, name, fn)
FDlg.recentRoastEnabled = lambda self, *a: None
FDlg.blendSelectionChanged = lambda self, *a: None
FDlg.coffeeSelectionChanged = lambda self, *a: None

WEIGHT_CAP = ['g', 'Kg', 'lb', 'oz']
LABELS = {
    'weightpercentlabel': 'weight_percent', 'densitypercentlabel': 'density_percent',
    'volumepercentlabel': 'volume_percent', 'moisturepercentlabel': 'moisture_percent',
    'weightoutdefectspercentlabel': 'defect_percent', 'organiclosslabel': 'organic_loss_label',
    'organicpercentlabel': 'organic_percent_label',
}
EVENTS = {
    'weight_in': 'weightineditChanged', 'weight_out': 'weightouteditChanged',
    'defects': 'weightoutdefectsChanged', 'density_in': 'density_in_editing_finished',
    'density_out': 'density_out_editing_finished', 'volume_in': 'volume_in_editing_finished',
    'volume_out': 'volume_out_editing_finished', 'calc_density': 'calculated_density',
    'volume_percent': 'volume_percent', 'percent': 'percent', 'defect_percent': 'defect_percent',
    'organic': 'calculated_organic_loss',
}


def build(case):
    d = FDlg()
    d.weightinedit = FEdit(case['weight_in'])
    d.weightoutedit = FEdit(case['weight_out'], case['weight_out_ph'])
    d.weightoutdefectsedit = FEdit(case['defects'], case['defects_ph'])
    d.bean_density_in_edit = FEdit(case['density_in'])
    d.bean_density_out_edit = FEdit(case['density_out'])
    d.volumeinedit = FEdit(case['volume_in'])
    d.volumeoutedit = FEdit(case['volume_out'])
    d.moisture_greens_edit = FEdit(case['moisture_greens'])
    d.moisture_roasted_edit = FEdit(case['moisture_roasted'])
    for lab in LABELS:
        setattr(d, lab, FLabel(''))
    d.unitsComboBox = FCombo(['g', 'kg', 'lb', 'oz'], case['weight_unit'])
    d.volumeUnitsComboBox = FCombo(['l', 'gal', 'qt', 'pt', 'cup', 'ml'], case['volume_unit'])
    d.modified_density_in_text = case['modified_density_in']
    d.aw = FAW()
    for k, fn in AW_METHODS.items():
        setattr(d.aw, k, fn)
    d.aw.percent_decimals = case['percent_decimals']
    d.aw.app = FAW()
    d.aw.app.darkmode = False
    d.aw.plus_account = None
    d.aw.qmc = FAW()
    d.aw.qmc.roasted_defects_mode = case['roasted_defects_mode']
    d.aw.qmc.end_weight_est = 1 if case['end_weight_est'] else 0
    d.aw.qmc.weight = (0., 0., WEIGHT_CAP[case['qmc_weight_unit']])
    return d


def run(case):
    d = build(case)
    err = False
    try:
        getattr(d, EVENTS[case['event']])()
    except Exception:  # Python exceptions escape the Qt slot; the Rust port must report them too
        err = True
    out = {
        'weight_in': d.weightinedit.text(), 'weight_out': d.weightoutedit.text(),
        'defects': d.weightoutdefectsedit.text(), 'defects_ph': d.weightoutdefectsedit.placeholderText(),
        'density_in': d.bean_density_in_edit.text(),
        'density_out': d.bean_density_out_edit.text(), 'volume_in': d.volumeinedit.text(),
        'volume_out': d.volumeoutedit.text(), 'modified_density_in': d.modified_density_in_text,
        'end_weight_est': d.aw.qmc.end_weight_est == 1,
        'marked_weight_out': 'CC0F50' in d.weightoutedit.style,
        'marked_volume_out': 'CC0F50' in d.volumeoutedit.style,
        'marked_density_out': 'CC0F50' in d.bean_density_out_edit.style,
        'marked_moisture_roasted': 'CC0F50' in d.moisture_roasted_edit.style,
        'error': err,
    }
    for lab, key in LABELS.items():
        out[key] = getattr(d, lab).text()
    return out


def scenarios(n, seed=20261201):
    rnd = random.Random(seed)
    pools = dict(
        weight_in=['', '0', '100', '250.5', '1,5', '12.345', 'abc', '2000', '0.5', '9.99'],
        weight_out=['', '', '0', '80', '200', '250.5', '1.2', 'abc', '180,5'],
        weight_out_ph=['', '75', '180'],
        defects=['', '0', '5', '20', 'abc', '50', '1,25'],
        defects_ph=['', '75'],
        volume_in=['', '0', '500', '1000', '1,2', '3.5', 'x'],
        volume_out=['', '0', '800', '400'],
        density_in=['', '0', '600', '700', '550.5'],
        density_out=['', '0', '450', '500'],
        moisture_greens=['', '10', '12.5'],
        moisture_roasted=['', '0', '5', '8'],
    )
    cases = []
    for _ in range(n):
        base = {k: rnd.choice(v) for k, v in pools.items()}
        base.update(weight_unit=rnd.randrange(4), volume_unit=rnd.randrange(6),
                    qmc_weight_unit=rnd.randrange(4), roasted_defects_mode=rnd.random() < 0.5,
                    percent_decimals=rnd.randrange(3), end_weight_est=rnd.random() < 0.3,
                    modified_density_in=rnd.choice(['', '600']))
        for ev in EVENTS:
            c = dict(base, event=ev)
            cases.append(c)
    return cases


def rs_str(s):
    assert '"' not in s and '\\' not in s
    return f'"{s}"'


FIELDS_IN = ['weight_in', 'weight_out', 'weight_out_ph', 'defects', 'defects_ph', 'volume_in', 'volume_out',
             'density_in', 'density_out', 'moisture_greens', 'moisture_roasted', 'modified_density_in']
FIELDS_OUT = ['weight_in', 'weight_out', 'defects', 'defects_ph', 'density_in', 'density_out', 'volume_in', 'volume_out',
              'modified_density_in', 'weight_percent', 'density_percent', 'volume_percent', 'moisture_percent',
              'defect_percent', 'organic_loss_label', 'organic_percent_label']


def emit(cases, path):
    lines = ['// @generated by tests/reference/gen_edit_cases.py from the Python RoastProperties sources.',
             '// Do not edit by hand.', '']
    lines.append('pub static EDIT_CASES: &[EditCase] = &[')
    for c in cases:
        o = run(c)
        ins = ', '.join(f'{k}: {rs_str(c[k])}' for k in FIELDS_IN)
        outs = ', '.join(f'{k}: {rs_str(o[k])}' for k in FIELDS_OUT)
        lines.append('    EditCase {')
        lines.append(f'        event: Event::{"".join(p.capitalize() for p in c["event"].split("_"))},')
        lines.append(f'        inputs: Inputs {{ {ins} }},')
        lines.append(f'        weight_unit: {c["weight_unit"]}, volume_unit: {c["volume_unit"]}, '
                     f'qmc_weight_unit: {c["qmc_weight_unit"]}, roasted_defects_mode: {str(c["roasted_defects_mode"]).lower()}, '
                     f'percent_decimals: {c["percent_decimals"]}, end_weight_est: {str(c["end_weight_est"]).lower()},')
        lines.append(f'        expect: Expect {{ error: {str(o["error"]).lower()}, end_weight_est: {str(o["end_weight_est"]).lower()}, '
                     f'marked_weight_out: {str(o["marked_weight_out"]).lower()}, marked_volume_out: {str(o["marked_volume_out"]).lower()}, '
                     f'marked_density_out: {str(o["marked_density_out"]).lower()}, marked_moisture_roasted: {str(o["marked_moisture_roasted"]).lower()}, {outs} }},')
        lines.append('    },')
    lines.append('];')
    with open(path, 'w', encoding='utf-8') as f:
        f.write('\n'.join(lines) + '\n')
    print(f'wrote {len(cases)} cases to {path}')


if __name__ == '__main__':
    emit(scenarios(150), sys.argv[1])
