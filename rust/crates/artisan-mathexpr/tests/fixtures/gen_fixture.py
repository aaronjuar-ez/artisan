"""Generates python_parity.json: expressions and the results of Artisan's own
eval_math_expression (extracted from src/artisanlib/canvas.py by ast, Qt stubbed).

Usage: python3 -I gen_fixture.py <profile1.alog> <canvas.py> <util.py> <out.json>
"""
import ast, bisect, json, logging, math, random, sys, textwrap
from types import SimpleNamespace

PROFILE, CANVAS, UTIL, OUT = sys.argv[1:5]
logging.disable(logging.CRITICAL)

def func_source(path, names, cls=None):
    src = open(path, encoding='utf-8').read()
    lines = src.splitlines(keepends=True)
    tree = ast.parse(src)
    body = tree.body
    if cls:
        body = next(n for n in tree.body if isinstance(n, ast.ClassDef) and n.name == cls).body
    out = []
    for node in body:
        if isinstance(node, ast.FunctionDef) and node.name in names:
            start = min([node.lineno] + [d.lineno for d in node.decorator_list])
            raw = lines[start - 1:node.end_lineno]
            ind = len(raw[-len(raw)]) - len(raw[-len(raw)].lstrip(' '))
            def_line = next(l for l in raw if l.lstrip().startswith(('def ', '@')))
            ind = len(def_line) - len(def_line.lstrip(' '))
            fixed = []
            for l in raw:
                fixed.append(l[ind:] if l.startswith(' ' * ind) else l.lstrip(' ') if l.strip() == '' else l)
            pre = '    ' if cls else ''
            out.append(''.join((pre + l) if l.strip() else l for l in fixed))
    return out

canvas_methods = func_source(CANVAS, {
    'eval_math_expression', 'shiftValueEvalsign', 'shiftValueEvalsignBackground',
    'eventsInternal2ExternalValue', 'time2index', 'backgroundtime2index'}, cls='tgraphcanvas')
util_src = func_source(UTIL, {'timearray2index', 'events_internal_to_external_value', 'convertWeight'})
# weight_units constant
weight_units_line = "weight_units = ('g', 'Kg', 'lb', 'oz')"

# mathdictionary_base literal (from __init__)
csrc = open(CANVAS, encoding='utf-8').read()
ctree = ast.parse(csrc)
cls = next(n for n in ctree.body if isinstance(n, ast.ClassDef) and n.name == 'tgraphcanvas')
base_node = None
for n in ast.walk(cls):
    if isinstance(n, ast.AnnAssign) and isinstance(n.target, ast.Attribute) and n.target.attr == 'mathdictionary_base':
        base_node = n.value
base_dict = eval(compile(ast.Expression(base_node), '<base>', 'eval'), {'math': math})

ns = {'math': math, 'bisect_right': bisect.bisect_right, 'bisect': bisect,
      'Any': object, 'Callable': object, 'Sequence': list, 'Final': object,
      'logging': logging, 'sys': sys}
ns['_log'] = logging.getLogger('mathexpr')
class QApplication:
    @staticmethod
    def translate(_ctx, s): return s
ns['QApplication'] = QApplication
exec(compile('import math\nfrom bisect import bisect_right\n' + weight_units_line + '\n' + '\n'.join(util_src), 'util', 'exec'), ns)
exec(compile('class tgraphcanvas:\n' + '\n'.join(canvas_methods), 'canvas', 'exec'), ns)
Canvas = ns['tgraphcanvas']
Canvas.mathdictionary_base = base_dict

# ---------------- data ----------------
prof = ast.literal_eval(open(PROFILE, encoding='utf-8').read())
r3 = lambda xs: [round(x, 3) for x in xs]
timex = r3(prof['timex'])
temp1 = r3(prof['temp1'])
temp2 = r3(prof['temp2'])
def gradient60(ts, ys):
    n = len(ys); out = []
    for i in range(n):
        a, b = max(i - 1, 0), min(i + 1, n - 1)
        dt = ts[b] - ts[a]
        out.append(round((ys[b] - ys[a]) / dt * 60.0, 3) if dt else 0.0)
    return out
