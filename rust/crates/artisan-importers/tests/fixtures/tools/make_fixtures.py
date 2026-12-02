#!/usr/bin/env python3
"""Writes the Stronghold and ROEST fixtures and their Python reference outputs.

  make_fixtures.py            (run from any directory; needs openpyxl and numpy)

1. Writes the synthetic edge-case inputs under ../stronghold/edge and ../roest/edge.
2. Runs harness.py on every input (the samples in ../stronghold and ../roest too) and
   writes <stem>.python.json next to it. Samples keep their Artisan reference
   <stem>.expected.json, which is not touched here.
"""
import datetime as dt
import json
import subprocess
import sys
from pathlib import Path

import openpyxl

FIXTURES = Path(__file__).resolve().parent.parent
HARNESS = Path(__file__).resolve().parent / 'harness.py'
STRONGHOLD = FIXTURES / 'stronghold'
ROEST = FIXTURES / 'roest'


def write_stronghold_inputs():
    edge = STRONGHOLD / 'edge'
    edge.mkdir(parents=True, exist_ok=True)

    # S2 layout (10 columns): Time, ET, BT, IT, "", "", Air, Halogen, DrumSpeed, Note
    s2_header = ['Time', 'Internal', 'Bean Surface', 'Hot Air Temp', 'RoR', 'BS RoR', 'Hot Air', 'Halogen',
                 'Bean Agitation', 'Note']
    s2_rows = [
        ['00:00', 150, 60, 200, None, None, -1, 5, 7, None],          # first Air -1: no event
        ['0h30', 151, 61, 201, None, None, 2, 5, 7, None],            # hh h mm form
        ['-00:05', 152, 62, 202, None, None, 2, 5, 7, None],          # negative time
        [1.5, 153, 63, 203, None, None, 3, 5, 7, None],               # numeric Time: row skipped
        [dt.time(0, 1, 0), 154, 64, 204, None, None, 3, 5, 7, None],  # time-formatted Time: skipped
        [None, 155, 65, 205, None, None, 3, 5, 7, None],              # empty Time: skipped
        ['00:10', 160.5, 70, 210, None, None, 3.0, True, 7, '1st'],   # bool control value
        ['00:20', None, 80, 215, None, None, 3.0, 5, 8, None],        # empty ET kept as None
        ['00:30', 170, 90, '220', None, None, '12.5', 5, 8, '1st'],   # text numbers
        ['00:40', 171, 91, 221, None, None, 3.0, 0, 9, None],
    ]
    write_xlsx(edge / 's2_time_variants.xlsx', s2_header, s2_rows)

    # S7 Pro layout (9 columns) with an empty IT cell: Python's float() raises
    s7_header = ['Time', 'Internal', 'Tower Drum', 'Hot Air Temp', 'RoR', 'Hot Air', 'Halogen', 'Bean Agitation', 'Note']
    write_xlsx(edge / 's7_blank_it.xlsx', s7_header, [
        ['00:00', 150, 60, 200, None, 5, 5, 7, None],
        ['00:10', 151, 61, None, None, 5, 5, 7, None],
    ])

    # S7 Pro header only: no data rows
    write_xlsx(edge / 's7_header_only.xlsx', s7_header, [])

    # S8X/S9X layout (13 columns): the size stays Python's int 0
    s8_header = ['Time', 'Internal', 'Bean Surface', 'Drum Surface', 'Hot Air Temp.', 'RoR', 'B.S RoR', 'Hot Air',
                 'Halogen', 'Drum Heater', 'Bean Agitation', 'Blower', 'Note']
    write_xlsx(edge / 's8_size_zero.xlsx', s8_header, [
        ['00:00', 150, 60, 200, 210, None, None, 5, 5, 0.5, 7, 4.0, None],
        ['00:10', 151, 61, 201, 211, None, None, 5, 6, 0.5, 8, 4, '1st'],
        ['00:20', 152, 62, 202, 212, None, None, 5, 6, 0.0, 8, 4, None],
    ])

    # 11 columns is no machine: Python writes only roastertype and roasterheating
    write_xlsx(edge / 'unknown_width.xlsx', [f'c{i}' for i in range(11)], [list(range(11))])


def write_xlsx(path, header, rows):
    book = openpyxl.Workbook()
    sheet = book.worksheets[0]
    sheet.append(header)
    for row in rows:
        sheet.append(row)
    book.save(path)


FLIPS_HEADER = ('Time,Event,Fan (%),RPM (RPM),Power (%),Bean temp (°C),Air temp (°C),Bean RoR (°C/min),'
                'Cracks (),Total cracks (13) (),Target (°C),Drum temp (°C),Inlet temp (°C),Exhaust Temp (°C)')
