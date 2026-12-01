// PUBLIC API CONTRACT of ArtisanDesign (rust/DESIGN.md adapted to iOS).
// Other modules build against exactly these names. The owner of ArtisanDesign
// implements/refines them (may add API, must not rename or remove).
import SwiftUI

/// Adaptive colors (light/dark) from DESIGN.md.
public enum ArtisanColor {
    /// #FAFAFA / #111111
    public static var canvas: Color { DesignImpl.canvas }
    /// #FFFFFF / #181818
    public static var panel: Color { DesignImpl.panel }
    /// #222222 / #E8E8E8
    public static var text: Color { DesignImpl.text }
    /// #999999 (both modes)
    public static var secondaryText: Color { DesignImpl.secondaryText }
    /// #E6E6E6 / #2A2A2A
    public static var hairline: Color { DesignImpl.hairline }
    /// Data colors. ET red #D9361E, BT blue #1F4FD6; RoR are lighter tints.
    public static var et: Color { DesignImpl.et }
    public static var bt: Color { DesignImpl.bt }
    public static var etRoR: Color { DesignImpl.etRoR }
    public static var btRoR: Color { DesignImpl.btRoR }
}

/// Typography: one Arial-like sans (system Helvetica/Arial fallback ok), two sizes
/// scaled with Dynamic Type, plus a 10pt uppercase event label.
public enum ArtisanFont {
    /// Body, 13pt base, relative to .body.
    public static var body: Font { DesignImpl.body }
    /// Large readouts, 28pt base, monospaced digits, relative to .largeTitle.
    public static var readout: Font { DesignImpl.readout }
    /// Small grey labels under readouts and event labels, 10pt base.
    public static var label: Font { DesignImpl.label }
}

/// 8pt grid spacing.
public enum ArtisanSpacing {
    public static let unit: CGFloat = 8
    public static let s: CGFloat = 8
    public static let m: CGFloat = 16
    public static let l: CGFloat = 24
    public static let xl: CGFloat = 32
}

/// 1px hairline (uses displayScale so it is one physical pixel).
public struct Hairline: View {
    public enum Axis { case horizontal, vertical }
    public init(_ axis: Axis = .horizontal) { self.axis = axis }
    let axis: Axis
    public var body: some View { DesignImpl.hairline(axis) }
}

/// Text plus hairline border, no fill; `isActive` = inverted fill.
public struct ArtisanButtonStyle: ButtonStyle {
    public init(isActive: Bool = false) { self.isActive = isActive }
    public let isActive: Bool
    public func makeBody(configuration: Configuration) -> some View {
        DesignImpl.button(configuration: configuration, isActive: isActive)
    }
}

extension ButtonStyle where Self == ArtisanButtonStyle {
    public static var artisan: ArtisanButtonStyle { ArtisanButtonStyle() }
    public static func artisan(active: Bool) -> ArtisanButtonStyle { ArtisanButtonStyle(isActive: active) }
}

/// A large number with a small grey label, for the readout strip.
public struct ReadoutView: View {
    public init(label: String, value: String, unit: String = "", color: Color? = nil) {
        self.label = label; self.value = value; self.unit = unit; self.color = color
    }
    let label: String, value: String, unit: String
    let color: Color?
    public var body: some View { DesignImpl.readout(label: label, value: value, unit: unit, color: color) }
}

/// A sentence-case section title followed by a hairline.
public struct SectionHeader: View {
    public init(_ title: String) { self.title = title }
    let title: String
    public var body: some View { DesignImpl.sectionHeader(title) }
}

/// A label/value row for statistics tables (label grey left, value right, monospaced digits).
public struct KeyValueRow: View {
    public init(_ label: String, _ value: String) { self.label = label; self.value = value }
    let label: String, value: String
    public var body: some View { DesignImpl.keyValueRow(label, value) }
}

extension View {
    /// Canvas background, body font, text color for a whole screen.
    public func artisanScreen() -> some View { DesignImpl.screen(self) }
    /// Panel background with hairline border (no corners, no shadow).
    public func artisanPanel() -> some View { DesignImpl.panel(self) }
    /// Hairline border around the view.
    public func hairlineBorder() -> some View { DesignImpl.hairlineBorder(self) }
}
