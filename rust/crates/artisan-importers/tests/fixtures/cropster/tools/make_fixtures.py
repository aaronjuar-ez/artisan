#!/usr/bin/env python3
"""Builds the Cropster importer fixtures and their expected output.

Outputs (under tests/fixtures/cropster/):
  variants-NN.json     cases {name, spec, expected} packed into chunks under 700 KB:
                       every translation entry of every list in cropster.py, comment
                       types, edge paths. The expected output comes from the original
                       cropster.py (harness.py, spec mode). Curves are 8 samples long.
  files/<name>.xls     real Excel 97-2003 workbooks, read by real xlrd for expected output
  files/<name>.xlsx    the same content as .xlsx (xlrd 2 cannot read it, so the expected
                       output of the .xls is reused)
  files/<name>.expected.json

Run with TZ=UTC from any directory:  TZ=UTC python3 -I tools/make_fixtures.py
(needs xlrd 2.0.2, xlwt, openpyxl; regenerate tables with tools/gen_tables.py first if cropster.py changes).
Larger cases can be produced locally by raising the sample counts in this script.
"""
import ast
import datetime as dt
import json
import os
import sys

import openpyxl
import xlwt

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import harness  # noqa: E402

FIX = os.path.abspath(os.path.join(HERE, ".."))
SRC = harness.CROPSTER_PY
TZ_NOTE = "expected output was generated with TZ=UTC"


# ---- translation tables, read from the original source -----------------------
def load_tables():
    tree = ast.parse(open(SRC, encoding="utf-8").read())
    func = next(n for n in tree.body if isinstance(n, ast.FunctionDef) and n.name == "extractProfileCropsterXLS")
    ns = {}
    for stmt in func.body:
        if isinstance(stmt, (ast.Assign, ast.AnnAssign)) and stmt.value is not None:
            target = stmt.targets[0] if isinstance(stmt, ast.Assign) else stmt.target
            if isinstance(target, ast.Name) and (target.id.endswith("_trans") or target.id in ("curve_prefixa", "curve_postfixa")):
                try:
                    ns[target.id] = eval(compile(ast.Expression(stmt.value), SRC, "eval"), {}, ns)
                except Exception:
                    pass
        if isinstance(stmt, ast.Assign) and any(isinstance(t, ast.Name) and t.id == "res" for t in stmt.targets):
            break
    return {**ns, **{k.upper(): v for k, v in ns.items()}}


T = load_tables()


# ---- cell helpers -------------------------------------------------------------
def S(x):
    return ["s", x]


def N(x):
    return ["n", float(x)]


def D(x):
    return ["d", float(x)]


def B(x):
    return ["b", bool(x)]


def E(code):
    return ["e", code]


def xl_serial(d):
    delta = d - dt.datetime(1899, 12, 30)
    return delta.days + delta.seconds / 86400 + delta.microseconds / 86400e6


SERIAL_2019 = xl_serial(dt.datetime(2019, 6, 6, 23, 11, 0))

# column layout used by the General sheet builder (header text lives in row 0)
GENERAL_EN = [
    (0, "Id-Tag", S("AB12")),
    (1, "Lot name", S("Ethiopia Yirgacheffe")),
    (2, "Profile", S("Test profile")),
    (3, "Machine", S("Probat P12")),
    (4, "Roast technician", S("Ann")),
    (5, "Ambient temp.", N(21.5)),
    (6, "Sensorial score", N(85)),
    (7, "Date", D(SERIAL_2019)),
    (8, "Start weight", N(250)),
    (9, "Start weight unit", S("G")),
    (10, "End weight", N(212)),
    (11, "End weight unit", S("G")),
    (12, "Sensorial notes", S("Floral, citrus")),
    (13, "Roasting notes", S("Even development")),
    (26, "Roast value", N(45.5)),
    (27, "Roast value 2", N(40.2)),
]


def general_sheet(entries, name="General", rows_extra=None):
    """Sheet 0: row 0 headers, row 1 values. entries: list of (col, header, cell)."""
    width = max(c for c, _, _ in entries) + 1
    head = [None] * width
    vals = [None] * width
    for col, header, cell in entries:
        head[col] = S(header) if header is not None else None
        vals[col] = cell
    rows = [head, vals]
    if rows_extra:
        rows.extend(rows_extra)
    return {"name": name, "rows": rows}


def with_header(entries, col, new_header):
    out = []
    for c, h, cell in entries:
        out.append((c, new_header if c == col else h, cell))
    return out


def curve_sheet(name, header_time, header_value, pairs):
    rows = [[S(header_time), S(header_value)]]
    rows += [[N(t), N(v)] if not isinstance(v, list) else [N(t), v] for t, v in pairs]
    return {"name": name, "rows": rows}