# fan goes 45, 50, 45 (a flip back); RPM goes 55, 60, 55 (a flip back); power goes 48, 50, 48
FLIPS_ROWS = [
    '0,Charge,45,55,48,187.11,190.76,0,0,0,190.6,137.68,209.68,181.19',
    '1000,N/A,50,55,48,187.12,190.72,0,0,0,188.09,137.62,209.62,181.19',
    '2000,Yellowing,45,55,50,187.05,188.04,0,0,0,185.65,137.75,209.34,180.77',
    '3000,N/A,45,60,48,186.31,185.01,0,0,0,183.25,137.81,208.06,179.75',
    '4000,N/A,45,55,48,184.31,181.58,0,0,0,180.9,137.5,205.68,178.26',
    '5000,Firstcrack,45,55,48,181.15,177.81,0,1,1,178.58,137,201.12,176.39',
    '6000,N/A,40,55,40,177.24,175.0,0,1,1,176.0,136,200.0,175.0',
    '7000,N/A,40,55,40,176.0,174.0,0,1,2,175.0,135,199,174.0',
    '8000,N/A,40,55,48,175.0,173.0,0,1,2,174.0,135,198,173.0',
]


def write_roest_text(path, text, bom=False):
    data = text.encode('utf-8')
    path.write_bytes((b'\xef\xbb\xbf' if bom else b'') + data)


def write_roest_inputs():
    edge = ROEST / 'edge'
    edge.mkdir(parents=True, exist_ok=True)
    flips = FLIPS_HEADER + '\n' + '\n'.join(FLIPS_ROWS) + '\n'

    write_roest_text(edge / 'Flips - Batch 42.csv', flips)
    write_roest_text(edge / 'flips.csv', flips)  # no "<name> - Batch <n>" pattern: no title

    # the Drum temp column removed: Python appends its -1 values to the inlet list
    cols = FLIPS_HEADER.split(',')
    drop = cols.index('Drum temp (°C)')
    no_drum = [','.join(c for i, c in enumerate(r.split(',')) if i != drop) for r in [FLIPS_HEADER] + FLIPS_ROWS]
    write_roest_text(edge / 'No Drum - Batch 6.csv', '\n'.join(no_drum) + '\n')

    # BOM, a non-numeric Time (the row index is used) and an empty Time
    bom_rows = FLIPS_ROWS[:2] + ['abc,N/A,45,55,48,187.05,188.04,0,0,0,185.65,137.75,209.34,180.77',
                                 ',N/A,45,55,48,186.31,185.01,0,0,0,183.25,137.81,208.06,179.75'] + FLIPS_ROWS[4:]
    write_roest_text(edge / 'Bom - Batch 9.csv', FLIPS_HEADER + '\n' + '\n'.join(bom_rows) + '\n', bom=True)

    write_roest_text(edge / 'Empty - Batch 5.csv', FLIPS_HEADER + '\n')  # header only
    # a non-numeric value in an unguarded column fails the whole import
    write_roest_text(edge / 'Bad - Batch 3.csv', flips.replace('187.12,190.72', '187.12,x'))
    # no Event column: KeyError in Python
    no_event = [','.join(c for i, c in enumerate(r.split(',')) if i != 1) for r in [FLIPS_HEADER] + FLIPS_ROWS]
    write_roest_text(edge / 'NoEvent - Batch 4.csv', '\n'.join(no_event) + '\n')
    # a row one field short: zip(strict=True) fails
    write_roest_text(edge / 'Short - Batch 7.csv', flips.replace('1000,N/A,50,55,48,187.12,190.72,0,0,0,188.09,137.62,209.62,181.19',
                                                          '1000,N/A,50,55,48'))


def run_harness(kind, path):
    proc = subprocess.run([sys.executable, '-I', str(HARNESS), kind, str(path)], capture_output=True, text=True,
                          check=False)
    if proc.returncode != 0:
        raise SystemExit(f'harness failed for {path}:\n{proc.stderr}')
    out = json.loads(proc.stdout)
    path.with_name(path.stem + '.python.json').write_text(json.dumps(out, ensure_ascii=False, indent=1) + '\n',
                                                          encoding='utf-8')
    return out


def main():
    write_stronghold_inputs()
    write_roest_inputs()
    for kind, folder, exts in [('stronghold', STRONGHOLD, ('.xlsx',)), ('roest', ROEST, ('.csv',))]:
        inputs = sorted(p for p in folder.rglob('*') if p.is_file() and p.suffix in exts)
        for path in inputs:
            out = run_harness(kind, path)
            status = out.get('error', 'ok')
            print(f'{path.relative_to(FIXTURES)}: {status}')


if __name__ == '__main__':
    main()