delta1 = gradient60(timex, temp1)
delta2 = gradient60(timex, temp2)
extratimex = [r3(x) for x in prof['extratimex']]
extratemp1 = [r3(x) for x in prof['extratemp1']]
extratemp2 = [r3(x) for x in prof['extratemp2']]
N = len(timex)
timeindex = prof['timeindex']
specialevents = prof['specialevents']
specialeventstype = prof['specialeventstype']
specialeventsvalue = prof['specialeventsvalue']
plotter_stack = [float(i) * 1.5 for i in range(1, 11)]
p1 = [round(math.sin(i / 50.0) * 10.0, 3) for i in range(N)]
plotter_results = [p1, [], [], [], [], [], [], [], []]
tare = [0.5, 1.5]

# background derived from the foreground in the same way in the Rust test
temp1B = [x + 1.0 for x in temp1]
temp2B = [x - 2.0 for x in temp2]
delta1B = [x * 0.5 for x in delta1]
delta2B = [x * 0.5 for x in delta2]

def make_canvas(bg, auc, rt, toff, stack):
    o = Canvas.__new__(Canvas)
    o.timex = timex; o.temp1 = temp1; o.temp2 = temp2
    o.delta1 = delta1; o.delta2 = delta2
    o.extratimex = extratimex; o.extratemp1 = extratemp1; o.extratemp2 = extratemp2
    o.extradevices = list(prof['extradevices'])
    o.timeindex = list(timeindex)
    o.specialevents = list(specialevents); o.specialeventstype = list(specialeventstype)
    o.specialeventsvalue = list(specialeventsvalue)
    o.plotterstack = list(stack)
    o.plotterequationresults = [list(x) for x in plotter_results]
    o.aw = SimpleNamespace(channel_tare_values=list(tare))
    o.ylimit = 150.0; o.ylimit_min = 50.0; o.zlimit = 50.0; o.zlimit_min = 0.0
    o.mode = 'C'; o.phases = [90, 148, 193, 207]; o.autoDRYflag = False
    o.weight = [2000.0, 1718.9999999999998, 'g']
    o.moisture_greens = 9.5
    o.ambientTemp = 20.2; o.ambient_humidity = 50.0; o.ambient_pressure = 1013.0
    o.flagstart = True; o.flagon = False
    o.xtcurveidx = 0; o.temp1BX = []; o.temp2BX = []; o.extratimexB = []
    o.AUCvalue = 12.5
    o.AUCbaseFlag = auc; o.AUCbegin = 2 if auc else 0; o.TPalarmtimeindex = 0
    o.AUCbase = 100.0
    o.AUCtargetFlag = auc; o.AUCbackground = 45.0 if auc else 0.0; o.AUCtarget = 30.0
    o.background = bg
    o.backgroundprofile = object() if bg else None
    o.timeB = list(timex) if bg else []
    o.abs_timeB = list(timex) if bg else []
    o.temp1B = list(temp1B) if bg else []
    o.temp2B = list(temp2B) if bg else []
    o.delta1B = list(delta1B) if bg else []
    o.delta2B = list(delta2B) if bg else []
    o.timeindexB = list(timeindex) if bg else [0] * 8
    o.weight_in_grams = None
    if rt is not None:
        o.RTtemp1 = rt['temp1']; o.RTtemp2 = rt['temp2']
        o.rateofchange1 = rt['ror1']; o.rateofchange2 = rt['ror2']
        o.RTextratemp1 = rt['extra_temp1']; o.RTextratemp2 = rt['extra_temp2']
    else:
        o.RTtemp1 = 0.0; o.RTtemp2 = 0.0; o.rateofchange1 = 0.0; o.rateofchange2 = 0.0
        o.RTextratemp1 = []; o.RTextratemp2 = []
    o.adderror = lambda *a, **k: None
    return o

def run(expr, case):
    o = make_canvas(case['bg'], case['auc'], case['rt'], case['toff'], plotter_stack)
    rt = case['rt']
    if rt is None:
        v = o.eval_math_expression(expr, case['t'], t_offset=case['toff'])
    else:
        v = o.eval_math_expression(expr, case['t'], RTsname=rt['name'], RTsval=rt['value'], t_offset=case['toff'])
    return float(v)

