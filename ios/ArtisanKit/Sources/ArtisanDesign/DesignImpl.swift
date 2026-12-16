// Implementation of the ArtisanDesign public API (see DesignAPI.swift).
// Internal: other modules use the public names only.
import SwiftUI
#if canImport(UIKit)
import UIKit
#elseif canImport(AppKit)
import AppKit
#endif

#if canImport(UIKit)
private typealias PlatformColor = UIColor
#else
private typealias PlatformColor = NSColor
#endif

/// Builds a platform color (UIColor on iOS, NSColor on macOS) from a 0xRRGGBB value.
private func platformColor(_ hex: UInt32) -> PlatformColor {
    let r = CGFloat((hex >> 16) & 0xFF) / 255
    let g = CGFloat((hex >> 8) & 0xFF) / 255
    let b = CGFloat(hex & 0xFF) / 255
    #if canImport(UIKit)
    return UIColor(red: r, green: g, blue: b, alpha: 1)
    #else
    return NSColor(srgbRed: r, green: g, blue: b, alpha: 1)
    #endif
}

/// Linear blend of two 0xRRGGBB values; `t` = 0 gives `a`, 1 gives `b`.
private func mix(_ a: UInt32, _ b: UInt32, _ t: Double) -> UInt32 {
    func channel(_ shift: UInt32) -> UInt32 {
        let x = Double((a >> shift) & 0xFF)
        let y = Double((b >> shift) & 0xFF)
        return UInt32((x + (y - x) * t).rounded())
    }
    return (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

/// Shape of the hairline modifier; reads the display scale from the environment.
struct HairlineBorderModifier: ViewModifier {
    let color: Color
    @Environment(\.displayScale) private var displayScale

    init(color: Color) { self.color = color }

    func body(content: Content) -> some View {
        content.overlay(Rectangle().strokeBorder(color, lineWidth: DesignImpl.hairlineWidth(displayScale)))
    }
}

/// Button body: reads isEnabled and the press state, draws the box and the 44pt target.
struct ArtisanButtonBody: View {
    let configuration: ButtonStyle.Configuration
    let isActive: Bool
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.displayScale) private var displayScale

    init(configuration: ButtonStyle.Configuration, isActive: Bool) {
        self.configuration = configuration
        self.isActive = isActive
    }

    private var ink: Color { isEnabled ? ArtisanColor.text : ArtisanColor.secondaryText }
    private var fill: Color { isActive ? ink : Color.clear }
    private var foreground: Color { isActive ? ArtisanColor.canvas : ink }
    private var border: Color {
        if isActive { return ink }
        return (configuration.isPressed && isEnabled) ? ArtisanColor.text : ArtisanColor.hairline
    }

    var body: some View {
        configuration.label
            .font(ArtisanFont.body)
            .foregroundStyle(foreground)
            .padding(.horizontal, ArtisanSpacing.s)
            .padding(.vertical, ArtisanSpacing.s)
            .background(fill)
            .overlay(Rectangle().strokeBorder(border, lineWidth: DesignImpl.hairlineWidth(displayScale)))
            .frame(minWidth: 44, minHeight: 44)
            .contentShape(Rectangle())
    }
}

/// Readout body: value (optionally tinted) with a small unit, and a grey label below.
struct ReadoutBody: View {
    let label: String
    let value: String
    let unit: String
    let color: Color?

    private var spokenText: String {
        [label, value, unit].filter { !$0.isEmpty }.joined(separator: " ")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: 4) {
                Text(value)
                    .font(ArtisanFont.readout)
                    .foregroundStyle(color ?? ArtisanColor.text)
                if !unit.isEmpty {
                    Text(unit)
                        .font(ArtisanFont.label)
                        .foregroundStyle(ArtisanColor.secondaryText)
                }
            }
            Text(label)
                .font(ArtisanFont.label)
                .foregroundStyle(ArtisanColor.secondaryText)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(spokenText)
    }
}

/// Implementation of ArtisanDesign. The palette properties share names with
/// the public `ArtisanColor` / `ArtisanFont` members in DesignAPI.swift.
enum DesignImpl {
    // MARK: Colors

    /// #FAFAFA light / #111111 dark.
    static var canvas: Color { adaptive(light: 0xFAFAFA, dark: 0x111111) }
    /// #FFFFFF light / #181818 dark.
    static var panel: Color { adaptive(light: 0xFFFFFF, dark: 0x181818) }
    /// #222222 light / #E8E8E8 dark.
    static var text: Color { adaptive(light: 0x222222, dark: 0xE8E8E8) }
    /// #999999 in both modes.
    static var secondaryText: Color { fixed(0x999999) }
    /// #E6E6E6 light / #2A2A2A dark.
    static var hairline: Color { adaptive(light: 0xE6E6E6, dark: 0x2A2A2A) }
    /// ET red, both modes.
    static var et: Color { fixed(0xD9361E) }
    /// BT blue, both modes.
    static var bt: Color { fixed(0x1F4FD6) }
    /// ET red blended halfway toward the canvas, per mode.
    static var etRoR: Color {
        adaptive(light: mix(0xD9361E, 0xFAFAFA, 0.5), dark: mix(0xD9361E, 0x111111, 0.5))
    }
    /// BT blue blended halfway toward the canvas, per mode.
    static var btRoR: Color {
        adaptive(light: mix(0x1F4FD6, 0xFAFAFA, 0.5), dark: mix(0x1F4FD6, 0x111111, 0.5))
    }

    /// A color that is the same in light and dark mode.
    static func fixed(_ hex: UInt32) -> Color {
        Color(red: Double((hex >> 16) & 0xFF) / 255,
              green: Double((hex >> 8) & 0xFF) / 255,
              blue: Double(hex & 0xFF) / 255)
    }