def comments_sheet(rows):
    """Sheet 1 (always used as the comments sheet): header row + [time, _, type, value]."""
    out = [[S("Time"), S("Name"), S("Type"), S("Value")]]
    for t, typ, val in rows:
        out.append([N(t), S(""), S(typ), val])
    return {"name": "Comments", "rows": out}


TIMES = [0, 30, 60, 90, 120, 150, 180, 210]
BT_TEMPS = [100, 110, 120, 130, 140, 150, 160, 165]
CTRL_VALUES = [10, 10, 50, 50, 80, 80, 100, 100]


def bt_sheet(name="Curve - Bean temp.", header="Temperature", temps=BT_TEMPS):
    return curve_sheet(name, "Time", header, list(zip(TIMES, temps)))


def et_sheet(name="Curve - Exhaust temp.", header="Temperature", temps=None):
    temps = temps or [t + 20 for t in BT_TEMPS]
    return curve_sheet(name, "Time", header, list(zip(TIMES, temps)))


def control_sheet(name, values=CTRL_VALUES):
    return curve_sheet(name, "Time", "Value", list(zip(TIMES, values)))


def spec(sheets, datemode=0):
    return {"datemode": datemode, "sheets": sheets}


BASE_COMMENTS = [
    (60, "First crack", N(0)),
    (150, "Second crack", N(0)),
    (30, "Airflow", N(60)),
    (90, "Gas", N(40)),
    (120, "Comment", S("looks even")),
    (180, "Duration", N(0)),
]


def base_spec(extra_sheets=(), general=None, comments=BASE_COMMENTS, bt=None):
    sheets = [general or general_sheet(GENERAL_EN), comments_sheet(comments), bt or bt_sheet()]
    sheets.extend(extra_sheets)
    return spec(sheets)


# ---- case collection -----------------------------------------------------------
cases = []


def add(name, sp):
    cases.append({"name": name, "spec": sp})


# 1) every sheet name of every curve list, alone with BT and comments
CURVE_LISTS = {k: v for k, v in T.items() if k.startswith("curve_") and k.endswith("_trans")}
for list_name, names in sorted(CURVE_LISTS.items()):
    for i, nm in enumerate(names):
        for header in ("Temperature", "Temperature FAHRENHEIT"):
            if header != "Temperature" and not list_name.startswith(("curve_bt", "curve_et", "curve_env", "curve_burner")):
                continue
            if list_name.endswith("control_trans"):
                sheet = control_sheet(nm)
            else:
                sheet = curve_sheet(nm, "Time", header, list(zip(TIMES, [t + i % 7 for t in BT_TEMPS])))
            if nm in T["curve_bt_trans"]:
                sheets_extra = []
                sp = spec([general_sheet(GENERAL_EN), comments_sheet(BASE_COMMENTS), sheet])
            else:
                sp = base_spec(extra_sheets=[sheet])
            add(f"sheet:{list_name}[{i}]:{header.split()[-1]}:{nm}", sp)

# 2) every label of every header list (general sheet), each with its own header text
HEADER_LISTS = {
    "id_tag_trans": (0, "string"),
    "date_trans": (7, "date"),
    "sensory_score_tag_trans": (6, "float"),
    "ambient_temp_trans": (5, "float"),
    "start_weight_trans": (8, "float"),
    "start_weight_unit_trans": (9, "str"),
    "end_weight_trans": (10, "float"),
    "end_weight_unit_trans": (11, "str"),
}
for list_name, (col, kind) in HEADER_LISTS.items():
    for i, label in enumerate(T[list_name.upper()]):
        entries = with_header(GENERAL_EN, col, label)
        add(f"header:{list_name}[{i}]", base_spec(general=general_sheet(entries)))
for tag, pos, labels in T["FLOAT_TAG_LABELS_TRANS"] + T["STRING_TAG_LABELS_TRANS"]:
    if tag in ("whole_color", "ground_color"):
        col = 26 if tag == "whole_color" else 27
    else:
        col = {"beans": 1, "title": 2, "roastertype": 3, "operator": 4, "cuppingnotes": 12, "roastingnotes": 13}[tag]
    for i, label in enumerate(labels):
        entries = with_header(GENERAL_EN, col, label)
        add(f"label:{tag}[{i}]", base_spec(general=general_sheet(entries)))
