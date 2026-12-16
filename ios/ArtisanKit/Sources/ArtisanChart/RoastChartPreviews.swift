import Foundation
import SwiftUI
import ArtisanCore
import ArtisanDesign

/// Synthetic roast data for previews. Built with the generated memberwise initializers,
/// so previews do not need a loaded profile.
enum RoastChartPreviewData {
    /// 1 Hz samples from -60 s (before CHARGE) to `duration` s, with a short sensor dropout.
    static func analysis(duration: Int = 900, unit: TempUnit = .celsius) -> RoastAnalysis {
        let start = -60
        let count = duration - start + 1
        var times: [Double] = []
        var bt: [Double] = []
        var et: [Double] = []
        for i in 0..<count {
            let t = Double(start + i)
            let tp = max(t, 0)
            let b = 95 + 120 * (1 - exp(-tp / 380))
            times.append(t)
            bt.append(b)
            et.append(b + 25 + 10 * (1 - exp(-tp / 200)))
        }
        // Simulated dropout on ET.
        for i in 300..<306 where i < et.count { et[i] = .nan }

        let rorEt = ror(et, times)
        let rorBt = ror(bt, times)

        func index(_ t: Double) -> Int { Int(t) - start }
        func event(_ kind: EventKind, _ label: String, _ t: Double, _ idx: Int) -> RoastEventMark {
            RoastEventMark(kind: kind, label: label, timeS: t, et: et[idx], bt: bt[idx], index: UInt32(idx))
        }
        let events = [
            event(.charge, "CHARGE", 0, index(0)),
            event(.dryEnd, "DRY END", 270, index(270)),
            event(.fcStart, "FC START", 600, index(600)),
            event(.drop, "DROP", Double(duration), index(Double(duration))),
        ]

        let stats = RoastStatistics(
            totalTimeS: Double(duration), chargeBt: bt[index(0)], chargeEt: et[index(0)],
            turningPointTimeS: .nan, turningPointBt: .nan, dryEndTimeS: 270, fcStartTimeS: 600,
            dropTimeS: Double(duration), dropBt: bt.last ?? .nan, dropEt: et.last ?? .nan,
            dtrPercent: .nan, meanRorBt: .nan, auc: .nan, weightLossPercent: .nan)

        return RoastAnalysis(
            series: RoastSeries(timeS: times, et: et, bt: bt, rorEt: rorEt, rorBt: rorBt),
            events: events,
            phases: [],
            statistics: stats,
            unit: unit)
    }

    /// Empty analysis: exercises the "No data" branch.
    static var empty: RoastAnalysis {
        RoastAnalysis(
            series: RoastSeries(timeS: [], et: [], bt: [], rorEt: [], rorBt: []),
            events: [], phases: [],
            statistics: RoastStatistics(
                totalTimeS: .nan, chargeBt: .nan, chargeEt: .nan, turningPointTimeS: .nan,
                turningPointBt: .nan, dryEndTimeS: .nan, fcStartTimeS: .nan, dropTimeS: .nan,
                dropBt: .nan, dropEt: .nan, dtrPercent: .nan, meanRorBt: .nan, auc: .nan,
                weightLossPercent: .nan),
            unit: .celsius)
    }

    /// Central difference over about 10 s, in deg/min.
    private static func ror(_ values: [Double], _ times: [Double]) -> [Double] {
        let w = 5
        return values.indices.map { i in
            let lo = max(i - w, 0)
            let hi = min(i + w, values.count - 1)
            let dt = times[hi] - times[lo]
            guard dt > 0, values[lo].isFinite, values[hi].isFinite else { return .nan }
            return (values[hi] - values[lo]) / dt * 60
        }
    }
}

private struct RoastChartSelectionPreview: View {
    @State private var selected: Double? = 420
    let analysis = RoastChartPreviewData.analysis()

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            RoastChartView(analysis: analysis, options: .live, selectedTime: $selected)
            Text(selected.map { RoastChartModel.timeLabel($0) } ?? "No selection")
                .font(ArtisanFont.label)
                .foregroundStyle(ArtisanColor.secondaryText)
        }
        .padding(16)
        .artisanScreen()
    }
}

#Preview("Roast chart") {
    RoastChartView(analysis: RoastChartPreviewData.analysis(), options: .live)
        .padding(16)
        .artisanScreen()
}

#Preview("Roast chart, Fahrenheit, no RoR") {
    RoastChartView(analysis: RoastChartPreviewData.analysis(unit: .fahrenheit),
                   options: RoastChartOptions(showRoR: false))
        .padding(16)
        .artisanScreen()
}

#Preview("Roast chart with cursor") {
    RoastChartSelectionPreview()
}

#Preview("Roast chart, empty") {
    RoastChartView(analysis: RoastChartPreviewData.empty)
        .padding(16)
        .artisanScreen()
}

#Preview("Sparkline row") {
    HStack {
        Text("Ethiopia Guji").font(ArtisanFont.body)
        Spacer()
        RoastSparkline(analysis: RoastChartPreviewData.analysis())
            .frame(width: 120)
    }
    .padding(16)
    .artisanScreen()
}
