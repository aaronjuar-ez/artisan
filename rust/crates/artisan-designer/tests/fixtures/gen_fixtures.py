"""Generates reference fixtures for artisan-designer from SciPy.

Run from the crate directory:  python3 tests/fixtures/gen_fixtures.py
Writes tests/fixtures/scipy_reference.json. Requires numpy and scipy (tested with
scipy 1.18.1). The reference is what the Python designer computes:
UnivariateSpline(x, y, k=k) with its default s (= len(x)) and splrep(x, y, k, s).
"""
import json
import os

import numpy as np
from scipy.interpolate import UnivariateSpline, splrep, splev, splder

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "scipy_reference.json")


def univariate_case(x, y, k):
    u = UnivariateSpline(x, y, k=k)
    n = int(u._data[7])
    t = np.asarray(u._data[8])[:n].tolist()
    c = np.asarray(u._data[9])[: n - k - 1].tolist()
    grid = np.linspace(x[0], x[-1], 37).tolist()
    ext = np.linspace(x[0] - 5.0, x[-1] + 5.0, 9).tolist()  # extrapolation
    d = u.derivative()
    return {
        "kind": "univariate",
        "x": x.tolist(),
        "y": y.tolist(),
        "k": k,
        "ier": int(u._data[-1]),
        "n": n,
        "t": t,
        "c": c,
        "fp": float(u.get_residual()),
        "grid": grid + ext,
        "values": u(np.array(grid + ext)).tolist(),
        "deriv": d(np.array(grid + ext)).tolist(),
    }


def splrep_case(x, y, k, s):
    tck = splrep(x, y, k=k, s=s)
    t, c, kk = tck
    grid = np.linspace(x[0], x[-1], 29).tolist()
    return {
        "kind": "splrep",
        "x": x.tolist(),
        "y": y.tolist(),
        "k": k,
        "s": float(s),
        "t": np.asarray(t).tolist(),
        "c": np.asarray(c)[: len(t) - k - 1].tolist(),
        "grid": grid,
        "values": splev(np.array(grid), tck).tolist(),
    }


def designer_case(times, temp, k):
    """The designer evaluates a spline on arange(t0, tend, step) and its derivative * 60."""
    u = UnivariateSpline(times, temp, k=k)
    grid = np.arange(times[0], times[-1], 2).astype(float).tolist()
    return {
        "kind": "designer",
        "timex": times.tolist(),
        "temp": temp.tolist(),
        "k": k,
        "grid": grid,
        "values": u(np.array(grid)).tolist(),
        "ror": (u.derivative()(np.array(grid)) * 60).tolist(),
    }


def main():
    cases = []
    rng = np.random.default_rng(20261202)
    # random data sets over a range of sizes, degrees and noise levels
    for i in range(160):
        m = int(rng.integers(4, 90))
        k = int(rng.integers(1, 6))
        if m <= k + 1:
            continue
        x = np.sort(rng.uniform(0.0, 900.0, m))
        if i % 3 == 0:
            x = np.linspace(0.0, 900.0, m) + rng.uniform(-3, 3, m)
            x = np.sort(x)
        base = 20.0 + 150.0 * np.sin(x / (120.0 + 40 * (i % 5)))
        y = base + rng.normal(0.0, [0.1, 2.0, 15.0][i % 3], m)
        cases.append(univariate_case(x, y, k))
    # designer-shaped control points: a few points, time gaps of 20 s or more
    for i in range(60):
        m = int(rng.integers(5, 14))
        k = int(rng.integers(1, 6))
        if m <= k:
            continue
        times = np.cumsum(rng.uniform(20.0, 120.0, m))
        times = times - times[0]
        temp = np.clip(np.cumsum(rng.normal(0, 25.0, m)) + 200.0, 90.0, 260.0)
        cases.append(designer_case(times, temp, k))
    # splrep with the s values used by fit_spline_to_profile and some extras
    spl = []
    for i in range(30):
        m = int(rng.integers(6, 60))
        k = int(rng.integers(1, 6))
        if m <= k:
            continue
        x = np.sort(rng.uniform(0.0, 1000.0, m))
        y = np.cumsum(rng.normal(0, 1.0, m)) * 0.3 + np.sin(x / 80.0) * 10.0
        for s in (0.5 * m, 0.01 * m, 2.0 * m):
            spl.append(splrep_case(x, y, k, s))
    out = {"univariate": cases, "splrep": spl}
    with open(OUT, "w") as f:
        json.dump(out, f)
    print("wrote", OUT, len(cases), "univariate/designer cases,", len(spl), "splrep cases")


if __name__ == "__main__":
    main()
