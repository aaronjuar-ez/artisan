// PUBLIC API of ArtisanDesign (rust/DESIGN.md adapted to iOS 17 / macOS 14).
// Other modules build against these names. Names, initializers and signatures
// must not be renamed or removed; new API may be added. Implementations live
// in DesignImpl.swift, the preview gallery in DesignGallery.swift.
import SwiftUI

/// Adaptive colors (light/dark) from DESIGN.md. Use these instead of literal colors.
public enum ArtisanColor {
    /// Screen background: #FAFAFA light, #111111 dark.
    public static var canvas: Color { DesignImpl.canvas }
    /// Panel background: #FFFFFF light, #181818 dark.
    public static var panel: Color { DesignImpl.panel }
    /// Primary text: #222222 light, #E8E8E8 dark.
    public static var text: Color { DesignImpl.text }
    /// Secondary text and labels: #999999 in both modes.
    public static var secondaryText: Color { DesignImpl.secondaryText }
    /// Hairlines and borders: #E6E6E6 light, #2A2A2A dark.
    public static var hairline: Color { DesignImpl.hairline }
    /// ET (exhaust temperature) data color, #D9361E in both modes.
    public static var et: Color { DesignImpl.et }
    /// BT (bean temperature) data color, #1F4FD6 in both modes.
    public static var bt: Color { DesignImpl.bt }
    /// RoR tint of ET: halfway from the ET red toward the canvas, adaptive per mode.
    public static var etRoR: Color { DesignImpl.etRoR }
    /// RoR tint of BT: halfway from the BT blue toward the canvas, adaptive per mode.
    public static var btRoR: Color { DesignImpl.btRoR }
}

/// Typography: one Arial-like sans family, two sizes plus a small label size.
/// All sizes scale with Dynamic Type through `Font.custom(_:size:relativeTo:)`.
public enum ArtisanFont {
    /// Body text, 13pt, relative to .body.
    public static var body: Font { DesignImpl.bodyFont }
    /// Large live readouts, 28pt, monospaced digits, relative to .largeTitle.
    public static var readout: Font { DesignImpl.readoutFont }
    /// Small grey labels under readouts and event labels, 10pt, relative to .caption2.
    public static var label: Font { DesignImpl.labelFont }
}

/// 8pt grid spacing. Use these for all paddings and stack spacing.
public enum ArtisanSpacing {
    /// Base grid unit, 8pt.
    public static let unit: CGFloat = 8
    /// Small gap, 8pt.
    public static let s: CGFloat = 8
    /// Medium gap or screen gutter, 16pt.
    public static let m: CGFloat = 16
    /// Large gap, 24pt.
    public static let l: CGFloat = 24
    /// Extra-large gap, 32pt.
    public static let xl: CGFloat = 32
}

/// A 1 physical pixel line (uses the display scale), in the hairline color.
public struct Hairline: View {
    /// Orientation of the line.
    public enum Axis { case horizontal, vertical }
    /// Creates a hairline along `axis`; `color` defaults to `ArtisanColor.hairline`.
    public init(_ axis: Axis = .horizontal, color: Color? = nil) { self.axis = axis; self.color = color }
    let axis: Axis
    let color: Color?
    @Environment(\.displayScale) private var displayScale
    public var body: some View { DesignImpl.hairlineView(axis, color: color, scale: displayScale) }
}

/// Text plus a hairline border, no fill, no corners. `isActive` gives an inverted fill.
/// Pressed: the border turns to the text color. Disabled: secondary text color.
/// The tappable area is at least 44pt, padded with whitespace outside the box.
public struct ArtisanButtonStyle: ButtonStyle {
    /// Creates the style; pass `isActive: true` for a toggled/selected state.
    public init(isActive: Bool = false) { self.isActive = isActive }
    /// Whether the button is shown in its inverted (selected) state.
    public let isActive: Bool
    /// Builds the button body. Called by SwiftUI; not for direct use.
    public func makeBody(configuration: Configuration) -> some View {
        DesignImpl.button(configuration: configuration, isActive: isActive)
    }
}