# fallback to row 1 column positions, when the header is unknown
for tag, pos, labels in T["STRING_TAG_LABELS_TRANS"] + [(t, p, l) for t, p, l in T["FLOAT_TAG_LABELS_TRANS"]]:
    if pos is None:
        continue
    entries = [(c, "Unknown" if c == pos else h, v) for c, h, v in GENERAL_EN]
    add(f"fallback:{tag}:col{pos}", base_spec(general=general_sheet(entries)))

# 3) every comment type of each comment list, with numeric and text values
COMMENT_LISTS = ["TURNING_POINT_TRANS", "COLOR_CHANGE_TRANS", "FIRST_CRACK_TRANS", "SECOND_CRACK_TRANS",
                 "GAS_TRANS", "AIRFLOW_TRANS", "COMMENT_TRANS"]
for list_name in COMMENT_LISTS:
    for i, label in enumerate(T[list_name]):
        for val_kind, val in (("num", N(40)), ("text", S("3.7")), ("bad", S("abc")), ("empty", S(""))):
            rows = [(45, label, val), (150, label, val)]
            add(f"comment:{list_name}[{i}]:{val_kind}", base_spec(comments=rows))
for label in ("First crack end", "Second crack end", "Duration", "Something else", "Burner", "Fan"):
    add(f"comment:literal:{label}", base_spec(comments=[(60, label, N(55)), (120, label, S("text value"))]))

# 4) event and control-curve edge cases
add("control:airflow-changes", base_spec(extra_sheets=[control_sheet(T["CURVE_AIRFLOW_CONTROL_TRANS"][0])]))
add("control:all-four", base_spec(extra_sheets=[
    control_sheet(T["CURVE_AIRFLOW_CONTROL_TRANS"][0]),
    control_sheet(T["CURVE_DRUM_SPEED_CONTROL_TRANS"][0], [0, 0, 1, 1, 1, 2, 2, 2]),
    control_sheet(T["CURVE_DRUM_PRESSURE_CONTROL_TRANS"][0], [5, 6, 6, 6, 9, 9, 9, 9]),
    control_sheet(T["CURVE_GAS_CONTROL_TRANS"][0], [0.4, 0.6, 0.6, 1.5, 1.4, 2.6, 2.4, 3]),
]))
add("control:comment-events-without-gas-or-airflow", base_spec(
    comments=[(60, "Something", N(20))],
    extra_sheets=[control_sheet(T["CURVE_DRUM_SPEED_CONTROL_TRANS"][0], [0, 1, 1, 0, 0, 0, 1, 1])]))
add("comments:no-comments-sheet", spec([general_sheet(GENERAL_EN), bt_sheet()]))
add("comments:comments-is-index-1-whatever-its-name", spec([general_sheet(GENERAL_EN),
    curve_sheet("Notes", "Time", "Value", [(60, 3), (150, 4)]), bt_sheet()]))
add("comments:short-comments-sheet", spec([general_sheet(GENERAL_EN), {"name": "Comments", "rows": [[S("a"), S("b")], [N(60), S("x")]]}, bt_sheet()]))
add("comments:empty-value-cells", base_spec(comments=[(60, "Gas", None), (90, "Airflow", ["n", 99.5])]))
add("comments:rounding-half-even", base_spec(comments=[(60, "Something", N(2.5)), (90, "Gas", N(3.5)), (120, "Something", S("1_000"))]))
add("comments:time-picks-closest", base_spec(comments=[(44, "First crack", N(0)), (100, "Gas", N(20)), (500, "Something", N(1))]))
add("comments:control-on-empty-curve", base_spec(extra_sheets=[{"name": "Curve - Gas control", "rows": [[S("Time"), S("Value")]]}]))
add("comments:turning-point-ignored", base_spec(comments=[(60, "Turning point", N(0)), (90, "Gas", N(20))]))

# 5) extra curves: channel alternation, names, padding, Extra 2
extra_names = [T["CURVE_ENV_TEMP_TRANS"][0], T["CURVE_BURNER_TEMP_TRANS"][0], T["CURVE_DRUM_SPEED_TRANS"][0],
               T["CURVE_STACK_TEMP_TRANS"][0], T["CURVE_RETURN_TEMP_TRANS"][0]]
