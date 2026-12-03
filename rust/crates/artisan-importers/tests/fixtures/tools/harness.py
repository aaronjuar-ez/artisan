#!/usr/bin/env python3
"""Runs the ORIGINAL artisanlib Stronghold and ROEST extractors outside Artisan.

  harness.py stronghold FILE.xlsx
  harness.py roest FILE.csv

The extractors are executed unmodified, with the same mock arguments as
src/test/sanity/test_import.py. Only PyQt6 is stubbed when it cannot be imported
(for example when libEGL is missing); matplotlib, numpy and openpyxl are real.

Prints {"keys": [...], "values": {...}} with the keys in the order Python inserted
them, or {"error": "..."} when the extractor raises. make_fixtures.py writes these
next to each input as <stem>.python.json.
"""
import argparse
import json
import os
import sys
import types
from pathlib import Path

HERE = Path(__file__).resolve().parent
# rust/crates/artisan-importers/tests/fixtures/tools -> repository root -> src
SRC = Path(os.environ.get("ARTISAN_SRC", HERE.parents[5] / "src"))

# the mocks of src/test/sanity/test_import.py
ETYPESDEFAULT = ['Air', 'Drum', 'Damper', 'Burner', '--']
ALT_ETYPESDEFAULT = ['Fan', 'Drum', 'Cooling', 'Heater', '--']
ARTISAN_FLAVOR_DEFAULT_LABELS = ['Acidity', 'Aftertaste', 'Clean Cup', 'Head', 'Fragrance', 'Sweetness', 'Aroma', 'Balance', 'Body']


def event_external_to_internal(v):
    if v == 0:
        return 0.
    if v >= 1:
        return v / 10. + 1.
    return v / 10. - 1.


def install_qt_stub():
    try:
        import PyQt6.QtGui  # noqa: F401
        return
    except ImportError:
        pass

    class _Any(type):
        def __or__(cls, other):
            return cls

        def __ror__(cls, other):
            return cls

        def __getattr__(cls, name):
            return cls

        def __call__(cls, *args, **kwargs):
            return cls

        def __iter__(cls):
            return iter(())

    def _module(name):
        mod = types.ModuleType(name)
        mod.__getattr__ = lambda attr: _Any(attr, (object,), {})  # type: ignore[attr-defined]
        return mod

    pyqt6 = types.ModuleType('PyQt6')
    sys.modules['PyQt6'] = pyqt6
    for sub in ('QtCore', 'QtGui', 'QtWidgets'):
        mod = _module(f'PyQt6.{sub}')
        sys.modules[f'PyQt6.{sub}'] = mod
        setattr(pyqt6, sub, mod)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('kind', choices=['stronghold', 'roest'])
    parser.add_argument('file')
    args = parser.parse_args()

    sys.path.insert(0, str(SRC))
    install_qt_stub()
    if args.kind == 'stronghold':
        from artisanlib.stronghold import extractProfileStrongholdXLSX as extract
    else:
        from artisanlib.roest import extractProfileRoestCSV as extract

    try:
        profile = extract(args.file, ETYPESDEFAULT, ALT_ETYPESDEFAULT, ARTISAN_FLAVOR_DEFAULT_LABELS,
                          event_external_to_internal)
        out = {'keys': list(profile.keys()), 'values': profile}
    except Exception as e:  # pylint: disable=broad-except
        out = {'error': f'{type(e).__name__}: {e}'}
    print(json.dumps(out, default=repr, ensure_ascii=False))


if __name__ == '__main__':
    main()
