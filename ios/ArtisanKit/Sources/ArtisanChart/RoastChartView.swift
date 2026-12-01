// PUBLIC API CONTRACT of ArtisanChart. The owner implements the body; keep the
// public names and initializers.
import SwiftUI
import ArtisanCore
import ArtisanDesign

public struct RoastChartOptions: Equatable, Sendable {
    public var showET: Bool
    public var showBT: Bool
    public var showRoR: Bool
    public var showEvents: Bool
    /// Show phase boundaries (DRY END, FC START) as hairlines/labels on the time axis.
    public var showPhases: Bool
    /// Minimum visible time span in seconds (e.g. 900 for live logging so the axis
    /// does not jump while the roast is short). nil = fit data.
    public var minimumDuration: Double?
    /// Fixed temperature range; nil = fit data.
    public var temperatureRange: ClosedRange<Double>?
    /// Fixed RoR range (deg/min); nil = fit data, clamped to a sane range.
    public var rorRange: ClosedRange<Double>?

    public init(showET: Bool = true, showBT: Bool = true, showRoR: Bool = true, showEvents: Bool = true,
                showPhases: Bool = true, minimumDuration: Double? = nil,
                temperatureRange: ClosedRange<Double>? = nil, rorRange: ClosedRange<Double>? = nil) {
        self.showET = showET; self.showBT = showBT; self.showRoR = showRoR; self.showEvents = showEvents
        self.showPhases = showPhases; self.minimumDuration = minimumDuration
        self.temperatureRange = temperatureRange; self.rorRange = rorRange
    }

    /// Defaults for live logging: 15 min minimum span.
    public static var live: RoastChartOptions { RoastChartOptions(minimumDuration: 900) }
}

/// ET, BT, RoR curves with event markers, styled per DESIGN.md.
public struct RoastChartView: View {
    /// `selectedTime`: if given, dragging on the chart sets it to the time (s, same
    /// base as `analysis.series.timeS`) under the finger and the chart draws a cursor
    /// hairline there; set to nil when the drag ends is NOT required (cursor stays).
    public init(analysis: RoastAnalysis, options: RoastChartOptions = RoastChartOptions(),
                selectedTime: Binding<Double?>? = nil) {
        self.analysis = analysis
        self.options = options
        self.selectedTime = selectedTime
    }
    let analysis: RoastAnalysis
    let options: RoastChartOptions
    let selectedTime: Binding<Double?>?

    public var body: some View {
        Text("Chart") // placeholder
    }
}
