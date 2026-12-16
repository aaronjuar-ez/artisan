// Precomputed, drawable state for RoastChartView and RoastSparkline.
// Built once per (analysis, options) in the view's init; SwiftUI `body` only reads it.
import Foundation
import SwiftUI
import ArtisanCore
import ArtisanDesign

struct ChartPoint: Identifiable, Hashable {
    /// Unique within one model (used only for ForEach identity).
    let id: Int
    /// Seconds, same base as `RoastSeries.timeS`.
    let t: Double
    /// Value in chart space: temperature for ET/BT, mapped temperature for RoR.
    let v: Double
}

/// One unbroken run of valid samples. Separate segments never connect across NaN gaps.
struct ChartSegment: Identifiable {
    let id: String
    let points: [ChartPoint]
}

struct ChartCurve: Identifiable {
    let id: String
    /// Inline end label: "ET", "BT", "ΔET", "ΔBT".
    let label: String
    let color: Color
    let lineWidth: CGFloat
    let segments: [ChartSegment]
}

struct ChartEventMark: Identifiable {
    let id: String
    let t: Double
    /// Vertical position of the label (chart space).
    let y: Double
    let text: String
}

struct ChartEndLabel: Identifiable {
    let id: String
    let t: Double
    let y: Double
    let text: String
    let color: Color
}

struct ChartCursorDot: Identifiable {
    let id: String
    let t: Double
    let v: Double
    let color: Color
}

/// Linear map between the temperature domain (chart y space) and RoR values.
/// RoR r maps to t = tLo + (r - rLo) / (rHi - rLo) * (tHi - tLo), and back.
struct RoRMapping {
    let temperature: ClosedRange<Double>
    let ror: ClosedRange<Double>

    func toTemperature(_ r: Double) -> Double {
        let rSpan = ror.upperBound - ror.lowerBound
        let tSpan = temperature.upperBound - temperature.lowerBound
        return temperature.lowerBound + (r - ror.lowerBound) / rSpan * tSpan
    }

    func toRoR(_ t: Double) -> Double {
        let rSpan = ror.upperBound - ror.lowerBound
        let tSpan = temperature.upperBound - temperature.lowerBound
        return ror.lowerBound + (t - temperature.lowerBound) / tSpan * rSpan
    }
}

struct RoastChartModel {
    /// Points kept per curve after downsampling (approximate).
    static let pointBudget = 600

    let unit: TempUnit
    /// True when the analysis has no samples at all.
    let isEmpty: Bool
    let xDomain: ClosedRange<Double>
    /// Temperature domain. RoR curves are drawn in this same space.
    let yDomain: ClosedRange<Double>
    let rorDomain: ClosedRange<Double>
    let mapping: RoRMapping
    /// Major x tick spacing in seconds: 60 up to 10 min, 120 up to 30 min, else 300.
    let xTickStep: Double
    /// Trailing axis positions (chart y space) for RoR ticks; empty when RoR is hidden.
    let rorAxisPositions: [Double]
    let rorDecimals: Int
    /// Baseline y for event labels and the cursor readout (near the top of the plot).
    let labelBaseY: Double
    let curves: [ChartCurve]
    let events: [ChartEventMark]
    let endLabels: [ChartEndLabel]
    let summary: String