    /// A color that resolves to `light` or `dark` depending on the interface style.
    static func adaptive(light: UInt32, dark: UInt32) -> Color {
        #if canImport(UIKit)
        return Color(uiColor: UIColor { traits in
            platformColor(traits.userInterfaceStyle == .dark ? dark : light)
        })
        #else
        return Color(nsColor: NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            return platformColor(isDark ? dark : light)
        })
        #endif
    }

    // MARK: Fonts

    /// Arial 13pt relative to .body.
    static var bodyFont: Font { .custom("Arial", size: 13, relativeTo: .body) }
    /// Arial 28pt relative to .largeTitle, monospaced digits.
    static var readoutFont: Font { .custom("Arial", size: 28, relativeTo: .largeTitle).monospacedDigit() }
    /// Arial 10pt relative to .caption2.
    static var labelFont: Font { .custom("Arial", size: 10, relativeTo: .caption2) }

    // MARK: Hairlines and shapes

    /// Thickness of one physical pixel in points for the given display scale.
    static func hairlineWidth(_ scale: CGFloat) -> CGFloat {
        1 / max(scale, 1)
    }

    /// A 1 physical pixel line along `axis`, filling the available length.
    static func hairlineView(_ axis: Hairline.Axis, color: Color?, scale: CGFloat) -> some View {
        let thickness = hairlineWidth(scale)
        let fill: Color = color ?? hairline
        let width: CGFloat? = axis == .vertical ? thickness : nil
        let height: CGFloat? = axis == .horizontal ? thickness : nil
        let maxWidth: CGFloat? = axis == .horizontal ? .infinity : nil
        let maxHeight: CGFloat? = axis == .vertical ? .infinity : nil
        return Rectangle()
            .fill(fill)
            .frame(width: width, height: height)
            .frame(maxWidth: maxWidth, maxHeight: maxHeight)
    }

    /// Hairline border around a view.
    static func hairlineBorder<V: View>(_ v: V) -> some View {
        v.modifier(HairlineBorderModifier(color: hairline))
    }

    /// Panel: white (or dark panel) background with a hairline border.
    static func panelView<V: View>(_ v: V) -> some View {
        v.background(panel).modifier(HairlineBorderModifier(color: hairline))
    }

    // MARK: Screens and bars

    /// Canvas behind the whole view (safe area ignored for the background only),
    /// body font and primary text color.
    static func screen<V: View>(_ v: V) -> some View {
        ZStack {
            canvas.ignoresSafeArea()
            v
        }
        .font(bodyFont)
        .foregroundStyle(text)
    }

    /// Top bar: canvas background, 16pt side gutter, 44pt minimum height, hairline at the bottom.
    static func toolbar<V: View>(_ v: V) -> some View {
        v.font(bodyFont)
            .foregroundStyle(text)
            .padding(.horizontal, ArtisanSpacing.m)
            .padding(.vertical, ArtisanSpacing.s)
            .frame(maxWidth: .infinity, minHeight: 44)
            .background(canvas)
            .overlay(alignment: .bottom) { Hairline() }
    }

    // MARK: Components

    /// Text plus hairline border button, see `ArtisanButtonStyle`.
    static func button(configuration: ButtonStyle.Configuration, isActive: Bool) -> some View {
        ArtisanButtonBody(configuration: configuration, isActive: isActive)
    }

    /// Large value with a small grey label below, see `ReadoutView`.
    static func readout(label: String, value: String, unit: String, color: Color?) -> some View {
        ReadoutBody(label: label, value: value, unit: unit, color: color)
    }

    /// Sentence-case title in secondary text over a hairline.
    static func sectionHeader(_ title: String) -> some View {
        VStack(alignment: .leading, spacing: ArtisanSpacing.s) {
            Text(title)
                .font(bodyFont)
                .foregroundStyle(secondaryText)
                .accessibilityAddTraits(.isHeader)
            Hairline()
        }
    }

    /// Grey label left, monospaced value right, hairline below.
    static func keyValueRow(_ label: String, _ value: String) -> some View {
        VStack(spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: ArtisanSpacing.s) {
                Text(label)
                    .font(bodyFont)
                    .foregroundStyle(secondaryText)
                Spacer(minLength: ArtisanSpacing.s)
                Text(value)
                    .font(bodyFont.monospacedDigit())
                    .foregroundStyle(text)
                    .multilineTextAlignment(.trailing)
            }
            .padding(.vertical, ArtisanSpacing.s)
            .accessibilityElement(children: .combine)
            Hairline()
        }
    }

    /// Centered grey title with an optional message, see `EmptyStateView`.
    static func emptyState(title: String, message: String?) -> some View {
        VStack(spacing: ArtisanSpacing.s) {
            Text(title)
                .font(bodyFont)
            if let message {
                Text(message)
                    .font(bodyFont)
            }
        }
        .foregroundStyle(secondaryText)
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .padding(ArtisanSpacing.m)
        .accessibilityElement(children: .combine)
    }

    /// Uppercase 10pt grey label over a grey vertical hairline, see `EventMarkerView`.
    static func eventMarker(_ title: String) -> some View {
        VStack(alignment: .leading, spacing: ArtisanSpacing.s) {
            Text(title.uppercased())
                .font(labelFont)
                .foregroundStyle(secondaryText)
                .fixedSize()
            Hairline(.vertical, color: secondaryText)
        }
        .accessibilityElement(children: .combine)
    }

    /// Underline text field: body text with a hairline under it.
    static func textField<Field: View>(_ field: Field) -> some View {
        VStack(spacing: 0) {
            field
                .font(bodyFont)
                .foregroundStyle(text)
                .padding(.vertical, ArtisanSpacing.s)
            Hairline()
        }
    }
}
