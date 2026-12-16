"""Reference for the designer pipeline on a real roast (src/test/data/profile1.alog).

Mirrors canvas.py: fit_spline_to_profile(num_nodes=10) -> timeindexupdate ->
redrawdesigner curves (arange step 2, derivative*60) -> convert_designer (arange step 1).
Run from the crate directory: python3 tests/fixtures/gen_profile_fixture.py
"""
import ast, json, os
import numpy as np
from scipy.interpolate import splrep, splev, UnivariateSpline
from bisect import bisect_right

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = os.path.join(HERE, "..", "..", "..", "..", "..", "src", "test", "data", "profile1.alog")
OUT = os.path.join(HERE, "profile1_designer.json")

with open(SRC, encoding="utf-8") as f:
    prof = ast.literal_eval(f.read())
timex = [float(v) for v in prof["timex"]]
temp1 = [float(v) for v in prof["temp1"]]
temp2 = [float(v) for v in prof["temp2"]]
timeindex = [int(v) for v in prof["timeindex"]]
mode = prof.get("mode", "C")
NUM_NODES = 10
K = 3

def timearray2index(arr, t, nearest=True):
    i = bisect_right(arr, t)
    if i:
        if nearest and i > 0 and (i == len(arr) or abs(t - arr[i]) > abs(t - arr[i - 1])):
            return i - 1
        return i
    return -1

# fit_spline_to_profile
start, end = timeindex[0], timeindex[6]
if start == -1 or end == 0:
    start, end = 0, len(timex) - 1
td = np.array(timex[start:end + 1]); t1d = np.array(temp1[start:end + 1]); t2d = np.array(temp2[start:end + 1])
s = len(td) * 0.5
tck1 = splrep(td, t1d, s=s, k=min(K, NUM_NODES - 1))
tck2 = splrep(td, t2d, s=s, k=min(K, NUM_NODES - 1))
fit_t = np.linspace(td[0], td[-1], NUM_NODES).tolist()
fit_et = splev(fit_t, tck1).tolist()
fit_bt = splev(fit_t, tck2).tolist()

# timeindexhold and timeindexupdate on the fitted times
hold = [timex[i] if 0 <= i < len(timex) else 0 for i in timeindex]
new_ti = []
for tms in hold:
    if tms:
        new_ti.append(max(0, timearray2index(fit_t, tms)))
    else:
        new_ti.append(0)

# designer curves on the fitted points
et_u = UnivariateSpline(fit_t, fit_et, k=K)
bt_u = UnivariateSpline(fit_t, fit_bt, k=K)
samp = np.arange(fit_t[0], fit_t[-1], 2).astype(float)
curves = {
    "times": samp.tolist(),
    "et": et_u(samp).tolist(),
    "bt": bt_u(samp).tolist(),
    "et_ror": (et_u.derivative()(samp) * 60).tolist(),
    "bt_ror": (bt_u.derivative()(samp) * 60).tolist(),
}

# convert_designer
tz = np.arange(fit_t[0], fit_t[-1] + 1, 1).astype(float)
conv = {
    "timex": tz.tolist(),
    "temp1": et_u(tz).tolist(),
    "temp2": bt_u(tz).tolist(),
}
maintimes = [fit_t[i] for i in new_ti]
conv["timeindex"] = [max(0, timearray2index(tz.tolist(), t)) if t else 0 for t in maintimes]

out = {
    "mode": mode,
    "fit_times": fit_t, "fit_et": fit_et, "fit_bt": fit_bt,
    "timeindex": new_ti,
    "curves": curves,
    "convert": conv,
}
with open(OUT, "w") as f:
    json.dump(out, f)
print("wrote", OUT, "points", len(samp), len(tz), new_ti)