# ---------------- expressions ----------------
HAND = [
    "1", "2.5", "1e3", "1.5e-2", ".5", "7//2", "-7//2", "7%3", "-7%3", "2**10", "2**-1", "(-8)**(1/3)",
    "abs((-8)**(1/3))", "1/0", "0/1", "10//0", "pi", "e", "sqrt(16)", "sqrt(-1)", "log(100,10)", "log(0)",
    "exp(1)", "exp(1000)", "sin(0)+cos(0)", "tan(0.5)", "acos(0.5)", "asin(2)", "atan(1)*4", "radians(180)",
    "degrees(pi)", "min(3,1,2)", "max(3,1,2)", "min()", "max(Y1,Y2)", "pow(2,10)", "pow(-8,1/3)", "bit(2,7)",
    "bit(3,7)", "bit(0,-1)", "1<2<3", "3>2>5", "1==1.0", "1!=1", "not 0", "0 or 5", "0 and 5", "3 and 0",
    "1 if 0 else 2", "x", "t", "t+1", "Y1", "Y2", "Y1+Y2", "Y1-Y2", "Y3", "Y4", "Y5", "Y6", "Y10",
    "Y1[-1]", "Y1[-2]", "Y1[+5]", "Y2[-10]", "Y2[+3]", "Y1[-12]", "Y1[+60]", "Y1[+1]+Y2[+1]",
    "Y1{CHARGE}", "Y1{DROP}", "Y2{CHARGE+10}", "Y2{12}", "Y1{0}", "Y1{-1}", "Y1{5000}", "Y1{2.0}",
    "Y3{CHARGE}", "Y4[-3]", "Y5[+2]", "Y6{DRY}",
    "t[-5]", "t[+5]", "t[-10]", "t{CHARGE}", "t{3}", "t[+20]", "b[-1]",
    "R1", "R2", "R1[-1]", "R2[-4]", "R1[+3]", "R1{CHARGE}", "R2{DRY}", "RB1", "RB2", "RB1[-1]", "RB2[+1]",
    "RB2{CHARGE}", "RB1[+30]", "R3[-1]",
    "CHARGE", "DRY", "FCs", "FCe", "SCs", "SCe", "DROP", "COOL", "dCHARGE", "dDRY", "dFCs", "dDROP",
    "dCOOL", "pDRY", "pFCs", "AUCvalue", "AUCbase", "AUCtarget", "aTMP", "aHUM", "aPRE", "WEIGHTin",
    "MOISTUREin", "TEMPunit", "k", "o", "k*Y1+o", "E1", "E2", "E3", "E4", "E5", "E1+E2",
    "F1", "F2", "F10", "F0", "F11", "P1", "P1[-2]", "P2", "P0", "T1", "T2", "T3",
    "bCHARGE", "bDRY", "Y1+bCHARGE", "B1", "B2", "B1[-3]", "B2[+4]", "B1{CHARGE}", "B2{5}", "B1+B2",
    "(Y1+1)", "(Y1[-3]+1)", "(Y2+1)", "(x+1)", "x*2", "max(x,1)", "exp(x)",
    "Y1 + ", "Y1 Y2", "(1", "1)", "", "  Y1  ", "Y1 if Y2 > 100 else 0", "max(Y1,Y2)>100 and Y3<40",
    "Yy", "Ypp", "Y1uCHARGE", "pow(2)", "min(1,2", "t + 0*Y1",
]

RANDOM_TOKENS = [
    "Y1", "Y2", "Y3", "Y4", "Y5", "Y6", "Y1[-2]", "Y2[+4]", "Y3[-1]", "Y1{CHARGE}", "Y2{DRY+3}", "Y4[+10]",
    "R1", "R2", "R1[-1]", "RB1", "RB2[+2]", "R2{SCs}", "t", "t[-3]", "t[+7]", "t{FCs}", "x", "k", "o",
    "CHARGE", "DRY", "FCs", "FCe", "SCs", "DROP", "COOL", "dCHARGE", "dDROP", "pDRY", "pFCs",
    "AUCvalue", "aTMP", "WEIGHTin", "TEMPunit", "E1", "E2", "E3", "F1", "F3", "T1", "P1", "B1", "B2", "B1[-1]",
    "pi", "e", "1", "2", "3.5", "0", "0.5", "10", "100", "-1", "1e2", "7",
]
UNARY = ["-", "+", "not "]
BINOPS = ["+", "-", "*", "/", "//", "%", "**"]
CMPOPS = ["<", "<=", ">", ">=", "==", "!=", ]
FUNCS1 = ["sqrt", "log", "exp", "sin", "cos", "tan", "abs", "acos", "asin", "atan", "radians", "degrees"]
FUNCS2 = ["min", "max", "pow"]