    init(analysis: RoastAnalysis, options: RoastChartOptions, compact: Bool = false) {
        let s = analysis.series
        let n = [s.timeS.count, s.et.count, s.bt.count, s.rorEt.count, s.rorBt.count].min() ?? 0
        let t = Array(s.timeS.prefix(n))
        let et = Array(s.et.prefix(n))
        let bt = Array(s.bt.prefix(n))
        let rorEt = Array(s.rorEt.prefix(n))
        let rorBt = Array(s.rorBt.prefix(n))

        let unit = analysis.unit
        let isC = unit == .celsius
        // RoR is deg/min: a 1 deg C/min change is 1.8 deg F/min.
        let k: Double = isC ? 1 : 1.8

        let finiteT = t.filter { $0.isFinite }
        let firstT = finiteT.min() ?? 0
        let lastT = finiteT.max() ?? 0

        // Event selection. DRY END and FC START are phase boundaries: shown with either flag.
        let shownEvents = analysis.events
            .filter { ev in
                guard ev.timeS.isFinite else { return false }
                switch ev.kind {
                case .dryEnd, .fcStart: return options.showEvents || options.showPhases
                default: return options.showEvents
                }
            }
            .sorted { $0.timeS < $1.timeS }
        let hasEvents = !shownEvents.isEmpty

        // X domain: at least [min(0, first), max(last, minimumDuration)].
        let xLo = min(0, firstT)
        var xHi = max(lastT, options.minimumDuration ?? lastT)
        if xHi - xLo < 60 { xHi = xLo + 60 }
        let xSpan = xHi - xLo
        let xPad = compact ? 0 : 0.08 * xSpan
        xDomain = xLo...(xHi + xPad)
        xTickStep = xSpan <= 600 ? 60 : (xSpan <= 1800 ? 120 : 300)

        // Temperature domain.
        var tValues: [Double] = []
        if options.showET { tValues += et }
        if options.showBT { tValues += bt }
        let tRange: ClosedRange<Double>
        if let r = options.temperatureRange {
            tRange = r
        } else if let fit = Self.finiteRange(tValues) {
            let fitSpan = fit.upperBound - fit.lowerBound
            let pad = max(fitSpan * 0.08, 2)
            var hi = fit.upperBound + pad
            if hasEvents && !compact {
                // Headroom above the data for event labels.
                hi += 0.2 * (fitSpan + 2 * pad)
            }
            tRange = Self.range(fit.lowerBound - pad, hi, minSpan: 10)
        } else {
            tRange = isC ? 0...250 : 32...482
        }
        yDomain = tRange
        let tSpan = tRange.upperBound - tRange.lowerBound
        labelBaseY = tRange.upperBound - 0.04 * tSpan

        // RoR domain, clamped to [-5, 40] deg C/min (scaled for F).
        var rorValues: [Double] = []
        if options.showRoR && options.showET { rorValues += rorEt }
        if options.showRoR && options.showBT { rorValues += rorBt }
        let rorRange: ClosedRange<Double>
        if let r = options.rorRange {
            rorRange = r
        } else if let fit = Self.finiteRange(rorValues) {
            let pad = max((fit.upperBound - fit.lowerBound) * 0.1, k)
            let lo = max(fit.lowerBound - pad, -5 * k)
            let hi = max(min(fit.upperBound + pad, 40 * k), lo + 10 * k)
            rorRange = lo...hi
        } else {
            rorRange = 0...(20 * k)
        }
        rorDomain = rorRange
        let mapping = RoRMapping(temperature: tRange, ror: rorRange)
        self.mapping = mapping

        // RoR tick positions: nice steps in RoR units.
        let rSpan = rorRange.upperBound - rorRange.lowerBound
        let candidates = [0.5, 1, 2, 5, 10].map { $0 * k }
        let stepR = candidates.first { rSpan / $0 <= 6 } ?? candidates[candidates.count - 1]
        var rorTicks: [Double] = []
        var rv = (rorRange.lowerBound / stepR).rounded(.up) * stepR
        while rv <= rorRange.upperBound + 1e-9 && rorTicks.count < 12 {
            rorTicks.append(rv)
            rv += stepR
        }
        rorDecimals = stepR < 1 ? 1 : 0
        rorAxisPositions = options.showRoR ? rorTicks.map { mapping.toTemperature($0) } : []

        // Curves (downsampled, split at NaN gaps).
        var nextID = 0
        let lw: CGFloat = compact ? 1 : 1.5
        let rlw: CGFloat = 1
        var curves: [ChartCurve] = []
        if options.showET {
            curves.append(ChartCurve(id: "ET", label: "ET", color: ArtisanColor.et, lineWidth: lw,
                                     segments: Self.segments(prefix: "ET", t: t, v: et, nextID: &nextID, transform: { $0 })))
        }
        if options.showBT {
            curves.append(ChartCurve(id: "BT", label: "BT", color: ArtisanColor.bt, lineWidth: lw,
                                     segments: Self.segments(prefix: "BT", t: t, v: bt, nextID: &nextID, transform: { $0 })))
        }
        if options.showRoR && options.showET {
            curves.append(ChartCurve(id: "dET", label: "ΔET", color: ArtisanColor.etRoR, lineWidth: rlw,
                                     segments: Self.segments(prefix: "dET", t: t, v: rorEt, nextID: &nextID,
                                                             transform: { mapping.toTemperature($0) })))
        }
        if options.showRoR && options.showBT {
            curves.append(ChartCurve(id: "dBT", label: "ΔBT", color: ArtisanColor.btRoR, lineWidth: rlw,
                                     segments: Self.segments(prefix: "dBT", t: t, v: rorBt, nextID: &nextID,
                                                             transform: { mapping.toTemperature($0) })))
        }
        self.curves = curves

        // Inline end labels at each curve's last drawn point, staggered vertically.
        var ends: [(ChartCurve, ChartPoint)] = []
        for c in curves {
            if let p = c.segments.last?.points.last { ends.append((c, p)) }
        }
        let endYs = Self.staggered(ends.map { $0.1.v }, minGap: 0.075 * tSpan)
        var endLabels: [ChartEndLabel] = []
        if !compact {
            for i in ends.indices {
                endLabels.append(ChartEndLabel(id: ends[i].0.id, t: ends[i].1.t, y: endYs[i],
                                               text: ends[i].0.label, color: ends[i].0.color))
            }
        }
        self.endLabels = endLabels

        // Event markers. Labels close in time are staggered over three levels.
        let xSpanForEvents = xHi - xLo
        var events: [ChartEventMark] = []
        var prevT = -Double.infinity
        var prevLevel = -1
        for (i, ev) in shownEvents.enumerated() {
            let level = (ev.timeS - prevT) < 0.18 * xSpanForEvents ? (prevLevel + 1) % 3 : 0
            prevT = ev.timeS
            prevLevel = level
            events.append(ChartEventMark(id: "\(ev.kind)-\(i)", t: ev.timeS,
                                         y: labelBaseY - Double(level) * 0.07 * tSpan,
                                         text: ev.label.uppercased()))
        }
        self.events = compact ? [] : events

        // Summary for VoiceOver.
        if n == 0 || finiteT.isEmpty {
            isEmpty = true
            summary = "No roast data"
        } else {
            isEmpty = false
            var parts: [String] = []
            if let f = Self.firstLast(bt), options.showBT {
                parts.append("BT from \(Format.temperature(f.0)) to \(Format.temperature(f.1))")
            }
            if let f = Self.firstLast(et), options.showET {
                parts.append("ET from \(Format.temperature(f.0)) to \(Format.temperature(f.1))")
            }
            let duration = Self.timeLabel(lastT - firstT)
            if parts.isEmpty {
                summary = "Roast curve, no temperature data over \(duration)"
            } else {
                summary = "Roast curve, " + parts.joined(separator: " and ")
                    + " \(unit.symbol) over \(duration)"
            }
        }
        self.unit = unit
    }

