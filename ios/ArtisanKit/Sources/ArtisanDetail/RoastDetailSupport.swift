// Building blocks of the roast detail screen: formatting and lookup helpers, a
// collapsible section, and the proportional phase bar. Internal to ArtisanDetail.
import Foundation
import SwiftUI
import ArtisanCore
import ArtisanDesign

enum RoastDetailSupport {
    /// Index of the sample whose time is closest to `target` (binary search; `times` ascending).
    static func nearestIndex(_ times: [Double], to target: Double) -> Int? {
        guard !times.isEmpty, target.isFinite else { return nil }
        var lo = 0
        var hi = times.count - 1
        while lo < hi {
            let mid = (lo + hi) / 2
            if times[mid] < target {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        if lo > 0, abs(times[lo - 1] - target) <= abs(times[lo] - target) {
            return lo - 1
        }
        return lo
    }

    /// The value at `index`, or NaN when out of range.
    static func value(_ array: [Double], _ index: Int) -> Double {
        array.indices.contains(index) ? array[index] : .nan
    }

    /// "201.3°C", or "—" when missing.
    static func temperature(_ value: Double, _ unit: TempUnit) -> String {
        value.isMissing ? "—" : Format.temperature(value) + unit.symbol
    }

    /// "12.3 °/min", or "—" when missing.
    static func ror(_ value: Double) -> String {
        value.isMissing ? "—" : Format.ror(value) + " °/min"
    }

    /// "1234 °·min", or "—" when missing.
    static func degreeMinutes(_ value: Double) -> String {
        value.isMissing ? "—" : String(format: "%.0f °·min", value)
    }

    /// The text, or "—" when nil or empty.
    static func text(_ value: String?) -> String {
        guard let value, !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return "—" }
        return value
    }
}

/// A sentence-case header button with a chevron and a hairline; the content folds away.
struct CollapsibleSection<Content: View>: View {
    let title: String
    let content: Content
    @State private var isExpanded: Bool

    init(title: String, expanded: Bool = true, @ViewBuilder content: () -> Content) {
        self.title = title
        self.content = content()
        _isExpanded = State(initialValue: expanded)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button {
                isExpanded.toggle()
            } label: {
                HStack(spacing: ArtisanSpacing.s) {
                    Text(title)
                        .font(ArtisanFont.body)
                        .foregroundStyle(ArtisanColor.text)
                    Spacer(minLength: ArtisanSpacing.s)
                    Image(systemName: isExpanded ? "chevron.up" : "chevron.down")
                        .font(ArtisanFont.label)
                        .foregroundStyle(ArtisanColor.secondaryText)
                        .accessibilityHidden(true)
                }
                .padding(.vertical, ArtisanSpacing.s)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(title)
            .accessibilityValue(isExpanded ? "Expanded" : "Collapsed")
            .accessibilityHint(isExpanded ? "Collapses this section" : "Expands this section")
            .accessibilityAddTraits(.isHeader)

            Hairline()

            if isExpanded {
                content
                    .padding(.top, ArtisanSpacing.m)
            }
        }
    }
}

/// Three hairline-bordered segments whose widths follow each phase's share of the roast.
/// Development is filled with the text colour; the other phases stay open.
struct PhaseBar: View {
    let phases: [Phase]

    var body: some View {
        let shares = phases.map { $0.percent.isMissing ? 0 : max(0, $0.percent) }
        let total = shares.reduce(0, +)
        GeometryReader { proxy in
            HStack(spacing: 0) {
                ForEach(Array(phases.enumerated()), id: \.offset) { index, phase in
                    let fraction = total > 0 ? shares[index] / total : 1.0 / Double(phases.count)
                    Rectangle()
                        .fill(phase.name == "Development" ? ArtisanColor.text : Color.clear)
                        .overlay(Rectangle().stroke(ArtisanColor.hairline, lineWidth: 1))
                        .frame(width: proxy.size.width * fraction)
                }
            }
        }
        .frame(height: 12)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(barDescription)
    }

    private var barDescription: String {
        phases
            .map { "\($0.name) \(Format.percent($0.percent))" }
            .joined(separator: ", ")
    }
}
