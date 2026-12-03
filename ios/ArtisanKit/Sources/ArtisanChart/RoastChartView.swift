// Public API of ArtisanChart: options and the roast chart view, styled per DESIGN.md.
import SwiftUI
import Charts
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
    /// The cursor is drawn whenever the binding holds a value, including values set
    /// programmatically (for example from an event row), not only during a drag.
    public init(analysis: RoastAnalysis, options: RoastChartOptions = RoastChartOptions(),
                selectedTime: Binding<Double?>? = nil) {
        self.analysis = analysis
        self.options = options
        self.selectedTime = selectedTime
        self.model = RoastChartModel(analysis: analysis, options: options)
    }
    let analysis: RoastAnalysis
    let options: RoastChartOptions
    let selectedTime: Binding<Double?>?
    /// Built once in init; body only reads it.
    private let model: RoastChartModel

    public var body: some View {
        if model.isEmpty {
            Text("No data")
                .font(ArtisanFont.body)
                .foregroundStyle(ArtisanColor.secondaryText)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if let binding = selectedTime {
            baseChart
                .chartOverlay { proxy in
                    scrubLayer(proxy: proxy, binding: binding)
                }
        } else {
            baseChart
        }
    }

    private var baseChart: some View {
        Chart {
            ChartMarks.curves(model.curves)
            ChartMarks.events(model.events)
            ChartMarks.endLabels(model.endLabels)
            ChartMarks.cursor(cursorReadout.map { [$0] } ?? [])
        }
        .chartXScale(domain: model.xDomain)
        .chartYScale(domain: model.yDomain)
        .chartXAxis {
            AxisMarks(values: .stride(by: model.xTickStep)) { value in
                AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5))
                    .foregroundStyle(ArtisanColor.hairline)
                AxisValueLabel {
                    if let s = value.as(Double.self) {
                        Text(RoastChartModel.timeLabel(s))
                            .font(ArtisanFont.label)
                            .foregroundStyle(ArtisanColor.secondaryText)
                    }
                }
            }
        }
        .chartYAxis {
            // Temperature on the leading edge.
            AxisMarks(position: .leading, values: .automatic(desiredCount: 5)) { value in
                AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5))
                    .foregroundStyle(ArtisanColor.hairline)
                AxisValueLabel {
                    if let v = value.as(Double.self) {
                        Text(Format.temperature(v, decimals: 0))
                            .font(ArtisanFont.label)
                            .foregroundStyle(ArtisanColor.secondaryText)
                    }
                }
            }
            // RoR on the trailing edge. Tick positions are RoR values mapped into the
            // temperature domain; labels map them back (see RoRMapping). No gridlines for
            // this axis, so the grid stays single.
            AxisMarks(position: .trailing, values: model.rorAxisPositions) { value in
                AxisValueLabel {
                    if let v = value.as(Double.self) {
                        Text(model.rorLabel(atTemperature: v))
                            .font(ArtisanFont.label)
                            .foregroundStyle(ArtisanColor.secondaryText)
                    }
                }
            }
        }
        .chartLegend(.hidden)
        .transaction { $0.animation = nil }
        .frame(minHeight: 180)
        .accessibilityLabel(model.summary)
    }

    /// Cursor at the sample nearest the selected time, with the values there.
    private var cursorReadout: RoastCursorReadout? {
        guard let t = selectedTime?.wrappedValue,
              let i = analysis.sampleIndex(nearestTo: t) else { return nil }
        let s = analysis.series
        let time = s.timeS[i]
        let bt = Self.value(s.bt, i)
        let et = Self.value(s.et, i)
        var dots: [ChartCursorDot] = []
        var parts = [RoastChartModel.timeLabel(time)]
        if options.showBT {
            parts.append("BT " + Format.temperature(bt))
            if bt.isFinite { dots.append(ChartCursorDot(id: "bt", t: time, v: bt, color: ArtisanColor.bt)) }
        }
        if options.showET {
            parts.append("ET " + Format.temperature(et))
            if et.isFinite { dots.append(ChartCursorDot(id: "et", t: time, v: et, color: ArtisanColor.et)) }
        }
        let text = parts.joined(separator: "  ") + " " + analysis.unit.symbol
        let mid = (model.xDomain.lowerBound + model.xDomain.upperBound) / 2
        return RoastCursorReadout(t: time, labelY: model.labelBaseY, labelOnLeft: time > mid,
                                  text: text, dots: dots)
    }

    private static func value(_ array: [Double], _ i: Int) -> Double {
        i < array.count ? array[i] : .nan
    }

    /// Transparent layer that converts drag locations to time via the chart proxy.
    private func scrubLayer(proxy: ChartProxy, binding: Binding<Double?>) -> some View {
        GeometryReader { geo in
            Rectangle()
                .fill(Color.clear)
                .contentShape(Rectangle())
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { value in
                            guard let anchor = proxy.plotFrame else { return }
                            let plot = geo[anchor]
                            let x = min(max(value.location.x - plot.minX, 0), plot.width)
                            guard let t = proxy.value(atX: x, as: Double.self), t.isFinite else { return }
                            let lo = model.xDomain.lowerBound
                            let hi = model.xDomain.upperBound
                            binding.wrappedValue = min(max(t, lo), hi)
                        }
                )
        }
    }
}