    /// RoR value at a trailing-axis position (chart y space), formatted for the axis.
    func rorLabel(atTemperature t: Double) -> String {
        String(format: "%.\(rorDecimals)f", mapping.toRoR(t))
    }

    /// "m:ss" with a leading minus for times before CHARGE.
    static func timeLabel(_ seconds: Double) -> String {
        seconds < 0 ? "-" + Format.duration(-seconds) : Format.duration(seconds)
    }

    // MARK: - Helpers

    private static func finiteRange(_ values: [Double]) -> ClosedRange<Double>? {
        var lo = Double.infinity
        var hi = -Double.infinity
        for v in values where v.isFinite {
            lo = min(lo, v)
            hi = max(hi, v)
        }
        return lo <= hi ? lo...hi : nil
    }

    private static func firstLast(_ values: [Double]) -> (Double, Double)? {
        guard let f = values.first(where: { $0.isFinite }),
              let l = values.last(where: { $0.isFinite }) else { return nil }
        return (f, l)
    }

    /// Range of at least `minSpan`, centred on the input when widened.
    private static func range(_ lo: Double, _ hi: Double, minSpan: Double) -> ClosedRange<Double> {
        guard lo.isFinite, hi.isFinite else { return 0...minSpan }
        if hi - lo >= minSpan { return lo...hi }
        let mid = (lo + hi) / 2
        return (mid - minSpan / 2)...(mid + minSpan / 2)
    }