def gen(rnd, depth):
    if depth <= 0 or rnd.random() < 0.25:
        return rnd.choice(RANDOM_TOKENS)
    k = rnd.random()
    if k < 0.35:
        return f"({gen(rnd, depth-1)} {rnd.choice(BINOPS)} {gen(rnd, depth-1)})"
    if k < 0.45:
        return f"{rnd.choice(UNARY)}{gen(rnd, depth-1)}"
    if k < 0.55:
        return f"{rnd.choice(FUNCS1)}({gen(rnd, depth-1)})"
    if k < 0.63:
        return f"{rnd.choice(FUNCS2)}({gen(rnd, depth-1)}, {gen(rnd, depth-1)})"
    if k < 0.72:
        return f"({gen(rnd, depth-1)} {rnd.choice(CMPOPS)} {gen(rnd, depth-1)})"
    if k < 0.78:
        return f"({gen(rnd, depth-1)} {rnd.choice(['and','or'])} {gen(rnd, depth-1)})"
    if k < 0.84:
        return f"({gen(rnd, depth-1)} if {gen(rnd, depth-1)} else {gen(rnd, depth-1)})"
    if k < 0.90:
        return f"({gen(rnd, depth-1)} {rnd.choice(CMPOPS)} {gen(rnd, depth-1)} {rnd.choice(CMPOPS)} {gen(rnd, depth-1)})"
    return f"({gen(rnd, depth-1)})"

def main():
    rnd = random.Random(20261202)
    rts = [
        {'name': 'Y1', 'value': 151.25, 'temp1': 151.25, 'temp2': 112.5, 'ror1': 4.5, 'ror2': 2.25,
         'extra_temp1': [80.5, 23.5, 30.0], 'extra_temp2': [79.0, 22.0, 31.0]},
        {'name': 'R2', 'value': 3.5, 'temp1': 150.0, 'temp2': 110.0, 'ror1': 5.0, 'ror2': 3.5,
         'extra_temp1': [70.0, 25.0, 31.0], 'extra_temp2': [60.0, 24.0, 30.0]},
    ]
    def pick_case():
        return {
            'bg': rnd.random() < 0.4,
            'auc': rnd.random() < 0.3,
            'rt': rnd.choice(rts) if rnd.random() < 0.3 else None,
            'toff': rnd.choice([0.0, 0.0, 1.5]),
            't': rnd.choice([rnd.uniform(0.0, 700.0), float(timex[rnd.randrange(N)]), 0.0, 2000.0]),
        }
    exprs = list(HAND) + [gen(rnd, 4) for _ in range(500)]
    cases = []
    for e in exprs:
        # hand expressions run in several contexts, random ones in one
        n = 4 if e in HAND else 1
        for _ in range(n):
            c = pick_case()
            # Artisan only uses rt and background variants with values present
            stack = plotter_stack
            try:
                r = run(e, c)
            except Exception as ex:  # Python-side harness failure must surface
                raise SystemExit(f"harness error on {e!r}: {ex!r}")
            cases.append(dict(c, e=e, r=('nan' if math.isnan(r) else r)))
    base = {
        'timex': timex, 'temp1': temp1, 'temp2': temp2, 'delta1': delta1, 'delta2': delta2,
        'extratimex': extratimex, 'extratemp1': extratemp1, 'extratemp2': extratemp2,
        'timeindex': timeindex, 'specialevents': specialevents,
        'specialeventstype': specialeventstype, 'specialeventsvalue': specialeventsvalue,
        'plotter_stack': plotter_stack, 'plotter_p1': p1, 'tare': tare,
        'cases': cases,
    }
    with open(OUT, 'w', encoding='utf-8') as f:
        json.dump(base, f, separators=(',', ':'))
    print(len(cases), 'cases written to', OUT)

main()