add("extras:alternating-channels", base_spec(extra_sheets=[
    curve_sheet(extra_names[0], "Time", "Temperature", list(zip(TIMES, BT_TEMPS))),
    curve_sheet(extra_names[1], "Time", "Value", list(zip(TIMES, [5] * 8))),
    curve_sheet(extra_names[2], "Time", "Value", list(zip(TIMES, [10] * 8))),
    curve_sheet(extra_names[3], "Time", "Temperature", list(zip(TIMES, [60] * 8))),
]))
add("extras:odd-count-gets-extra2", base_spec(extra_sheets=[
    curve_sheet("Curve - Env. temp.", "Time", "Temperature", list(zip(TIMES, BT_TEMPS))),
]))
add("extras:short-and-long-curves", base_spec(extra_sheets=[
    curve_sheet("Curve - Env. temp.", "Time", "Temperature", list(zip(TIMES[:5], BT_TEMPS[:5]))),
    curve_sheet("Curve - Burner temp.", "Time", "Temperature", list(zip(TIMES + [240, 270], BT_TEMPS + [170, 175]))),
]))
add("extras:name-prefix-postfix-forms", base_spec(extra_sheets=[
    curve_sheet("Curve - Ambient temperature", "Time", "T", list(zip(TIMES, BT_TEMPS))),
    curve_sheet("Kurve - Brennertemp.", "Time", "T", list(zip(TIMES, BT_TEMPS))),
    curve_sheet("Curve - Gas", "Time", "T", list(zip(TIMES, [1] * 8))),
]))
add("extras:leading-space-sheet-name-is-skipped", base_spec(extra_sheets=[
    curve_sheet(" Curve - Gas", "Time", "T", list(zip(TIMES, [1] * 8))),
    curve_sheet("Curve - Env. temp.", "Time", "T", list(zip(TIMES, BT_TEMPS))),
]))
add("extras:trailing-space-name-with-space-key", base_spec(extra_sheets=[
    curve_sheet("Curve - Env. temp. ", "Time", "T", list(zip(TIMES, BT_TEMPS))),
]))
add("extras:empty-time-column-matches-but-fails", base_spec(extra_sheets=[
    {"name": "Curve - Env. temp.", "rows": [[S("Time"), S("T")]]},
    curve_sheet("Curve - Burner temp.", "Time", "T", list(zip(TIMES, BT_TEMPS))),
]))

# 6) BT / ET selection and modes
add("bt:fahrenheit-mode", spec([general_sheet(GENERAL_EN), comments_sheet(BASE_COMMENTS), bt_sheet(header="Bean FAHRENHEIT")]))
add("bt:no-curve-sheets", spec([general_sheet(GENERAL_EN), comments_sheet(BASE_COMMENTS)]))
add("bt:only-et-present", spec([general_sheet(GENERAL_EN), comments_sheet([(60, "First crack", N(0))]),
                                et_sheet(name="Curve - Burner temp.", header="FAHRENHEIT")]))
add("et:env-curve-has-priority", spec([general_sheet(GENERAL_EN), comments_sheet([]), bt_sheet(),
                                       et_sheet(name="Curve - Exhaust temp."), et_sheet(name="Curve - Env. temp.", temps=[1.0] * 8)]))
add("et:exhaust-when-no-env", spec([general_sheet(GENERAL_EN), comments_sheet([]), bt_sheet(),
                                    et_sheet(name="Curve - Exhaust temp.", temps=[2.0] * 8)]))
add("et:length-mismatch-keeps-bt-times", spec([general_sheet(GENERAL_EN), comments_sheet([]), bt_sheet(),
                                               curve_sheet("Curve - Exhaust temp.", "Time", "T", list(zip(TIMES[:4], [1.0] * 4)))]))
add("bt:text-number-cells-are-parsed", spec([general_sheet(GENERAL_EN), comments_sheet([]),
    curve_sheet("Curve - Bean temp.", "Time", "T", [(0, 1)] + [(t, 0) for t in TIMES[1:]])]))
add("bt:empty-value-aborts-bt", spec([general_sheet(GENERAL_EN), comments_sheet([]),
    {"name": "Curve - Bean temp.", "rows": [[S("Time"), S("FAHRENHEIT")], [N(0), N(100)], [N(30), None], [N(60), N(110)]]}]))
add("bt:single-column-sheet-aborts", spec([general_sheet(GENERAL_EN), comments_sheet([]),
    {"name": "Curve - Bean temp.", "rows": [[S("Time")], [N(0)], [N(30)]]}]))
add("bt:header-only-sheet", spec([general_sheet(GENERAL_EN), comments_sheet([]),
    {"name": "Curve - Bean temp.", "rows": [[S("Time"), S("T")]]}]))
add("bt:first-sheet-match-only", spec([general_sheet(GENERAL_EN), comments_sheet([]),
    bt_sheet(), bt_sheet(name="Curve - Bean temperature", temps=[1.0] * 8)]))
add("bt:timex-without-zero-charge-index-0", spec([general_sheet(GENERAL_EN), comments_sheet([]),
    curve_sheet("Curve - Bean temp.", "Time", "T", list(zip([15, 45, 75, 105], [100, 105, 110, 115])))]))
