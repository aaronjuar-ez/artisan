#!/usr/bin/env python3
"""Reference results for artisan-ui-pid's stored ramp/soak sets and `pidRS(...)`, from Artisan's code.

Usage: python3 -I gen_rs_reference.py <repo root> <out.json>

PIDcontrol.setRSpattern and PIDcontrol.findRSset are taken from src/artisanlib/pid_control.py by ast.
The pidRS branch (the `elif cs.startswith('pidRS(')` block) is taken from the action-20 code in
src/artisanlib/main.py by ast, with its elif chain cut off. Both run unchanged on stub objects,
with Python's own eval(), int() and list.index(). The Rust test (tests/rs_reference.rs) reads the
fixture written here. Python 3, standard library only.

Cases with arithmetic (pidRS(1+1)) are left out: the Rust port does not evaluate expressions.
"""
import ast
import json
import os
import sys

ROOT, OUT = sys.argv[1], sys.argv[2]
CONTROL = os.path.join(ROOT, 'src', 'artisanlib', 'pid_control.py')
MAIN = os.path.join(ROOT, 'src', 'artisanlib', 'main.py')


def method(path, cls, name):
    tree = ast.parse(open(path, encoding='utf-8').read())
    for node in tree.body:
        if isinstance(node, ast.ClassDef) and node.name == cls:
            for item in node.body:
                if isinstance(item, ast.FunctionDef) and item.name == name:
                    item.decorator_list = []
                    item.returns = None
                    return item
    raise SystemExit(f'{cls}.{name} not found')


def pid_rs_branch(path):
    tree = ast.parse(open(path, encoding='utf-8').read())
    for node in ast.walk(tree):
        if not isinstance(node, ast.If):
            continue
        test = node.test
        if isinstance(test, ast.BoolOp) and isinstance(test.op, ast.And):
            first = test.values[0]
            if (isinstance(first, ast.Call) and isinstance(first.func, ast.Attribute)
                    and first.func.attr == 'startswith' and isinstance(first.args[0], ast.Constant)
                    and first.args[0].value == 'pidRS('):
                node.orelse = []
                return node
    raise SystemExit('pidRS branch not found')


class _Log:
    def exception(self, *a, **k):
        pass


class _Sem:
    def acquire(self, n):
        pass

    def available(self):
        return 1

    def release(self, n):
        pass


class _Qmc:
    def __init__(self, device):
        self.device = device
        self.rampSoakSemaphore = _Sem()


class _Aw:
    def __init__(self, device):
        self.qmc = _Qmc(device)


class _Ser:
    controlETpid = [0]


# pid_control.PIDcontrol: the RS storage and the two methods under test.
ns = {'_log': _Log()}
for fn in (method(CONTROL, 'PIDcontrol', 'setRSpattern'), method(CONTROL, 'PIDcontrol', 'findRSset')):
    exec(compile(ast.Module(body=[fn], type_ignores=[]), CONTROL, 'exec'), ns)
SET_RS_PATTERN = ns['setRSpattern']
FIND_RS_SET = ns['findRSset']

RS_CODE = compile(ast.Module(body=[pid_rs_branch(MAIN)], type_ignores=[]), MAIN, 'exec')


class PIDStub:
    """The parts of PIDcontrol that the two methods use."""

    def __init__(self, device, cfg):
        self.aw = _Aw(device)
        self.RSLen = 3
        sets = cfg['sets']
        self.RS_svLabels = [s['label'] for s in sets]
        self.RS_svValues = [list(map(float, s['values'])) for s in sets]
        self.RS_svRamps = [list(s['ramps']) for s in sets]
        self.RS_svSoaks = [list(s['soaks']) for s in sets]
        self.RS_svActions = [list(s['actions']) for s in sets]
        self.RS_svBeeps = [list(s['beeps']) for s in sets]
        self.RS_svDescriptions = [list(s['descriptions']) for s in sets]
        a = cfg['active']
        self.svLabel = a['label']
        self.svValues = list(map(float, a['values']))
        self.svRamps = list(a['ramps'])
        self.svSoaks = list(a['soaks'])
        self.svActions = list(a['actions'])
        self.svBeeps = list(a['beeps'])
        self.svDescriptions = list(a['descriptions'])

    def setRSpattern(self, n):
        return SET_RS_PATTERN(self, n)

    def findRSset(self, label):
        return FIND_RS_SET(self, label)


class MainStub:
    def __init__(self, device, pidcontrol):
        self.qmc = _Qmc(device)
        self.ser = _Ser()
        self.pidcontrol = pidcontrol
        self.sent = []

    def sendmessage(self, msg):
        self.sent.append(msg)


def make_set(n, label):
    # Distinct numbers per set, so a loaded set is recognisable by its values.
    return {
        'label': label,
        'values': [100 * (n + 1) + j for j in range(8)],
        'ramps': [60 * (n + 1) + j for j in range(8)],
        'soaks': [30 * (n + 1) + j for j in range(8)],
        'actions': [((n + j) % 4) - 1 for j in range(8)],
        'beeps': [(n + j) % 2 == 0 for j in range(8)],
        'descriptions': [f'set{n + 1} row{j}' for j in range(8)],
    }


def config(name, labels):
    return {
        'name': name,
        'sets': [make_set(n, labels[n]) for n in range(3)],
        'active': {
            'label': 'Active',
            'values': [0.0] * 8,
            'ramps': [0] * 8,
            'soaks': [0] * 8,
            'actions': [-1] * 8,
            'beeps': [False] * 8,
            'descriptions': [''] * 8,
        },
    }


CONFIGS = [
    config('duplicates_and_empty', ['', 'Dry', 'Dry']),
    config('named', ['Dry', 'Roast', 'Cool']),
    config('long_label', ['x' * 299, 'b', '']),
]

# Arguments as they appear between the parentheses of pidRS(...).
ARGS = [
    '1', '2', '3', '4', '0', '-1', '+2', '2.9', '0.5', '1e0', '2.0', '010', '1_0', 'True', 'False',
    "'2'", '" 3 "', "'2.5'", "'Roast'", '"Roast"', "'Dry'", "'Cool'", "'Nope'", "''", 'Roast', "'Ro ast'",
    '', "'it\\'s'", "'x'", "'" + 'x' * 299 + "'",
]
DEVICES = [1, 0, 26]


def run_case(cfg, device, arg):
    pid = PIDStub(device, cfg)
    main = MainStub(device, pid)
    cs = 'pidRS(' + arg + ')'
    exec(RS_CODE, {'cs': cs, 'self': main, 'eval_limit': 300, '_log': _Log()})
    return {
        'config': cfg['name'],
        'device': device,
        'arg': arg,
        'echo': len(main.sent) > 0,
        'active': {
            'label': pid.svLabel,
            'values': pid.svValues,
            'ramps': pid.svRamps,
            'soaks': pid.svSoaks,
            'actions': pid.svActions,
            'beeps': pid.svBeeps,
            'descriptions': pid.svDescriptions,
        },
    }


cases = [run_case(c, d, a) for c in CONFIGS for d in DEVICES for a in ARGS]
fixture = {
    'source': 'gen_rs_reference.py: pid_control.py setRSpattern/findRSset and main.py pidRS branch, run by Python',
    'configs': CONFIGS,
    'cases': cases,
}
with open(OUT, 'w', encoding='utf-8') as f:
    json.dump(fixture, f, indent=1, ensure_ascii=False)
    f.write('\n')
print(f'{len(cases)} cases written to {OUT}')