/// Cursor state derived from `selectedTime`. Drawn by ChartMarks.cursor.
struct RoastCursorReadout: Identifiable {
    let id = "cursor"
    let t: Double
    let labelY: Double
    let labelOnLeft: Bool
    let text: String
    let dots: [ChartCursorDot]
}

/// Chart content builders shared by RoastChartView and RoastSparkline.
enum ChartMarks {
    /// Curves as LineMarks; each segment is its own series so NaN gaps are not bridged.
    @ChartContentBuilder
    static func curves(_ curves: [ChartCurve]) -> some ChartContent {
        ForEach(curves) { curve in
            ForEach(curve.segments) { segment in
                ForEach(segment.points) { point in
                    LineMark(x: .value("Time", point.t),
                             y: .value(curve.label, point.v),
                             series: .value("Segment", segment.id))
                        .foregroundStyle(curve.color)
                        .lineStyle(StrokeStyle(lineWidth: curve.lineWidth, lineCap: .round, lineJoin: .round))
                }
            }
        }
    }

    /// Event hairlines (grey, 0.5 pt) with uppercase labels at the top, label y staggered.
    @ChartContentBuilder
    static func events(_ events: [ChartEventMark]) -> some ChartContent {
        ForEach(events) { event in
            RuleMark(x: .value("Event", event.t))
                .foregroundStyle(ArtisanColor.secondaryText)
                .lineStyle(StrokeStyle(lineWidth: 0.5))
            PointMark(x: .value("Event", event.t), y: .value("Label", event.y))
                .foregroundStyle(Color.clear)
                .annotation(position: .trailing, alignment: .center, spacing: 2) {
                    Text(event.text)
                        .font(ArtisanFont.label)
                        .foregroundStyle(ArtisanColor.secondaryText)
                        .fixedSize()
                }
        }
    }

    /// Curve names at the right end of each curve, no legend.
    @ChartContentBuilder
    static func endLabels(_ labels: [ChartEndLabel]) -> some ChartContent {
        ForEach(labels) { label in
            PointMark(x: .value("Time", label.t), y: .value("Label", label.y))
                .foregroundStyle(Color.clear)
                .annotation(position: .trailing, alignment: .center, spacing: 4) {
                    Text(label.text)
                        .font(ArtisanFont.label)
                        .foregroundStyle(label.color)
                        .fixedSize()
                }
        }
    }

    /// Cursor hairline in text colour, dots on the curves, and the readout text.
    @ChartContentBuilder
    static func cursor(_ items: [RoastCursorReadout]) -> some ChartContent {
        ForEach(items) { item in
            RuleMark(x: .value("Cursor", item.t))
                .foregroundStyle(ArtisanColor.text)
                .lineStyle(StrokeStyle(lineWidth: 0.5))
            ForEach(item.dots) { dot in
                PointMark(x: .value("Time", dot.t), y: .value("Value", dot.v))
                    .foregroundStyle(dot.color)
                    .symbolSize(24)
            }
            PointMark(x: .value("Cursor", item.t), y: .value("Readout", item.labelY))
                .foregroundStyle(Color.clear)
                .annotation(position: item.labelOnLeft ? .leading : .trailing, alignment: .center, spacing: 4) {
                    Text(item.text)
                        .font(ArtisanFont.label)
                        .foregroundStyle(ArtisanColor.text)
                        .fixedSize()
                }
        }
    }
}