    /// Pushes values down so that neighbours are at least `minGap` apart (highest first).
    /// Returns results in the input order.
    private static func staggered(_ ys: [Double], minGap: Double) -> [Double] {
        var out = ys
        let order = ys.indices.sorted { ys[$0] > ys[$1] }
        var prev = Double.infinity
        for i in order {
            let y = min(ys[i], prev - minGap)
            out[i] = y
            prev = y
        }
        return out
    }

    /// Splits into runs of valid samples, downsamples each run so the total stays near
    /// `pointBudget`, and maps values with `transform`.
    private static func segments(prefix: String, t: [Double], v: [Double], nextID: inout Int,
                                 transform: (Double) -> Double) -> [ChartSegment] {
        var runs: [[(Double, Double)]] = []
        var current: [(Double, Double)] = []
        for i in t.indices {
            let x = t[i]
            let y = v[i]
            if x.isFinite && y.isFinite {
                current.append((x, y))
            } else if !current.isEmpty {
                runs.append(current)
                current = []
            }
        }
        if !current.isEmpty { runs.append(current) }
        let total = runs.reduce(0) { $0 + $1.count }
        guard total > 0 else { return [] }

        var result: [ChartSegment] = []
        for (index, run) in runs.enumerated() {
            let share = Int((Double(pointBudget) * Double(run.count) / Double(total)).rounded())
            let target = max(share, 3)
            let reduced = run.count > target ? lttb(run, target: target) : run
            var points: [ChartPoint] = []
            points.reserveCapacity(reduced.count)
            for p in reduced {
                nextID += 1
                points.append(ChartPoint(id: nextID, t: p.0, v: transform(p.1)))
            }
            result.append(ChartSegment(id: "\(prefix)-\(index)", points: points))
        }
        return result
    }

    /// Largest-triangle-three-buckets downsampling. Keeps first and last points.
    private static func lttb(_ data: [(Double, Double)], target: Int) -> [(Double, Double)] {
        let n = data.count
        guard target >= 3, n > target else { return data }
        var sampled: [(Double, Double)] = [data[0]]
        sampled.reserveCapacity(target)
        let bucket = Double(n - 2) / Double(target - 2)
        var a = 0
        for i in 0..<(target - 2) {
            // Average of the next bucket: third vertex of each triangle.
            let aStart = min(Int(Double(i + 1) * bucket) + 1, n - 1)
            let aEnd = max(min(Int(Double(i + 2) * bucket) + 1, n), aStart + 1)
            var avgX = 0.0
            var avgY = 0.0
            for j in aStart..<aEnd {
                avgX += data[j].0
                avgY += data[j].1
            }
            avgX /= Double(aEnd - aStart)
            avgY /= Double(aEnd - aStart)

            let rStart = Int(Double(i) * bucket) + 1
            let rEnd = min(Int(Double(i + 1) * bucket) + 1, n)
            let (ax, ay) = data[a]
            var maxArea = -1.0
            var next = min(rStart, n - 1)
            var j = rStart
            while j < rEnd {
                let area = abs((ax - avgX) * (data[j].1 - ay) - (ax - data[j].0) * (avgY - ay))
                if area > maxArea {
                    maxArea = area
                    next = j
                }
                j += 1
            }
            sampled.append(data[next])
            a = next
        }
        sampled.append(data[n - 1])
        return sampled
    }
}