add("bt:zero-in-middle-sets-charge", spec([general_sheet(GENERAL_EN), comments_sheet([]),
    curve_sheet("Curve - Bean temp.", "Time", "T", list(zip([15, 0, 75, 105], [100, 105, 110, 115])))]))
add("bt:temp2-length-mismatch-with-et", spec([general_sheet(GENERAL_EN), comments_sheet([]), bt_sheet(),
    curve_sheet("Curve - Exhaust temp.", "Time", "T", list(zip(TIMES[:4], [1.0] * 4)))]))

# 7) general sheet edge cases
add("general:only-header-row", spec([{"name": "General", "rows": [[S("Id-Tag"), S("Lot name")]]}, comments_sheet([]), bt_sheet()]))
add("general:no-rows", spec([{"name": "General", "rows": []}, comments_sheet([]), bt_sheet()]))
add("general:no-sheets", spec([]))
add("general:id-tag-numeric-value", base_spec(general=general_sheet([(0, "ID-Tag", N(1234)), (1, "Lot name", N(3.5))])))
add("general:id-tag-no-digits", base_spec(general=general_sheet([(0, "Id-Tag", S("ABC"))])))
add("general:id-tag-empty-cell-no-batch", base_spec(general=general_sheet([(0, "Id-Tag", None), (1, "Lot name", S("x"))])))
add("general:id-tag-from-row1-when-no-header", base_spec(general=general_sheet([(0, "Unknown", S("XY-007")), (1, "Lot name", S("x"))])))
add("general:id-tag-with-spaces-and-sign", base_spec(general=general_sheet([(0, "Id-Tag", S(" ZZ+42 "))])))
add("general:empty-float-cell-no-fallback", base_spec(general=general_sheet([(26, "Roast value", None)])))
add("general:float-text-with-underscore", base_spec(general=general_sheet([(5, "Ambient temp.", S("2_1.5"))])))
add("general:float-text-bad", base_spec(general=general_sheet([(5, "Ambient temp.", S("warm"))])))
add("general:date-text-not-date-ctype", base_spec(general=general_sheet([(7, "Date", S(str(SERIAL_2019)))])))
add("general:date-fallback-column-8-text-fails", base_spec(general=general_sheet([(7, "Other", S("nope"))])))
add("general:date-zero-serial-is-invalid", base_spec(general=general_sheet([(7, "Date", D(0))])))
add("general:date-negative-raises-no-date", base_spec(general=general_sheet([(7, "Date", D(-5))])))
add("general:date-1904-system", spec([general_sheet([(7, "Date", D(SERIAL_2019 - 1462))]), comments_sheet([]), bt_sheet()], datemode=1))
add("general:date-fallback-uses-column-7-number", base_spec(general=general_sheet([(7, "Other", N(SERIAL_2019))])))
add("general:date-column-only-when-date", base_spec(general=general_sheet([(7, "Date", N(SERIAL_2019))])))
add("general:sensory-positive", base_spec(general=general_sheet([(6, "Sensorial score", N(85))])))
add("general:sensory-zero", base_spec(general=general_sheet([(6, "Sensorial score", N(0))])))
add("general:sensory-negative", base_spec(general=general_sheet([(6, "Sensorial score", N(-3))])))
add("general:sensory-over-100", base_spec(general=general_sheet([(6, "Sensorial score", N(120))])))
add("general:sensory-bad-text", base_spec(general=general_sheet([(6, "Sensorial score", S("n/a"))])))
add("general:weight-units-kg-lbs", base_spec(general=general_sheet([(8, "Start weight", N(5)), (9, "Start weight unit", S("KG")), (10, "End weight", N(4)), (11, "End weight unit", S("LBS"))])))
add("general:weight-units-oz", base_spec(general=general_sheet([(8, "Start weight", N(5)), (9, "Start weight unit", S("OZ")), (10, "End weight", N(4)), (11, "End weight unit", S("KG"))])))
add("general:weight-unit-invalid-keeps-default", base_spec(general=general_sheet([(8, "Start weight", N(5)), (9, "Start weight unit", S("stone")), (10, "End weight", N(4)), (11, "End weight unit", S("KG"))])))
add("general:weight-start-only-no-weight", base_spec(general=general_sheet([(8, "Start weight", N(5))])))
add("general:weight-bad-float-blocks-block", base_spec(general=general_sheet([(8, "Start weight", N(5)), (10, "End weight", S("bad")), (11, "End weight unit", S("KG"))])))
add("general:weight-unit-empty-cell", base_spec(general=general_sheet([(8, "Start weight", N(5)), (9, "Start weight unit", None), (10, "End weight", N(4))])))
add("general:duplicate-headers-last-wins", base_spec(general=general_sheet([(0, "Profile", S("first")), (2, "Profile", S("second"))])))
add("general:unicode-profile-escaped", base_spec(general=general_sheet([(2, "Profile", S("Äthiopien 日本 \U0001F600"))])))
add("general:backslash-and-quote", base_spec(general=general_sheet([(2, "Profile", S('a\\b "q"\n'))])))
add("general:cupping-notes-blank", base_spec(general=general_sheet([(12, "Sensorial notes", None)])))
add("general:flavor-values-only-when-score", base_spec(general=general_sheet([(0, "Id-Tag", S("A1"))])))
add("general:row1-short-no-fallback-columns", spec([{"name": "General", "rows": [[S("Id-Tag"), S("Lot")], [S("Q9"), S("beanz")]]}, comments_sheet([]), bt_sheet()]))
add("general:two-row-sheet-length-mismatch-zip", spec([{"name": "General", "rows": [[S("a"), S("b"), S("c")], [N(1), N(2)]]}, comments_sheet([]), bt_sheet()]))

