#!/usr/bin/env python3
"""Runs the ORIGINAL artisanlib/cropster.py importer outside Artisan.

Only PyQt6 (QDateTime/Qt), artisanlib.util and artisanlib.atypes are stubbed; the
cropster.py source is executed unmodified. Two input modes:

  harness.py --xls FILE.xls            real xlrd 2.0.2 reads the workbook
  harness.py --spec SPEC.json          a fake xlrd book built from a JSON spec

The spec format: {"datemode": 0|1, "sheets": [{"name": str, "rows": [[cell, ...], ...]}]}
where a cell is null (empty), ["s", text], ["n", float], ["b", bool], ["d", serial]
(a date-formatted number) or ["e", xlrd_error_code]. Rows may be ragged; xlrd pads
them to the widest row.

Prints the ProfileData dict as JSON (or {"error": ...} when the import raises).
"""
import argparse
import datetime as dt
import importlib.util
import json
import logging
import sys
import types

CROPSTER_PY = "/home/user/artisan/src/artisanlib/cropster.py"

ETYPES = ["Air", "Drum", "Damper", "Burner"]
FLAVOR_LABELS = ["Acidity", "Aftertaste", "Clean Cup", "Head", "Fragrance", "Sweetness", "Aroma", "Balance", "Body"]


def event_value(v):
    return v / 10.0


# ---- Qt stubs ---------------------------------------------------------------
class _ISODate:
    pass


ISO_DATE = _ISODate()


class QDate:
    def __init__(self, d):
        self.d = d

    def toString(self, fmt=None):
        if fmt is ISO_DATE:
            return self.d.isoformat()
        return f"{self.d:%a} {self.d:%b} {self.d.day} {self.d.year}"


class QTime:
    def __init__(self, t):
        self.t = t

    def toString(self, fmt=None):
        return f"{self.t.hour:02d}:{self.t.minute:02d}:{self.t.second:02d}"


class QDateTime:
    """Local-time QDateTime; invalid (e.g. year 0) instead of raising, like Qt."""

    def __init__(self, y, mo, d, h=0, mi=0, s=0):
        try:
            self.dt = dt.datetime(y, mo, d, h, mi, s)
        except ValueError:
            self.dt = None

    def isValid(self):
        return self.dt is not None

    def date(self):
        return QDate(self.dt.date())

    def time(self):
        return QTime(self.dt.time())

    def toSecsSinceEpoch(self):
        return int(self.dt.timestamp())


class Qt:
    DateFormat = types.SimpleNamespace(ISODate=ISO_DATE)


def install_stubs():
    qtcore = types.ModuleType("PyQt6.QtCore")
    qtcore.QDateTime = QDateTime
    qtcore.Qt = Qt
    pyqt6 = types.ModuleType("PyQt6")
    pyqt6.QtCore = qtcore
    sys.modules["PyQt6"] = pyqt6
    sys.modules["PyQt6.QtCore"] = qtcore

    util = types.ModuleType("artisanlib.util")
    util.encodeLocal = encode_local
    util.encodeLocalStrict = encode_local_strict
    atypes = types.ModuleType("artisanlib.atypes")
    atypes.ProfileData = dict
    pkg = types.ModuleType("artisanlib")
    pkg.util = util
    pkg.atypes = atypes
    sys.modules["artisanlib"] = pkg
    sys.modules["artisanlib.util"] = util
    sys.modules["artisanlib.atypes"] = atypes


# copies of artisanlib/util.py encodeLocal / encodeLocalStrict (pure functions)
import codecs  # noqa: E402


def encode_local(x):
    if x is not None:
        try:
            return codecs.unicode_escape_encode(str(x))[0].decode("utf8")
        except Exception:
            return None
    return None


def encode_local_strict(x, default=""):
    if x is None:
        return default
    try:
        return codecs.unicode_escape_encode(str(x))[0].decode("utf8")
    except Exception:
        return default


# ---- fake xlrd book --------------------------------------------------------
class FakeCell:
    __slots__ = ("ctype", "value")

    def __init__(self, ctype, value):
        self.ctype = ctype
        self.value = value


EMPTY_CELL_CTYPE = 0
TEXT, NUMBER, DATE, BOOLEAN, ERROR = 1, 2, 3, 4, 5


def to_cell(c):
    if c is None:
        return FakeCell(EMPTY_CELL_CTYPE, "")
    kind, val = c[0], c[1]
    if kind == "s":
        return FakeCell(TEXT, val)
    if kind == "n":
        return FakeCell(NUMBER, float(val))
    if kind == "d":
        return FakeCell(DATE, float(val))
    if kind == "b":
        return FakeCell(BOOLEAN, 1 if val else 0)
    if kind == "e":
        return FakeCell(ERROR, int(val))
    raise ValueError(kind)


class FakeSheet:
    def __init__(self, name, rows):
        self.name = name
        self._rows = [[to_cell(c) for c in r] for r in rows]
        self.nrows = len(self._rows)
        self.ncols = max((len(r) for r in self._rows), default=0)
        for r in self._rows:  # xlrd pads rows to ncols (ragged_rows=False)
            r.extend(FakeCell(EMPTY_CELL_CTYPE, "") for _ in range(self.ncols - len(r)))

    def row(self, rowx):
        if not 0 <= rowx < self.nrows:
            raise IndexError(rowx)
        return list(self._rows[rowx])

    def col(self, colx):
        if self.nrows == 0:
            return []
        if not 0 <= colx < self.ncols:
            raise IndexError(colx)
        return [self._rows[r][colx] for r in range(self.nrows)]

    def cell(self, rowx, colx):
        if not (0 <= rowx < self.nrows and 0 <= colx < self.ncols):
            raise IndexError((rowx, colx))
        return self._rows[rowx][colx]


class FakeBook:
    def __init__(self, spec):
        self.datemode = spec.get("datemode", 0)
        self._sheets = [FakeSheet(s["name"], s["rows"]) for s in spec["sheets"]]

    def sheet_names(self):
        return [s.name for s in self._sheets]

    def sheet_by_index(self, i):
        if not 0 <= i < len(self._sheets):
            raise IndexError(i)
        return self._sheets[i]


# ---- running the original importer -----------------------------------------
def load_cropster():
    install_stubs()
    spec = importlib.util.spec_from_file_location("cropster_original", CROPSTER_PY)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def run(args):
    import xlrd

    mod = load_cropster()
    real_open = xlrd.open_workbook  # always set explicitly: a fake book must not leak into later runs
    if args.spec:
        spec = json.load(open(args.spec, encoding="utf-8"))
        book = FakeBook(spec)
        xlrd.open_workbook = lambda _file: book
        path = args.spec
    else:
        xlrd.open_workbook = real_open
        path = args.xls
    try:
        res = mod.extractProfileCropsterXLS(path, ETYPES, ETYPES, FLAVOR_LABELS, event_value)
        return json.loads(json.dumps(res, ensure_ascii=False, default=repr))
    except Exception as e:  # the Python caller would show or log this
        return {"error": f"{type(e).__name__}: {e}"}
    finally:
        xlrd.open_workbook = real_open


def main():
    logging.basicConfig(level=logging.CRITICAL)
    p = argparse.ArgumentParser()
    g = p.add_mutually_exclusive_group(required=True)
    g.add_argument("--xls")
    g.add_argument("--spec")
    p.add_argument("--out")
    a = p.parse_args()
    result = run(a)
    text = json.dumps(result, ensure_ascii=False, indent=1, sort_keys=False)
    if a.out:
        open(a.out, "w", encoding="utf-8").write(text + "\n")
    else:
        print(text)


if __name__ == "__main__":
    main()