extension ButtonStyle where Self == ArtisanButtonStyle {
    /// The default Artisan button: text with a hairline border.
    public static var artisan: ArtisanButtonStyle { ArtisanButtonStyle() }
    /// Artisan button, inverted when `active` is true.
    public static func artisan(active: Bool) -> ArtisanButtonStyle { ArtisanButtonStyle(isActive: active) }
}

/// A large monospaced number with a small grey label, for the readout strip.
/// Accessibility: one element reading "<label> <value> <unit>".
public struct ReadoutView: View {
    /// - Parameters:
    ///   - label: Sentence-case caption under the value, e.g. "ET".
    ///   - value: The number as text, e.g. "203.4".
    ///   - unit: Optional unit shown small beside the value, e.g. "°C".
    ///   - color: Optional data color for the value (`ArtisanColor.et` / `.bt`).
    public init(label: String, value: String, unit: String = "", color: Color? = nil) {
        self.label = label; self.value = value; self.unit = unit; self.color = color
    }
    let label: String, value: String, unit: String
    let color: Color?
    public var body: some View { DesignImpl.readout(label: label, value: value, unit: unit, color: color) }
}

/// A sentence-case section title followed by a hairline.
public struct SectionHeader: View {
    /// - Parameter title: The section title, in sentence case.
    public init(_ title: String) { self.title = title }
    let title: String
    public var body: some View { DesignImpl.sectionHeader(title) }
}

/// A label/value row for statistics tables: grey label left, value right in
/// monospaced digits, hairline separator below.
public struct KeyValueRow: View {
    /// - Parameters:
    ///   - label: Grey label on the left.
    ///   - value: Value on the right, shown in text color.
    public init(_ label: String, _ value: String) { self.label = label; self.value = value }
    let label: String, value: String
    public var body: some View { DesignImpl.keyValueRow(label, value) }
}

/// Centered grey text for screens with no content yet.
public struct EmptyStateView: View {
    /// - Parameters:
    ///   - title: Main line, e.g. "No roasts yet".
    ///   - message: Optional supporting line.
    public init(title: String, message: String? = nil) { self.title = title; self.message = message }
    let title: String
    let message: String?
    public var body: some View { DesignImpl.emptyState(title: title, message: message) }
}

/// An event marker for charts: an uppercase 10pt grey label above a grey vertical hairline.
/// Give the view a height (or let it expand) so the line has length.
public struct EventMarkerView: View {
    /// - Parameter title: The event name; it is shown uppercased.
    public init(_ title: String) { self.title = title }
    let title: String
    public var body: some View { DesignImpl.eventMarker(title) }
}

/// Underline text field: text in body font, a hairline under it, no box.
public struct ArtisanTextFieldStyle: TextFieldStyle {
    /// Creates the style.
    public init() {}
    /// Builds the field body. Called by SwiftUI; not for direct use.
    public func _body(configuration: TextField<Self._Label>) -> some View {
        DesignImpl.textField(configuration)
    }
}

extension TextFieldStyle where Self == ArtisanTextFieldStyle {
    /// The Artisan underline text field style.
    public static var artisan: ArtisanTextFieldStyle { ArtisanTextFieldStyle() }
}

extension View {
    /// Canvas background (ignoring safe area for the background only), body font
    /// and primary text color for a whole screen.
    public func artisanScreen() -> some View { DesignImpl.screen(self) }
    /// Panel background with a hairline border. No corners, no shadow.
    public func artisanPanel() -> some View { DesignImpl.panelView(self) }
    /// Hairline border around the view, in the hairline color.
    public func hairlineBorder() -> some View { DesignImpl.hairlineBorder(self) }
    /// Top-bar styling: canvas background, 44pt minimum height, horizontal
    /// gutter of 16pt, body font, and a hairline along the bottom edge.
    public func artisanToolbar() -> some View { DesignImpl.toolbar(self) }
}