# 8) extra sheets with a sheet index that differs, and text in a curve header
add("sheets:control-name-with-whitespace-aborts-events", base_spec(extra_sheets=[
    control_sheet(" Curve - Airflow control", [10, 20, 30, 40, 50, 60, 70, 80])]))
add("sheets:control-col1-missing-aborts-events", base_spec(extra_sheets=[
    {"name": "Curve - Airflow control", "rows": [[S("Time")], [N(30)], [N(60)]]}]))
add("sheets:extra-with-only-time-column", base_spec(extra_sheets=[
    {"name": "Curve - Env. temp.", "rows": [[S("Time")], [N(30)]]}]))
add("sheets:extra-second-channel-length-check", base_spec(extra_sheets=[
    curve_sheet("Curve - Env. temp.", "Time", "T", list(zip(TIMES, BT_TEMPS))),
    curve_sheet("Curve - Burner temp.", "Time", "T", list(zip(TIMES[:6], BT_TEMPS[:6]))),
    curve_sheet("Curve - Stack temp.", "Time", "T", list(zip(TIMES, BT_TEMPS))),
]))
add("sheets:extra-channel1-value-error-partial-state", base_spec(extra_sheets=[
    {"name": "Curve - Env. temp.", "rows": [[S("Time"), S("T")], [N(0), N(100)], [N(30), S("x")]]},
    curve_sheet("Curve - Burner temp.", "Time", "T", list(zip(TIMES[:2], BT_TEMPS[:2]))),
]))
add("sheets:extra-channel1-time-error-then-no-extra2", base_spec(extra_sheets=[
    {"name": "Curve - Env. temp.", "rows": [[S("Time"), S("T")], [S("bad"), N(100)], [N(30), N(102)]]},
]))
add("sheets:extra2-error-path-raises", base_spec(extra_sheets=[
    {"name": "Curve - Env. temp.", "rows": [[S("Time"), S("T")], [N(0), N(100)], [N(30), S("x")]]},
    {"name": "Curve - Burner temp.", "rows": [[S("Time"), S("T")], [N(0), N(100)]]},
]))
add("sheets:duplicate-sheet-names-last-index", base_spec(extra_sheets=[
    curve_sheet("Curve - Gas", "Time", "T", list(zip(TIMES, [1] * 8))),
    curve_sheet("Curve - Gas", "Time", "T", list(zip(TIMES, [2] * 8))),
]))
add("sheets:padding-extradevices-without-timex", spec([general_sheet(GENERAL_EN), comments_sheet([])]))
add("sheets:padding-int-minus-one", base_spec(extra_sheets=[
    curve_sheet("Curve - Env. temp.", "Time", "T", list(zip(TIMES[:6], BT_TEMPS[:6]))),
    curve_sheet("Curve - Burner temp.", "Time", "T", list(zip(TIMES[:4], BT_TEMPS[:4]))),
    curve_sheet("Curve - Stack temp.", "Time", "T", list(zip(TIMES[:3], BT_TEMPS[:3]))),
]))
add("sheets:empty-extra-timex-padding-raises", spec([general_sheet(GENERAL_EN), comments_sheet([]), bt_sheet(),
    {"name": "Curve - Env. temp.", "rows": [[S("Time"), S("T")]]}]))

# 9) language sets (sheet names + labels of one language at a time)
def at(values, k):
    """The k-th entry of a sequence, or its last entry when it is shorter."""
    return values[min(k, len(values) - 1)]


