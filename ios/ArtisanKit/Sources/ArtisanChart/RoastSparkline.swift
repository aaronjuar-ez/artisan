import SwiftUI
import Charts
import ArtisanCore
import ArtisanDesign

/// BT-only sparkline for list rows: no axes, no labels, no legend, 1 pt line.
public struct RoastSparkline: View {
    public init(analysis: RoastAnalysis) {
        self.model = RoastChartModel(
            analysis: analysis,
            options: RoastChartOptions(showET: false, showBT: true, showRoR: false,
                                       showEvents: false, showPhases: false),
            compact: true)
    }

    private let model: RoastChartModel

    public var body: some View {
        if model.isEmpty {
            Rectangle()
                .fill(ArtisanColor.hairline)
                .frame(height: 1)
        } else {
            Chart {
                ChartMarks.curves(model.curves)
            }
            .chartXScale(domain: model.xDomain)
            .chartYScale(domain: model.yDomain)
            .chartXAxis(.hidden)
            .chartYAxis(.hidden)
            .chartLegend(.hidden)
            .transaction { $0.animation = nil }
            .frame(height: 24)
            .accessibilityLabel(model.summary)
        }
    }
}