def pick(list_name, k):
    """The k-th entry of a table, or its last entry when the table is shorter."""
    values = T[list_name]
    return values[min(k, len(values) - 1)]


lang_specs = {}
for k in range(10):  # language index: EN, DE, ES, FR, IT, PT, RU, KO, JP, CN simplified
    gen_entries = []
    gen_entries.append((0, pick("ID_TAG_TRANS", k), S("AB12")))
    gen_entries.append((1, at(T["STRING_TAG_LABELS_TRANS"][0][2], k), S("Lot")))
    gen_entries.append((2, at(T["STRING_TAG_LABELS_TRANS"][1][2], k), S("Profile X")))
    gen_entries.append((3, at(T["STRING_TAG_LABELS_TRANS"][2][2], k), S("Machine")))
    gen_entries.append((4, at(T["STRING_TAG_LABELS_TRANS"][3][2], k), S("Tech")))
    gen_entries.append((5, pick("AMBIENT_TEMP_TRANS", k), N(20.0)))
    gen_entries.append((6, pick("SENSORY_SCORE_TAG_TRANS", k), N(90)))
    gen_entries.append((7, pick("DATE_TRANS", k), D(SERIAL_2019)))
    gen_entries.append((8, pick("START_WEIGHT_TRANS", k), N(100)))
    gen_entries.append((9, pick("START_WEIGHT_UNIT_TRANS", k), S("G")))
    gen_entries.append((10, pick("END_WEIGHT_TRANS", k), N(90)))
    gen_entries.append((11, pick("END_WEIGHT_UNIT_TRANS", k), S("G")))
    gen_entries.append((12, at(T["STRING_TAG_LABELS_TRANS"][4][2], k), S("notes c")))
    gen_entries.append((13, at(T["STRING_TAG_LABELS_TRANS"][5][2], k), S("notes r")))
    gen_entries.append((26, at(T["FLOAT_TAG_LABELS_TRANS"][0][2], k), N(44)))
    gen_entries.append((27, at(T["FLOAT_TAG_LABELS_TRANS"][1][2], k), N(39)))
    lang_sheets = [
        general_sheet(gen_entries),
        comments_sheet([(60, pick("FIRST_CRACK_TRANS", k), N(0)), (90, pick("GAS_TRANS", k), N(30)),
                        (120, pick("AIRFLOW_TRANS", k), N(20)), (150, pick("COMMENT_TRANS", k), S("ok"))]),
        bt_sheet(name=T["CURVE_BT_TRANS"][min(k * 2, len(T["CURVE_BT_TRANS"]) - 1)]),
        curve_sheet(T["CURVE_ENV_TEMP_TRANS"][min(k * 2, len(T["CURVE_ENV_TEMP_TRANS"]) - 1)], "Time", "T", list(zip(TIMES, BT_TEMPS))),
        curve_sheet(T["CURVE_GAS_TRANS"][min(k, len(T["CURVE_GAS_TRANS"]) - 1)], "Time", "T", list(zip(TIMES, [5] * 8))),
        control_sheet(T["CURVE_AIRFLOW_CONTROL_TRANS"][min(k, len(T["CURVE_AIRFLOW_CONTROL_TRANS"]) - 1)]),
    ]
    add(f"lang:set[{k}]", spec(lang_sheets))
    lang_specs[k] = spec(lang_sheets)
    # language variant with the same labels but the BT sheet under the k-th name of the list
    add(f"lang:bt-name[{k}]", spec([general_sheet(gen_entries), comments_sheet([]),
                                    bt_sheet(name=T["CURVE_BT_TRANS"][k % len(T["CURVE_BT_TRANS"])])]))

# 10) non-ASCII sheet names and labels in comments (escaped as Python does)
add("lang:cjk-comment-escape", base_spec(comments=[(60, "热风温度测试正常高一点", S("中文备注"))]))
add("lang:nul-and-control-chars", base_spec(comments=[(60, "Gas", S("tab\there\u0001"))]))

# ---- expected output ------------------------------------------------------------
def expected_for(sp):
    class A:
        xls = None
        spec = None

    path = os.path.join(FIX, "_tmp_spec.json")
    with open(path, "w", encoding="utf-8") as f:
        json.dump(sp, f, ensure_ascii=False)
    a = A()
    a.spec = path
    out = harness.run(a)
    os.remove(path)
    return out


FILE_CASES = {
    "en_full": base_spec(extra_sheets=[et_sheet(), control_sheet(T["CURVE_AIRFLOW_CONTROL_TRANS"][0]),
                                       curve_sheet("Curve - Env. temp.", "Time", "Temperature", list(zip(TIMES, BT_TEMPS)))]),
    "fahrenheit_weights": spec([general_sheet([(8, "Start weight", N(5)), (9, "Start weight unit", S("KG")),
                                               (10, "End weight", N(4)), (11, "End weight unit", S("LBS")),
                                               (6, "Sensorial score", N(-3))] + GENERAL_EN[7:]),
                                comments_sheet(BASE_COMMENTS), bt_sheet(header="Bean FAHRENHEIT")]),
    "minimal_general": spec([general_sheet(GENERAL_EN)]),
    "comments_at_index_1": spec([general_sheet(GENERAL_EN), bt_sheet(), et_sheet()]),
}


def write_xls(sp, path):
    wb = xlwt.Workbook(encoding="utf-8")
    date_style = xlwt.easyxf(num_format_str="yyyy-mm-dd hh:mm:ss")
    for sh in sp["sheets"]:
        ws = wb.add_sheet(sh["name"])
        for r, row in enumerate(sh["rows"]):
            for c, cell in enumerate(row):
                if cell is None:
                    continue
                kind, val = cell
                if kind == "d":
                    ws.write(r, c, val, date_style)
                else:
                    ws.write(r, c, val)
    wb.save(path)


def write_xlsx(sp, path):
    wb = openpyxl.Workbook()
    wb.remove(wb.active)
    epoch = dt.datetime(1899, 12, 30)
    for sh in sp["sheets"]:
        ws = wb.create_sheet(sh["name"])
        for r, row in enumerate(sh["rows"], start=1):
            for c, cell in enumerate(row, start=1):
                if cell is None:
                    continue
                kind, val = cell
                if kind == "d":
                    ws.cell(row=r, column=c, value=epoch + dt.timedelta(days=val)).number_format = "yyyy-mm-dd hh:mm:ss"
                else:
                    ws.cell(row=r, column=c, value=val)
    wb.save(path)


def build_files():
    files_dir = os.path.join(FIX, "files")
    os.makedirs(files_dir, exist_ok=True)
    named = dict(FILE_CASES)
    for k in (0, 2, 8, 9):  # EN, DE, JP, CN simplified label sets
        named[f"lang_{k}"] = lang_specs[k]
    for name, sp in named.items():
        xls_path = os.path.join(files_dir, f"{name}.xls")
        xlsx_path = os.path.join(files_dir, f"{name}.xlsx")
        write_xls(sp, xls_path)
        write_xlsx(sp, xlsx_path)
        class A:
            pass
        real = A()
        real.xls, real.spec = xls_path, None
        from_real = harness.run(real)
        fake_spec = os.path.join(files_dir, "_spec.json")
        json.dump(sp, open(fake_spec, "w", encoding="utf-8"), ensure_ascii=False)
        fake = A()
        fake.xls, fake.spec = None, fake_spec
        from_fake = harness.run(fake)
        os.remove(fake_spec)
        if from_real != from_fake:
            raise SystemExit(f"{name}: real xlrd and the spec book disagree")
        with open(os.path.join(files_dir, f"{name}.expected.json"), "w", encoding="utf-8") as f:
            json.dump(from_real, f, ensure_ascii=False, indent=1)
        print(f"files/{name}: xls/xlsx written, expected from real xlrd")


CHUNK_BYTES = 700_000  # each committed fixture stays well under 1 MB


def write_variant_chunks(out_cases):
    """Packs the cases into variants-NN.json files of at most CHUNK_BYTES each."""
    for old in os.listdir(FIX):
        if old.startswith("variants") and old.endswith(".json"):
            os.remove(os.path.join(FIX, old))
    chunks, current, size = [], [], 0
    for case in out_cases:
        text = json.dumps(case, ensure_ascii=False, separators=(",", ":"))
        if current and size + len(text) > CHUNK_BYTES:
            chunks.append(current)
            current, size = [], 0
        current.append(case)
        size += len(text)
    if current:
        chunks.append(current)
    for i, chunk in enumerate(chunks, start=1):
        path = os.path.join(FIX, f"variants-{i:02d}.json")
        with open(path, "w", encoding="utf-8") as f:
            json.dump({"note": TZ_NOTE, "cases": chunk}, f, ensure_ascii=False, separators=(",", ":"))
    return len(chunks)


def main():
    os.environ.setdefault("TZ", "UTC")
    build_files()
    out_cases = []
    for c in cases:
        exp = expected_for(c["spec"])
        out_cases.append({"name": c["name"], "spec": c["spec"], "expected": exp})
    n = write_variant_chunks(out_cases)
    print(f"variants-*.json: {len(out_cases)} cases in {n} chunks")


if __name__ == "__main__":
    main()
